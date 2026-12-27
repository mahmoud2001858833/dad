//! ما يقطع البرنامج عند أقرب نقطة فحص: طلب إيقاف، أو أخذ عيّنة، أو حد للخطوات.
//!
//! الثلاثة في بايت واحد تفحصه الآلة عند كل دورة حلقة وكل استدعاء، فالذي لا يستعملها لا يدفع ثمنها.

use crate::ops::error;
use crate::{Eval, Runtime};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{eastern, Span};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const STOP: u8 = 1;
const SAMPLE: u8 = 2;
const COUNT: u8 = 4;

/// يُكتب من خيط آخر، أو من معالج Ctrl+C.
#[derive(Default)]
pub struct Signal(AtomicU8);

impl Signal {
    /// يطلب إيقاف البرنامج. يرجع: هل كان مطلوباً من قبل؟
    pub fn stop(&self) -> bool {
        self.0.fetch_or(STOP, Ordering::Relaxed) & STOP != 0
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed) & STOP != 0
    }

    /// يلغي طلب الإيقاف.
    pub fn resume(&self) {
        self.take(STOP);
    }

    /// يطلب عيّنة واحدة عند أقرب نقطة فحص.
    pub fn sample(&self) {
        self.0.fetch_or(SAMPLE, Ordering::Relaxed);
    }

    #[inline(always)]
    fn any(&self) -> bool {
        self.0.load(Ordering::Relaxed) != 0
    }

    fn take(&self, what: u8) -> bool {
        self.0.fetch_and(!what, Ordering::Relaxed) & what != 0
    }
}

/// حد الخطوات. الخطوة دورة حلقة أو استدعاء دالة، فما بينهما محدود بطول البرنامج.
pub(crate) struct Steps {
    limit: u64,
    left: u64,
    /// الخطأ الذي أوقف البرنامج. نحفظه لأن البرنامج قد يلتقطه.
    ended: Option<Diagnostic>,
}

/// دالة في التقرير، ومكان تعريفها يميز دالتين باسم واحد.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub name: Rc<str>,
    pub at: Option<Span>,
}

/// أين كان البرنامج في كل عيّنة.
#[derive(Default)]
pub struct Profile {
    pub samples: usize,
    /// كم مرة كانت الدالة هي العاملة.
    pub own: HashMap<Place, usize>,
    /// كم مرة كانت عاملة أو تنتظر دالة استدعتها.
    pub total: HashMap<Place, usize>,
    /// الملف ورقم السطر.
    pub lines: HashMap<(dad_span::FileId, usize), usize>,
}

impl Runtime {
    /// هل ضغط المستخدم Ctrl+C؟
    pub fn interrupted(&self) -> bool {
        self.signal.stopped()
    }

    /// لمن يعمل طويلاً خارج الآلة، فيفحص طلب الإيقاف بنفسه.
    pub fn signal(&self) -> Arc<Signal> {
        self.signal.clone()
    }

    /// ما بقي من الخطوات، إن كان لها حد.
    pub fn steps_left(&self) -> Option<u64> {
        self.limit.as_ref().map(|s| s.left)
    }

    /// هل ينتظر شيء عند نقطة الفحص؟ فحص واحد سريع قبل [`Runtime::step`].
    #[inline(always)]
    pub fn attention(&self) -> bool {
        self.signal.any()
    }

    /// يُفحص أثناء الانتظار. لا يُحسب خطوة، فالحد لا يعتمد على سرعة الجهاز.
    pub fn tick(&mut self, span: Span) -> Eval<()> {
        if self.signal.take(STOP) {
            return Err(error(ErrorCode::INTERRUPTED, "أوقف المستخدم البرنامج")
                .label(span, "كان البرنامج هنا")
                .into());
        }
        Ok(())
    }

    /// يُفحص في كل دورة حلقة وكل استدعاء.
    #[inline]
    pub fn step(&mut self, span: Span) -> Eval<()> {
        self.steps(span, 1)
    }

    #[inline]
    pub fn steps(&mut self, span: Span, count: u64) -> Eval<()> {
        match self.attention() {
            true => self.attend(span, count),
            false => Ok(()),
        }
    }

    #[cold]
    fn attend(&mut self, span: Span, count: u64) -> Eval<()> {
        if self.signal.take(SAMPLE) {
            self.sample(span, None);
        }
        if let Some(s) = &mut self.limit {
            s.left = s.left.saturating_sub(count);
            if s.left == 0 {
                let d = error(ErrorCode::STEP_LIMIT, "وصل البرنامج إلى حد الخطوات المسموح")
                    .label(span, "كان البرنامج هنا")
                    .note(format!(
                        "الحد {} خطوة، والخطوة دورة حلقة أو استدعاء دالة",
                        eastern(s.limit as usize)
                    ))
                    .help("تأكد أن الحلقات تنتهي، أو ارفع الحد: --max-steps");
                s.ended.get_or_insert_with(|| d.clone());
                return Err(d.into());
            }
        }
        self.tick(span)
    }

    /// بعد هذا العدد من الخطوات يتوقف البرنامج، ولو التقط الخطأ.
    pub fn limit_steps(&mut self, limit: u64) {
        self.limit = Some(Steps {
            limit,
            left: limit,
            ended: None,
        });
        self.signal.0.fetch_or(COUNT, Ordering::Relaxed);
    }

    /// الخطأ الذي أوقف البرنامج عند حد الخطوات.
    pub fn exhausted(&self) -> Option<&Diagnostic> {
        self.limit.as_ref()?.ended.as_ref()
    }

    // ───── العيّنات ─────

    pub fn start_profile(&mut self) {
        self.profile = Some(Box::default());
    }

    pub fn take_profile(&mut self) -> Option<Box<Profile>> {
        self.profile.take()
    }

    /// انتهت دالة مدمجة. إن طُلبت عيّنة أثناءها فالوقت لها، لا للدالة التي بعدها.
    #[inline(always)]
    pub(crate) fn native_done(&mut self, name: &'static str, span: Span) {
        if self.attention() && self.signal.take(SAMPLE) {
            self.sample(span, Some(name));
        }
    }

    /// دالة على وشك الرجوع، وإطارها ما زال على القمة.
    #[cold]
    pub fn leaving(&mut self, span: Span) {
        if self.signal.take(SAMPLE) {
            self.sample(span, None);
        }
    }

    fn sample(&mut self, span: Span, native: Option<&str>) {
        let Some(p) = &mut self.profile else { return };
        p.samples += 1;
        let line = self.sm.line_col(span.file, span.start as usize).line;
        *p.lines.entry((span.file, line)).or_default() += 1;
        let mut stack: Vec<Place> = self.vm.frames.iter().map(place).collect();
        stack.extend(native.map(|n| Place {
            name: n.into(),
            at: None,
        }));
        if let Some(last) = stack.last() {
            *p.own.entry(last.clone()).or_default() += 1;
        }
        // دالة تستدعي نفسها تُحسب مرة في العيّنة.
        let mut seen = std::collections::HashSet::new();
        for s in stack {
            if seen.insert(s.clone()) {
                *p.total.entry(s).or_default() += 1;
            }
        }
    }
}

fn place(f: &crate::Frame) -> Place {
    Place {
        name: f.code.name.clone(),
        at: f.func.map(|_| f.code.info.head),
    }
}
