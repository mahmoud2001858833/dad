//! الاستدعاء: هل القيم بعدد المعاملات وأنواعها، وما الناتج.

use crate::classes::Member;
use crate::expr::is_object;
use crate::ty::{Sig, Ty};
use crate::{library, Checker};
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{eastern, Span};

impl Checker<'_> {
    pub(crate) fn call(&mut self, callee: &Expr, args: &[Arg], at: Span) -> Ty {
        match &callee.kind {
            ExprKind::Super => {
                self.each(args);
                let class = self.frames.iter().rev().find_map(|f| f.class);
                return match class.and_then(|c| self.classes[c].parent) {
                    Some(p) => Ty::Object(p),
                    None => Ty::Any,
                };
            }
            ExprKind::Name(n) if self.var(n.sym).is_none() => {
                let plain = self.plain(n.sym);
                if let Some(id) = self.error_ids.get(plain).copied() {
                    self.each(args);
                    return Ty::Object(id);
                }
                // ما يصنعه لا نراه، فقد يضيف أي حقل.
                if plain == "ضع_خاصية" {
                    if let Some(ExprKind::Str(parts)) = args.get(1).map(|a| &a.value.kind) {
                        if let [StrPart::Text(t)] = &parts[..] {
                            self.loose
                                .extend(self.cx.names.find(&dad_lexer::normalize_ident(t)));
                        }
                    }
                }
                let types = self.each(args);
                return self.builtin(plain, &types, args);
            }
            ExprKind::Attr { obj, name } => {
                let on = self.expr(obj);
                self.see_super(obj, *name);
                if let Some(ret) = self.builtin_method(&on, *name) {
                    let types = self.each(args);
                    self.fills(&on, *name, &types, obj);
                    return ret;
                }
                // «بناء» الأصل: الصنف الذي لا يعرّفها يقبل ما يقبله أصله المدمج.
                if let Ty::Object(id) = &on {
                    let missing = self.member(*id, name.sym).is_none();
                    if missing && self.plain(name.sym) == "بناء" {
                        self.each(args);
                        return Ty::Null;
                    }
                }
                let f = self.attr(&on, *name, obj.span);
                return self.call_type(&f, args, callee.span, at);
            }
            _ => {}
        }
        let f = self.expr(callee);
        self.call_type(&f, args, callee.span, at)
    }

    fn call_type(&mut self, f: &Ty, args: &[Arg], callee: Span, at: Span) -> Ty {
        self.see(|s| s.calls.push((callee, f.clone())));
        match f {
            Ty::Func(sig) => {
                self.arguments(sig, args, at);
                self.returns(sig)
            }
            Ty::Class(id) => {
                let init = self.cx.names.find("بناء");
                match init.and_then(|n| self.member(*id, n)) {
                    Some(Member::Method(Ty::Func(sig))) => {
                        let class = &self.classes[*id];
                        let sig = Sig {
                            name: class.name.clone(),
                            ..(*sig).clone()
                        };
                        self.arguments(&sig, args, at);
                    }
                    None if !self.is_open_class(*id) => {
                        let sig = Sig {
                            name: self.classes[*id].name.clone(),
                            params: vec![],
                            ret: Ty::Any,
                            infer: None,
                            standard: false,
                        };
                        self.arguments(&sig, args, at);
                    }
                    _ => {
                        self.each(args);
                    }
                }
                Ty::Object(*id)
            }
            t => {
                self.each(args);
                let bad = |t: &Ty| {
                    !(t.is_open() || is_object(t) || matches!(t, Ty::Func(_) | Ty::Class(_)))
                };
                if t.parts().iter().any(bad) {
                    let m = format!("لا يمكن استدعاء {}", self.show(t));
                    self.error(ErrorCode::BAD_CALL, m, callee, "ليس دالة ولا صنفاً");
                }
                match t {
                    Ty::Unknown => Ty::Unknown,
                    _ => Ty::Any,
                }
            }
        }
    }

    fn each(&mut self, args: &[Arg]) -> Vec<Ty> {
        args.iter()
            .map(|a| {
                if let ArgKind::Named(n) = a.kind {
                    self.see(|s| s.named.push((n, None)));
                }
                let t = self.expr(&a.value);
                match a.kind {
                    ArgKind::Positional | ArgKind::Named(_) => t,
                    ArgKind::Star | ArgKind::DoubleStar => Ty::Any,
                }
            })
            .collect()
    }

    fn arguments(&mut self, sig: &Sig, args: &[Arg], at: Span) {
        let spread = |a: &Arg| matches!(a.kind, ArgKind::Star | ArgKind::DoubleStar);
        let unsure = args.iter().any(spread);
        let mut given = vec![false; sig.params.len()];
        let normal: Vec<usize> = (0..sig.params.len())
            .filter(|i| sig.params[*i].kind == ParamKind::Normal)
            .collect();
        let star_at = sig.params.iter().position(|p| p.kind == ParamKind::Star);
        let star = star_at.map(|i| &sig.params[i]);
        // ما بعد «*الباقي» لا يُعطى إلا باسمه.
        let by_place = normal.iter().filter(|i| star_at.is_none_or(|s| **i < s));
        let by_place = by_place.count();
        let rest = sig.params.iter().find(|p| p.kind == ParamKind::DoubleStar);
        let mut next = 0;
        for a in args {
            let param = match a.kind {
                ArgKind::Positional if unsure => None,
                ArgKind::Positional => {
                    next += 1;
                    match normal[..by_place].get(next - 1) {
                        Some(i) => {
                            given[*i] = true;
                            Some(&sig.params[*i])
                        }
                        None if star.is_some() => star,
                        None => {
                            self.expr(&a.value);
                            if next == normal.len() + 1 {
                                self.too_many(sig, args, normal.len(), a.value.span);
                            }
                            continue;
                        }
                    }
                }
                ArgKind::Named(n) => match normal.iter().find(|i| sig.params[**i].sym == n.sym) {
                    Some(i) => {
                        given[*i] = true;
                        let at = sig.params[*i].at;
                        self.see(|s| s.named.push((n, Some(at))));
                        Some(&sig.params[*i])
                    }
                    None if rest.is_some() => rest,
                    None => {
                        let shown = self.text(n);
                        let m = format!("«{}» ليس فيها معامل اسمه «{shown}»", sig.name);
                        let names: Vec<_> = normal
                            .iter()
                            .map(|i| sig.params[*i].name.as_str())
                            .collect();
                        let mut d = Diagnostic::error(ErrorCode::BAD_CALL, m)
                            .label(n.span, "اسم غير معروف لها");
                        if !names.is_empty() {
                            d = d.help(format!("معاملاتها: {}", names.join("، ")));
                        }
                        self.emit(d);
                        None
                    }
                },
                ArgKind::Star | ArgKind::DoubleStar => None,
            };
            match param {
                Some(p) => {
                    if a.kind == ArgKind::Positional && p.kind == ParamKind::Normal {
                        self.see(|s| s.given.push((a.value.span, p.name.clone())));
                    }
                    let place = format!("المعامل «{}»", p.name);
                    self.expect(&a.value, &p.ty, &place);
                }
                None => {
                    self.expr(&a.value);
                }
            }
        }
        let missing: Vec<_> = normal
            .iter()
            .filter(|i| !given[**i] && !sig.params[**i].optional)
            .map(|i| format!("«{}»", sig.params[*i].name))
            .collect();
        if !missing.is_empty() && !unsure {
            let m = format!("ينقص استدعاء «{}» المعامل {}", sig.name, missing.join(" و"));
            self.error(ErrorCode::BAD_CALL, m, at, "لم تُعط له قيمة هنا");
        }
    }

    fn too_many(&mut self, sig: &Sig, args: &[Arg], takes: usize, at: Span) {
        let given = args
            .iter()
            .filter(|a| a.kind == ArgKind::Positional)
            .count();
        let takes = match takes {
            0 => "لا تأخذ قيماً".to_owned(),
            1 => "تأخذ قيمة واحدة".to_owned(),
            2 => "تأخذ قيمتين".to_owned(),
            n => format!("عدد معاملاتها {}", eastern(n)),
        };
        let m = format!("«{}» {takes}، وأُعطيت {}", sig.name, eastern(given));
        self.error(ErrorCode::BAD_CALL, m, at, "هذه زائدة");
    }

    fn builtin(&mut self, name: &str, types: &[Ty], args: &[Arg]) -> Ty {
        let first = args.first().filter(|a| a.kind == ArgKind::Positional);
        if let (Some(t), Some(a)) = (types.first(), first) {
            let no_items = t.parts().iter().any(|t| t.item().is_none());
            let walks = matches!(name, "طول" | "مجموع" | "مرتبة" | "رتب" | "معكوس" | "مرقمة");
            let text = name == "مجموع" && t.item() == Some(Ty::Str);
            if walks && no_items || name == "طول" && matches!(t, Ty::Iter(_)) || text {
                let m = format!("«{name}» لا تعمل على {}", self.show(t));
                let label = match text {
                    true => "النصوص لا تُجمع بها، استعمل: \"\".اربط(النصوص)",
                    false => "تحتاج شيئاً فيه عناصر",
                };
                self.error(ErrorCode::BAD_CALL, m, a.value.span, label);
                return Ty::Any;
            }
        }
        // ما عُدّ من القيم المسماة ليس من العناصر.
        let plain: Vec<Ty> = args
            .iter()
            .zip(types)
            .filter(|(a, _)| !matches!(a.kind, ArgKind::Named(_)))
            .map(|(_, t)| t.clone())
            .collect();
        let named = plain.len() != types.len();
        let ty = library::builtin(name, &plain);
        // أكبر(ق، الافتراضي = عدم) قد ترجع الافتراضي.
        match named && matches!(name, "اكبر" | "اصغر") {
            true => Ty::Any,
            false => ty,
        }
    }

    /// `ق.أضف(س)` على متغير بلا تلميح توسّع نوعه، وعلى ما صُرّح به تُفحص.
    fn fills(&mut self, on: &Ty, name: Ident, types: &[Ty], obj: &Expr) {
        let adds = match (on, self.plain(name.sym), types) {
            (Ty::List(_), "اضف", [t]) | (Ty::List(_), "ادرج", [_, t]) => Ty::list(t.clone()),
            (Ty::Set(_), "اضف", [t]) => Ty::Set(Box::new(t.clone())),
            (Ty::List(_) | Ty::Dict(..), "مد" | "حدث", [t]) => match (on, t) {
                (Ty::Dict(..), Ty::Dict(..)) => t.clone(),
                (Ty::List(_), t) => Ty::list(t.item().unwrap_or(Ty::Any)),
                _ => Ty::Dict(Box::new(Ty::Any), Box::new(Ty::Any)),
            },
            _ => return,
        };
        self.fill(on, adds, obj, name.span);
    }

    /// `adds` نوع المجموعة لو كانت فيها القيمة الجديدة وحدها.
    pub(crate) fn fill(&mut self, on: &Ty, adds: Ty, obj: &Expr, at: Span) {
        match &obj.kind {
            ExprKind::Name(n) => {
                let Some(v) = self.var(n.sym).cloned() else {
                    return;
                };
                if v.declared.is_none() {
                    self.note_var(v.key, adds);
                    return;
                }
            }
            ExprKind::Attr { obj, name } => {
                let owner = self.silently(|c| c.expr(obj));
                self.set_field(&owner, name.sym, adds);
                return;
            }
            _ => return,
        }
        if !self.fits(&adds, on) {
            let item = match &adds {
                Ty::List(t) | Ty::Set(t) => self.show(t),
                t => self.show(t),
            };
            let m = format!("«{}» لا تقبل قيمة من النوع «{item}»", self.show(on));
            self.error(
                ErrorCode::WRONG_TYPE,
                m,
                at,
                "القيمة الجديدة لا تناسب ما فيها",
            );
        }
    }
}
