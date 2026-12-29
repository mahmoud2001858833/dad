//! ما يخص الدالة التي نترجمها: التعليمات، والعلامات، والخانات، والملتقطات، والخروج من الكتل.

use crate::assemble::{Ins, Label, Range};
use crate::expr::Element;
use crate::uses::{uses_super, uses_super_in};
use crate::{Compiler, Func, Mode};
use dad_ast::{Block, CompClause, Expr, FuncDecl, Ident, ParamKind, Res};
use dad_bytecode::{
    Action, CodeObject, Constant, Failure, Flow, FuncInfo, Op, ParamInfo, Pause, UpvalueDesc,
};
use dad_span::{Span, Symbol};
use std::rc::Rc;

/// نطاق أسماء: مكان كل خانة من خانات المحلل الدلالي في إطار الدالة.
pub struct Scope {
    pub slots: Vec<u32>,
}

/// ما يجب فعله إن خرجنا من هنا بـ «أرجع» أو «توقف» أو «تابع».
pub enum Control {
    Loop {
        /// حلقة «لكل» لها مكرر على المكدس.
        iter: bool,
        next: Label,
        end: Label,
    },
    /// داخل «التقط»: الخطأ المُعالَج السابق محفوظ على المكدس.
    Handler,
    /// داخل «حاول» لها «أخيراً» تبدأ عند `start`.
    Finally { start: Label, exits: Vec<Exit> },
    /// داخل «أخيراً» نفسها.
    FinallyBody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Return,
    Break,
    Continue,
}

impl Exit {
    /// سبب دخول «أخيراً». ٠ نهاية عادية، و١ خطأ معلق.
    pub fn tag(self) -> i64 {
        match self {
            Exit::Return => 2,
            Exit::Break => 3,
            Exit::Continue => 4,
        }
    }
}

/// نقطة نرجع إليها إن طوينا ما بعدها إلى ثابت.
pub struct Mark {
    ins: usize,
    constants: usize,
}

