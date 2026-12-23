//! رسالة «الاسم غير معرّف»، مع أقرب ما قد يقصده المستخدم.

use crate::{Found, Resolver};
use dad_ast::Ident;
use dad_diagnostics::{closest, foreign_word, synonym, Diagnostic, ErrorCode, IN_LIBRARY, LIBRARY};
use dad_lexer::{keyword, keyword_text, normalize_ident, KEYWORDS};
use dad_span::{Span, Symbol};

impl Resolver<'_> {
    pub(crate) fn undefined(&self, name: Ident, called: bool) -> Diagnostic {
        let shown = self.cx.sm.text(name.span);
        let normalized = self.cx.names.resolve(name.sym);
        let (kind, verb) = if called {
            ("الدالة", "معرّفة")
        } else {
            ("المتغير", "معرّف")
        };
        let d = Diagnostic::error(ErrorCode::UNDEFINED, format!("{kind} «{shown}» غير {verb}"))
            .label(name.span, "هذا الاسم غير معروف");

        if let Some(arabic) = foreign_word(shown) {
            return d
                .help(format!(
                    "لعلك تقصد «{arabic}»؟ في ضاد نستخدم الكلمات العربية"
                ))
                .fix(format!("استبدل بـ «{arabic}»"), name.span, arabic);
        }
        if self.members.last().is_some_and(|m| m.contains(&name.sym)) {
            return d
                .help(format!("دالة في الصنف نفسه تُستدعى من الكائن: ذات.{shown}"))
                .fix("أضف «ذات.»", name.span, format!("ذات.{shown}"));
        }
        if let Some(meant) = synonym(normalized) {
            return d.help(format!("هل تقصد «{meant}»؟")).fix(
                format!("استبدل بـ «{meant}»"),
                name.span,
                meant,
            );
        }
        // «ولديه» بدل «و لديه»: الواو التصقت بالاسم.
        if let Some(rest) = normalized.strip_prefix('و') {
            let known = self
                .cx
                .names
                .find(rest)
                .is_some_and(|s| self.find(s).is_some());
            if known || keyword(rest).is_some() {
                let tail: String = shown.chars().skip(1).collect();
                return d
                    .help(format!(
                        "إن كنت تقصد الربط، فاترك مسافة بعد الواو: و {tail}"
                    ))
                    .fix("افصل الواو", name.span, format!("و {tail}"));
            }
        }
        // موجود في المكتبة، ولم يُستورد.
        let same = |n: &str| normalize_ident(n) == normalized;
        if let Some(module) = LIBRARY.iter().find(|m| !called && same(m)) {
            return d.help(format!(
                "«{module}» من المكتبة. اكتب في أول الملف: استورد {module}"
            ));
        }
        if let Some((function, module)) = IN_LIBRARY.iter().find(|(f, _)| called && same(f)) {
            return d.help(format!(
                "«{function}» في وحدة «{module}». اكتب في أول الملف: من {module} استورد {function}"
            ));
        }
        let visible = self.visible();
        let candidates = visible
            .iter()
            .map(|(s, _)| self.cx.names.resolve(*s))
            .chain(KEYWORDS.iter().map(|(n, _)| *n));
        let Some(best) = closest(normalized, candidates) else {
            // معرّف في كتلة أو دالة أخرى؟ عندها المشكلة في المكان لا في الاسم.
            return if called {
                d.help("تأكد من كتابة اسم الدالة")
            } else if self.printed_alone(name.span) {
                d.help(format!(
                    "إن كنت تقصد نصاً فضعه بين علامتي تنصيص: اطبع(\"{shown}\")"
                ))
                .help("وإن كان متغيراً فعرّفه قبل هذا السطر")
            } else {
                d.help(
                    "تأكد من كتابة الاسم، وأنه معرّف قبل هذا السطر وفي هذه الكتلة أو كتلة تحيط بها",
                )
            };
        };
        let found = visible
            .iter()
            .find(|(s, _)| self.cx.names.resolve(*s) == best);
        let written = match found {
            Some((_, Some(at))) => self.cx.sm.text(*at).to_owned(),
            Some((s, None)) => self.cx.names.shown(*s).to_owned(),
            None => keyword(best)
                .as_ref()
                .and_then(keyword_text)
                .unwrap_or(best)
                .to_owned(),
        };
        let mut d = d;
        if let Some((_, Some(at))) = found {
            d = d.secondary(*at, format!("عُرّف «{written}» هنا"));
        }
        d.help(format!("هل تقصد «{written}»؟")).fix(
            format!("استبدل بـ «{written}»"),
            name.span,
            written.clone(),
        )
    }

    /// «اطبع(مرحبا)»: اسم وحده بين القوسين. الأغلب أن علامتي التنصيص نُسيتا.
    fn printed_alone(&self, at: Span) -> bool {
        let src = &self.cx.sm.file(at.file).src;
        let before = src.get(..at.start as usize).unwrap_or("");
        let after = src.get(at.end as usize..).unwrap_or("");
        // إن كُتب من قبل فقد يكون معرّفاً في كتلة أخرى، والمشكلة في المكان.
        !before.contains(self.cx.sm.text(at))
            && before.trim_end().ends_with("اطبع(")
            && after.trim_start().starts_with(')')
    }

    /// كل الأسماء المرئية من هنا، الأقرب أولاً، بترتيب ثابت. ومعها مكان التعريف.
    fn visible(&self) -> Vec<(Symbol, Option<Span>)> {
        let mut all: Vec<(Symbol, Option<Span>)> = vec![];
        for s in self.scopes.iter().rev() {
            all.extend(s.locals.iter().map(|l| (l.sym, Some(l.name.span))));
        }
        let mut globals: Vec<_> = self.module.names.iter().collect();
        globals.sort_by_key(|(_, g)| g.slot);
        all.extend(globals.iter().map(|(s, g)| (**s, Some(g.span))));
        let mut builtins: Vec<_> = self.cx.builtins.iter().collect();
        builtins.sort_by_key(|(_, i)| **i);
        all.extend(builtins.iter().map(|(s, _)| (**s, None)));
        all.retain(|(s, _)| {
            self.cx.names.resolve(*s) != "__رئيسي__"
                && !matches!(self.find(*s), None | Some(Found::IsMain))
        });
        all
    }
}