impl Compiler<'_> {
    pub fn f(&mut self) -> &mut Func {
        let last = self.funcs.len() - 1;
        &mut self.funcs[last]
    }

    // ───── التعليمات ─────

    pub fn emit(&mut self, op: Op, arg: u32, spans: &[Span]) {
        let d = &mut self.f().draft;
        let first = d.spans.len() as u32;
        d.spans.extend_from_slice(spans);
        d.ins.push(Ins {
            op,
            arg,
            spans: (first, spans.len() as u32),
        });
    }

    pub fn op(&mut self, op: Op, spans: &[Span]) {
        self.emit(op, 0, spans);
    }

    /// نقطة يستطيع المنقّح أن يقف عندها. لا شيء في غير وضعه.
    pub fn pause(&mut self, at: Span) {
        if self.mode != Mode::Debug {
            return;
        }
        let f = self.f();
        let names = f.seen.clone();
        f.pauses.push(Pause { names });
        let i = f.pauses.len() as u32 - 1;
        self.emit(Op::Pause, i, &[at]);
    }

    pub fn constant(&mut self, c: Constant, span: Span) {
        let k = self.f().constant(c);
        self.emit(Op::LoadConst, k, &[span]);
    }

    pub fn named(&mut self, op: Op, name: Symbol, spans: &[Span]) {
        let n = self.f().symbol(name);
        self.emit(op, n, spans);
    }

    pub fn label(&mut self) -> Label {
        let d = &mut self.f().draft;
        d.labels.push(usize::MAX);
        Label(d.labels.len() as u32 - 1)
    }

    /// العلامة تشير إلى التعليمة القادمة.
    pub fn place(&mut self, l: Label) {
        let d = &mut self.f().draft;
        d.labels[l.0 as usize] = d.ins.len();
    }

    pub fn here(&mut self) -> Label {
        let l = self.label();
        self.place(l);
        l
    }

    pub fn jump(&mut self, op: Op, to: Label, spans: &[Span]) {
        self.emit(op, to.0, spans);
    }

    pub fn at(&mut self) -> usize {
        self.f().draft.ins.len()
    }

    /// يحمي التعليمات من `start` إلى `end`، إلا ما كان منها خروجاً من الكتل: لا يقع فيه خطأ،
    /// والمكدس فيه أقصر مما يتوقعه المعالج.
    pub fn protect(&mut self, mut start: usize, end: usize, action: Action) {
        let f = self.f();
        let depth = f.level;
        let inside = f.exits.iter().filter(|(a, _)| (start..end).contains(a));
        for (from, to) in inside.copied().chain([(end, end)]).collect::<Vec<_>>() {
            if start < from {
                f.draft.ranges.push(Range {
                    start,
                    end: from,
                    depth,
                    action,
                });
            }
            start = to;
        }
    }

    pub fn mark(&mut self) -> Mark {
        let f = self.f();
        Mark {
            ins: f.draft.ins.len(),
            constants: f.constants.len(),
        }
    }

    /// يحذف ما بعد العلامة. لا يُستعمل إلا إن كان كله تحميل ثوابت.
    pub fn rewind(&mut self, m: Mark) {
        let f = self.f();
        f.draft.ins.truncate(m.ins);
        f.constants.truncate(m.constants);
        f.known.retain(|_, i| (*i as usize) < m.constants);
    }

    // ───── الخانات ─────

    /// يفتح نطاقاً في كتلة، وكل خاناته جديدة. النطاق الفارغ لا يُنشأ، كما في المحلل الدلالي.
    pub fn open(&mut self, count: u32) {
        if count == 0 {
            return;
        }
        let f = self.f();
        let first = f.next_local;
        f.next_local += count;
        let size = f.next_local as usize;
        if f.local_names.len() < size {
            f.local_names.resize(size, None);
        }
        f.scopes.push(Scope {
            slots: (first..first + count).collect(),
        });
    }

    pub fn close(&mut self, count: u32) {
        if count > 0 {
            let f = self.f();
            f.scopes.pop();
            f.next_local -= count;
            let end = f.next_local;
            f.seen.retain(|(_, slot)| *slot < end);
        }
    }

    /// كم خانة التُقطت حتى الآن؟ لنعرف لاحقاً هل التُقط شيء منذ هذه اللحظة.
    pub fn captured(&mut self) -> usize {
        self.f().captures.len()
    }

    /// هل التُقطت منذ `before` خانة من `base` فما بعدها؟
    pub fn captured_since(&mut self, before: usize, base: u32) -> bool {
        self.f().captures[before..].iter().any(|s| *s >= base)
    }

    /// كتلة عادية: نطاقها، ثم جملها، ثم تفريغ خاناتها.
    pub fn block(&mut self, b: &Block) {
        self.block_with(b, |_| {});
    }

    pub fn block_with(&mut self, b: &Block, fill: impl FnOnce(&mut Self)) {
        let (base, before) = (self.f().next_local, self.captured());
        self.open(b.slots);
        fill(self);
        self.stmts(&b.stmts);
        self.close(b.slots);
        if b.slots > 0 {
            self.clear(base, before);
        }
    }

    /// الكتلة انتهت: قيمها لا تبقى حية، وما التُقط منها ينفصل عن الخانات.
    pub fn clear(&mut self, base: u32, before: usize) {
        let op = if self.captured_since(before, base) {
            Op::CloseUpvalue
        } else {
            Op::ClearLocals
        };
        self.emit(op, base, &[]);
    }

    // ───── الأسماء ─────

    /// يجد الاسم المحلي: خانة هنا، أو متغير ملتقط من دالة محيطة.
    fn find(&mut self, name: &Ident, depth: u32, slot: u32) -> Option<(bool, u32)> {
        let mut left = depth as usize;
        let mut found = None;
        for (i, f) in self.funcs.iter().enumerate().rev() {
            if left < f.scopes.len() {
                let scope = &f.scopes[f.scopes.len() - 1 - left];
                found = Some((i, *scope.slots.get(slot as usize)?));
                break;
            }
            left -= f.scopes.len();
        }
        let (owner, local) = found?;
        let here = self.funcs.len() - 1;
        if owner == here {
            let f = self.f();
            f.local_names[local as usize] = Some(name.sym);
            if !f.seen.iter().any(|(_, slot)| *slot == local) {
                f.seen.push((name.sym, local));
            }
            return Some((true, local));
        }
        self.funcs[owner].captures.push(local);
        let mut from = (true, local);
        for f in &mut self.funcs[owner + 1..] {
            let desc = UpvalueDesc {
                local: from.0,
                index: from.1,
                name: name.sym,
            };
            let known = f
                .upvalues
                .iter()
                .position(|u| (u.local, u.index) == (desc.local, desc.index));
            let index = known.unwrap_or_else(|| {
                f.upvalues.push(desc);
                f.upvalues.len() - 1
            });
            from = (false, index as u32);
        }
        Some(from)
    }

    pub fn load(&mut self, name: &Ident) {
        let at = &[name.span];
        match name.res {
            Res::Local { depth, slot } => match self.find(name, depth, slot) {
                Some((true, i)) => self.emit(Op::LoadLocal, i, at),
                Some((false, i)) => self.emit(Op::LoadUpvalue, i, at),
                None => self.op(Op::LoadUnset, at),
            },
            Res::Global(slot) => self.emit(Op::LoadGlobal, slot, at),
            Res::Builtin(i) => self.emit(Op::LoadBuiltin, i, at),
            Res::IsMain => self.op(Op::LoadIsMain, at),
            Res::Unresolved => self.op(Op::LoadUnset, at),
        }
    }

    pub fn store(&mut self, name: &Ident) {
        let at = &[name.span];
        match name.res {
            Res::Local { depth, slot } => match self.find(name, depth, slot) {
                Some((true, i)) => self.emit(Op::StoreLocal, i, at),
                Some((false, i)) => self.emit(Op::StoreUpvalue, i, at),
                None => self.op(Op::Pop, at),
            },
            Res::Global(slot) => self.emit(Op::StoreGlobal, slot, at),
            Res::Builtin(_) | Res::IsMain | Res::Unresolved => self.op(Op::Pop, at),
        }
    }

    // ───── الخروج ─────

    /// «أرجع» والقيمة على القمة، أو «توقف» أو «تابع». ننظف ما بيننا وبين الهدف من الداخل إلى الخارج.
    pub fn exit(&mut self, kind: Exit) {
        let from = self.at();
        self.unwind(kind);
        let to = self.at();
        // قفزة وحدها لا تغيّر المكدس.
        if to - from > 1 {
            self.f().exits.push((from, to));
        }
    }

    fn unwind(&mut self, kind: Exit) {
        let with_value = kind == Exit::Return;
        for i in (0..self.f().controls.len()).rev() {
            match &mut self.f().controls[i] {
                Control::Loop { iter, next, end } => {
                    let (iter, next, end) = (*iter, *next, *end);
                    match kind {
                        Exit::Break => return self.jump(Op::Jump, end, &[]),
                        Exit::Continue => return self.jump(Op::Jump, next, &[]),
                        Exit::Return if iter => {
                            self.op(Op::Swap, &[]);
                            self.op(Op::EndIter, &[]);
                        }
                        Exit::Return => {}
                    }
                }
                Control::Handler => {
                    if with_value {
                        self.op(Op::Swap, &[]);
                    }
                    self.op(Op::ExitHandler, &[]);
                }
                Control::FinallyBody => {
                    if with_value {
                        self.op(Op::RotThree, &[]);
                    }
                    self.op(Op::AbandonFinally, &[]);
                }
                Control::Finally { start, exits } => {
                    if !exits.contains(&kind) {
                        exits.push(kind);
                    }
                    let start = *start;
                    if !with_value {
                        self.op(Op::LoadNull, &[]);
                    }
                    let tag = self.f().constant(Constant::Int(kind.tag()));
                    self.emit(Op::LoadConst, tag, &[]);
                    return self.jump(Op::Jump, start, &[]);
                }
            }
        }
        self.op(Op::Return, &[]);
    }

    // ───── الدوال ─────

    /// يترجم دالة ويرجع رقمها في الدالة الحالية. `class` اسم الصنف الذي كُتبت فيه.
    pub fn function(&mut self, f: &Rc<FuncDecl>, class: Option<&str>) -> u32 {
        let name = match (&f.name, class) {
            (Some(n), Some(c)) => format!("{c}.{}", self.names.shown(n.sym)),
            (Some(n), None) => self.names.shown(n.sym).to_owned(),
            (None, _) => "مجهولة".to_owned(),
        };
        self.funcs.push(Func::new(name, FuncInfo::of(f)));
        let count = f.params.len() as u32;
        if f.body.slots > 0 {
            // القيم المعطاة تصير خانات بترتيبها، ثم تأتي بقية أسماء الدالة.
            let mut slots = vec![u32::MAX; f.body.slots as usize];
            for (i, p) in f.params.iter().enumerate() {
                if let Res::Local { slot, .. } = p.name.res {
                    slots[slot as usize] = i as u32;
                }
            }
            let mut next = count;
            for s in slots.iter_mut().filter(|s| **s == u32::MAX) {
                *s = next;
                next += 1;
            }
            let me = self.f();
            me.next_local = next;
            let given = f.params.iter().zip(0..);
            me.seen = given.map(|(p, i)| (p.name.sym, i)).collect();
            me.local_names = f.params.iter().map(|p| Some(p.name.sym)).collect();
            me.local_names.resize(next as usize, None);
            me.scopes.push(Scope { slots });
        }
        if class.is_some() {
            // خانة مخفية لكائن «الأصل»، قبل خانات الكتل حتى لا تُفرَّغ معها.
            let me = self.f();
            me.this = Some(me.next_local);
            me.next_local += 1;
            me.local_names.push(None);
        }
        if let (Some(slot), true) = (self.f().this, uses_super(f)) {
            self.emit(Op::SaveThis, slot, &[]);
        }
        self.defaults(f);
        let start = self.at();
        self.f().draft.body_start = start;
        if f.generator || f.is_async {
            self.op(Op::MakeGenerator, &[f.head]);
        }
        self.stmts(&f.body.stmts);
        match &self.f().info.ret {
            Some(t) if !t.allows_null() => {
                let at = t.span;
                self.emit(Op::Fail, Failure::NoReturn as u32, &[at]);
            }
            _ => self.op(Op::ReturnNull, &[]),
        }
        let code = self.finish();
        let me = self.f();
        me.functions.push(code);
        me.functions.len() as u32 - 1
    }

    /// تعبير كسول: دالة صغيرة معاملها الأول مصدر أول «لكل»، والثاني كائن «الأصل» إن احتاجته.
    pub fn lazy(&mut self, element: &Expr, clauses: &[CompClause], span: Span) {
        let Some((CompClause::For { pattern, iter }, rest)) = clauses.split_first() else {
            return self.op(Op::LoadNull, &[span]);
        };
        self.expr(iter);
        self.op(Op::CheckIter, &[iter.span]);
        let this = self.f().this.filter(|_| {
            uses_super_in(element)
                || rest.iter().any(|c| match c {
                    CompClause::For { iter, .. } => uses_super_in(iter),
                    CompClause::If(e) => uses_super_in(e),
                })
        });
        if let Some(slot) = this {
            self.emit(Op::LoadParam, slot, &[span]);
        }
        let count = 1 + u32::from(this.is_some());
        let hidden = |name: Symbol| ParamInfo {
            name,
            kind: ParamKind::Normal,
            default: None,
            plain: None,
            ty: None,
        };
        let info = FuncInfo {
            head: span,
            params: vec![hidden(pattern.names[0].sym); count as usize],
            flow: Flow::Generator,
            ..FuncInfo::default()
        };
        // حدّ التداخل يحسبه من كتب التعبير، لا كل دالة وحدها.
        let depth = self.f().depth;
        self.funcs.push(Func::new("تعبير كسول".to_owned(), info));
        let me = self.f();
        me.depth = depth;
        me.next_local = count;
        me.local_names = vec![None; count as usize];
        me.this = this.map(|_| 1);
        self.emit(Op::LoadLocal, 0, &[iter.span]);
        let make = Element::Yield(element);
        self.each(pattern, iter.span, rest, &make, 0);
        self.op(Op::ReturnNull, &[]);
        let code = self.finish();
        let me = self.f();
        me.functions.push(code);
        let i = me.functions.len() as u32 - 1;
        self.emit(Op::MakeLazy, i, &[span]);
    }

    /// العملية التي على القمة تُنتظر، ويحل ناتجها محلها.
    pub fn wait(&mut self, at: Span) {
        self.op(Op::GetAwait, &[at]);
        self.delegate(at);
    }

    /// `مصدر ← ناتجه الأخير`: كل ما يخرج من المصدر يخرج منا، وما يُرسل إلينا يصل إليه.
    pub fn delegate(&mut self, at: Span) {
        let done = self.label();
        self.op(Op::LoadNull, &[]);
        let top = self.here();
        self.jump(Op::SendNext, done, &[at]);
        self.op(Op::YieldFrom, &[at]);
        self.jump(Op::Loop, top, &[at]);
        self.place(done);
        self.op(Op::Swap, &[]);
        self.op(Op::Pop, &[]);
    }

    /// تُحسب عند كل استدعاء بترتيبها، فلا تتشارك الاستدعاءات قائمة واحدة.
    fn defaults(&mut self, f: &FuncDecl) {
        for (i, p) in f.params.iter().enumerate() {
            let (ParamKind::Normal, Some(d)) = (p.kind, &p.default) else {
                continue;
            };
            let given = self.label();
            self.emit(Op::LoadParam, i as u32, &[p.name.span]);
            self.jump(Op::JumpIfSet, given, &[p.name.span]);
            self.expr(d);
            self.store(&p.name);
            self.place(given);
        }
    }

    pub fn finish(&mut self) -> CodeObject {
        let f = match self.funcs.pop() {
            Some(f) => f,
            None => unreachable!("لا دالة بلا بداية"),
        };
        f.build()
    }
}
