//! المدقق: نصائح عن شيفرة صحيحة لكنها غالباً ليست ما قصده كاتبها. رموزه تبدأ بـ «ق».

mod ignore;
mod tasks;

use dad_ast::walk::{walk_expr, walk_func, walk_stmt, Visitor};
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::{strip_marks, Token, TokenKind};
use dad_resolver::{Facts, Kind};
use dad_span::{Interner, SourceMap, Span, Symbol};
use std::collections::HashMap;

/// ما نعرفه عن الملف بعد تحليله.
pub struct File<'a> {
    pub src: &'a str,
    pub tokens: &'a [Token],
    pub program: &'a Program,
    pub facts: &'a Facts,
    /// أسماء تصدّرها الوحدة صراحة بـ «__يصدّر__»، فهي مستعملة.
    pub exports: &'a [Symbol],
    /// ملف `__وحدة__.dad`: استيراده لأسماء يعني تصديرها.
    pub package: bool,
}

pub fn lint(f: &File<'_>, sm: &SourceMap, names: &Interner) -> Vec<Diagnostic> {
    let mut l = Linter {
        sm,
        names,
        classes: HashMap::new(),
        in_class: 0,
        in_function: 0,
        comments: f
            .tokens
            .iter()
            .filter(|t| t.kind.is_comment())
            .map(|t| t.span.start)
            .collect(),
        out: vec![],
    };
    l.facts(f);
    l.spellings(f);
    l.classes(&f.program.stmts);
    l.block_rules(&f.program.stmts);
    l.unused(&f.program.stmts);
    for s in &f.program.stmts {
        l.stmt(s);
    }
    let ignored = ignore::Ignored::read(f.src, f.tokens);
    let mut out = l.out;
    out.extend(tasks::check(f.program, sm, names));
    out.retain(|d| !ignored.covers(d));
    out.sort_by_key(|d| d.labels.first().map_or(0, |l| l.span.start));
    out
}

struct Linter<'a> {
    sm: &'a SourceMap,
    names: &'a Interner,
    /// أصناف المستوى الأعلى: الأب، وهل فيها «بناء».
    classes: HashMap<Symbol, (Option<Symbol>, bool)>,
    in_class: usize,
    in_function: usize,
    /// أين تبدأ التعليقات، بالترتيب.
    comments: Vec<u32>,
    out: Vec<Diagnostic>,
}

fn warn(code: ErrorCode, message: impl Into<String>) -> Diagnostic {
    Diagnostic::warning(code, message)
}

impl Linter<'_> {
    fn text(&self, i: Ident) -> &str {
        self.sm.text(i.span)
    }

    fn is(&self, i: &Ident, name: &str) -> bool {
        self.names.resolve(i.sym) == name
    }

    // ───── قواعد من المحلل الدلالي ─────

    fn facts(&mut self, f: &File<'_>) {
        // ملف كله تعريفات وحدة يستوردها غيره، فلا نعرف ما يُستعمل منها.
        let script = f.program.stmts.iter().any(|s| {
            !matches!(
                s.kind,
                StmtKind::VarDecl { .. }
                    | StmtKind::VarUnpack { .. }
                    | StmtKind::FuncDecl(_)
                    | StmtKind::ClassDecl(_)
                    | StmtKind::Import(_)
                    | StmtKind::Pass
            )
        });
        for u in &f.facts.unused {
            let name = self.text(u.name).to_owned();
            if name.starts_with('_') || f.exports.contains(&u.name.sym) && !script {
                continue;
            }
            let d = match u.kind {
                Kind::Import if !f.package => warn(
                    ErrorCode::UNUSED_IMPORT,
                    format!("«{name}» مستورد ولا يُستعمل"),
                )
                .label(u.name.span, "لا يظهر بعد هذا السطر")
                .help("احذف استيراده"),
                Kind::Var | Kind::Const if !u.top_level || script => warn(
                    ErrorCode::UNUSED_VARIABLE,
                    format!("«{name}» معرّف ولا يُستعمل"),
                )
                .label(u.name.span, "قيمته لا تُقرأ أبداً")
                .help(format!("احذفه، أو سمّه «_{name}» إن كان تركه مقصوداً")),
                Kind::Func | Kind::Class if !u.top_level => warn(
                    ErrorCode::UNUSED_VARIABLE,
                    format!("«{name}» معرّف ولا يُستعمل"),
                )
                .label(u.name.span, "لا يستدعيه شيء في هذه الدالة"),
                _ => continue,
            };
            self.out.push(d);
        }
        for s in &f.facts.shadows {
            let name = self.text(s.name).to_owned();
            self.out.push(match s.outer {
                None => warn(
                    ErrorCode::SHADOWS_BUILTIN,
                    format!("«{name}» اسم مدمج في اللغة، وهذا التعريف يخفيه"),
                )
                .label(s.name.span, format!("بعد هذا لن تعمل «{name}» الأصلية هنا"))
                .help("اختر اسماً آخر يصف ما فيه بدقة".to_string()),
                Some(outer) => warn(
                    ErrorCode::SHADOWS_OUTER,
                    format!("«{name}» يخفي متغيراً خارجياً بالاسم نفسه"),
                )
                .label(s.name.span, "متغير جديد، والخارجي لا يتغير")
                .secondary(outer, "الخارجي عُرّف هنا")
                .help("سمّ أحدهما اسماً آخر، حتى لا يختلطا على القارئ"),
            });
        }
        for i in &f.facts.stuck_waw {
            let name = self.text(*i).to_owned();
            let rest = name.strip_prefix('و').unwrap_or(&name).to_owned();
            self.out.push(
                warn(
                    ErrorCode::STUCK_WAW,
                    format!("هل «{name}» اسم واحد، أم «و» ثم «{rest}»؟"),
                )
                .label(i.span, format!("«{rest}» اسم معرّف هنا أيضاً"))
                .help(format!("إن قصدت الربط فافصل بينهما: و {rest}"))
                .help("وإن كان اسماً واحداً، فاختر اسماً لا يلتبس بالربط"),
            );
        }
    }

    // ───── التسمية ─────

    /// الاسم الواحد يُكتب بشكل واحد: «أحمد» و«احمد» متغير واحد، والقارئ لا يعرف ذلك.
    fn spellings(&mut self, f: &File<'_>) {
        let mut seen: HashMap<Symbol, (String, Span)> = HashMap::new();
        let mut told = vec![];
        for t in f.tokens {
            let TokenKind::Ident(sym) = t.kind else {
                continue;
            };
            let text = strip_marks(self.sm.text(t.span));
            match seen.get(&sym) {
                None => {
                    seen.insert(sym, (text, t.span));
                }
                Some((first, at)) if *first != text && !told.contains(&sym) => {
                    self.out.push(
                        warn(
                            ErrorCode::NAMING,
                            format!("الاسم نفسه مكتوب بشكلين: «{first}» و«{text}»"),
                        )
                        .label(t.span, "ضاد تعدّهما اسماً واحداً")
                        .secondary(*at, "كُتب هنا أول مرة")
                        .fix(
                            format!("اكتبه «{first}»"),
                            t.span,
                            first.clone(),
                        ),
                    );
                    told.push(sym);
                }
                Some(_) => {}
            }
        }
    }

    // ───── الأصناف ─────

    fn classes(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            if let StmtKind::ClassDecl(c) = &s.kind {
                let parent = c.parent.as_ref().and_then(|p| match &p.kind {
                    ExprKind::Name(n) => Some(n.sym),
                    _ => None,
                });
                let init = self.init(c).is_some();
                self.classes.insert(c.name.sym, (parent, init));
            }
        }
    }

    fn init<'c>(&self, c: &'c ClassDecl) -> Option<&'c FuncDecl> {
        c.body.stmts.iter().find_map(|s| match &s.kind {
            StmtKind::FuncDecl(f) => {
                let name = f.name.as_ref()?;
                self.is(name, "بناء").then_some(&**f)
            }
            _ => None,
        })
    }

    fn is_error_name(&self, sym: Symbol) -> bool {
        let name = self.names.resolve(sym);
        name == "خطا" || name == "استثناء" || name.starts_with("خطا_")
    }

    /// هل في آباء الصنف «بناء» يجب استدعاؤها؟ نعرف أصناف هذا الملف وأصناف الأخطاء فقط.
    fn needs_super(&self, parent: Symbol) -> bool {
        let mut next = Some(parent);
        for _ in 0..=self.classes.len() {
            let Some(p) = next else { return false };
            match self.classes.get(&p) {
                Some((_, true)) => return true,
                Some((up, false)) => next = *up,
                None => return self.is_error_name(p),
            }
        }
        false
    }

    fn class(&mut self, c: &ClassDecl) {
        let parent = c.parent.as_ref().and_then(|p| match &p.kind {
            ExprKind::Name(n) => Some(*n),
            _ => None,
        });
        let Some(parent) = parent else { return };
        if self.is_error_name(parent.sym) && !self.is_error_name(c.name.sym) {
            let name = self.text(c.name).to_owned();
            self.out.push(
                warn(
                    ErrorCode::NAMING,
                    format!("«{name}» صنف خطأ، واسمه لا يدل على ذلك"),
                )
                .label(c.name.span, "أسماء أصناف الأخطاء تبدأ بـ «خطأ_»")
                .help(format!("سمّه: خطأ_{name}")),
            );
        }
        if let Some(init) = self.init(c).filter(|_| self.needs_super(parent.sym)) {
            let mut find = CallsSuper {
                names: self.names,
                found: false,
            };
            walk_func(&mut find, init);
            if !find.found {
                let parent = self.text(parent).to_owned();
                let at = init.name.map_or(init.head, |n| n.span);
                self.out.push(
                    warn(
                        ErrorCode::MISSING_SUPER,
                        format!("«بناء» هنا لا تستدعي «بناء» في الأب «{parent}»"),
                    )
                    .label(at, "حقول الأب لن تُجهَّز")
                    .help("أضف في أولها: الأصل().بناء(...)"),
                );
            }
        }
    }

    // ───── الجمل والتعابير ─────

    /// «أ + ب» وحدها في سطر: تُحسب ثم تضيع. الأغلب أن «أرجع» أو الإسناد نُسي.
    fn unused(&mut self, stmts: &[Stmt]) {
        for (i, s) in stmts.iter().enumerate() {
            let StmtKind::Expr(e) = &s.kind else {
                continue;
            };
            if !matches!(
                e.kind,
                ExprKind::Binary { .. } | ExprKind::Unary { .. } | ExprKind::Compare { .. }
            ) {
                continue;
            }
            let shown = self.sm.text(e.span);
            let d = warn(ErrorCode::UNUSED_RESULT, "نتيجة هذا السطر تضيع")
                .label(e.span, "تُحسب ولا يستعملها أحد");
            let d = match (self.in_function > 0 && i + 1 == stmts.len(), &e.kind) {
                (true, _) => d.help(format!("إن كانت ناتج الدالة فاكتب: أرجع {shown}")),
                (_, ExprKind::Compare { .. }) => {
                    d.help("المقارنة لا تغيّر شيئاً. لإعطاء قيمة استخدم = واحدة")
                }
                _ => d.help("احفظها في متغير أو اطبعها، أو احذف السطر"),
            };
            self.out.push(d);
        }
    }

    fn block_rules(&mut self, stmts: &[Stmt]) {
        for w in stmts.windows(2) {
            let word = match w[0].kind {
                StmtKind::Return(_) => "أرجع",
                StmtKind::Raise { .. } => "ارفع",
                StmtKind::Break => "توقف",
                StmtKind::Continue => "تابع",
                _ => continue,
            };
            self.out.push(
                warn(ErrorCode::UNREACHABLE, "هذا السطر لا يُنفَّذ أبداً")
                    .label(w[1].span, format!("يأتي بعد «{word}» في الكتلة نفسها"))
                    .secondary(w[0].span, "هنا يخرج التنفيذ من الكتلة")
                    .help("احذفه، أو انقله قبل ذلك السطر"),
            );
            return;
        }
    }

    /// حالة بعد حالة تطابق كل شيء، أو بعد حالة تفحص القيمة نفسها.
    fn cases(&mut self, cases: &[Case]) {
        let mut before: Vec<&CasePattern> = vec![];
        for c in cases {
            let all = before.iter().find(|p| p.always());
            let same = before.iter().find(|p| match (&p.kind, &c.pattern.kind) {
                (CaseKind::Value(a), CaseKind::Value(b)) => a.kind == b.kind,
                _ => false,
            });
            let found = match (all, same) {
                (Some(p), _) => Some((p.span, "هذه الحالة تطابق كل قيمة")),
                (_, Some(p)) => Some((p.span, "هذه الحالة تفحص القيمة نفسها")),
                _ => None,
            };
            if let Some((first, why)) = found {
                self.out.push(
                    warn(
                        ErrorCode::UNREACHABLE,
                        "هذه الحالة لا يصل إليها التنفيذ أبداً",
                    )
                    .label(c.pattern.span, "حالة سابقة تأخذ كل ما تطابقه")
                    .secondary(first, why)
                    .help("احذفها، أو انقلها قبل تلك الحالة"),
                );
                return;
            }
            if c.guard.is_none() {
                before.push(&c.pattern);
            }
        }
    }

    /// قيمة مدموجة في نص SQL: من كتبها يستطيع أن يغير الأمر كله.
    fn value_in_sql(&mut self, callee: &Expr, args: &[Arg]) {
        let ExprKind::Attr { name, .. } = &callee.kind else {
            return;
        };
        if !RUNS_SQL.contains(&self.names.resolve(name.sym)) {
            return;
        }
        let Some(sql) = args.first().map(|a| &a.value) else {
            return;
        };
        let Some(value) = mixed_in(sql) else { return };
        self.out.push(
            warn(
                ErrorCode::VALUE_IN_SQL,
                "قيمة مدموجة في نص SQL، فمن يكتبها يستطيع أن يغير الأمر",
            )
            .label(value, "قد يكون فيها أمر آخر، لا قيمة")
            .help("اكتب ? مكانها، وأعطِ القيمة في قائمة: نفّذ(\"delete from طلاب where رقم = ?\"، [الرقم])"),
        );
    }

    fn condition(&mut self, e: &Expr, word: &str) {
        let always = match &e.kind {
            ExprKind::Bool(b) => *b,
            _ => return,
        };
        // «طالما صح» حلقة مقصودة تنتهي بـ «توقف».
        if word == "طالما" && always {
            return;
        }
        let (label, help) = if always {
            ("الشرط متحقق دائماً", "احذف «إذا» وأبقِ ما بداخلها")
        } else {
            ("الشرط لا يتحقق أبداً", "احذف هذه الكتلة، فهي لا تعمل")
        };
        self.out.push(
            warn(ErrorCode::CONSTANT_CONDITION, "شرط ثابت لا يغيّر شيئاً")
                .label(e.span, label)
                .help(help),
        );
    }

    /// «التقط» ليس تحتها إلا «تجاوز»، ولا تعليق يقول لماذا.
    fn silent(&mut self, h: &CatchClause) {
        let [only] = &h.body.stmts[..] else { return };
        // من بعد نوع الخطأ إلى آخر سطر «تجاوز».
        let told = self.comments.iter().any(|c| {
            let (from, to) = (h.error.span.end, only.span.end);
            let between = Span::new(only.span.file, to.min(*c) as usize, *c as usize);
            *c >= from && (*c < to || !self.sm.text(between).contains('\n'))
        });
        if only.kind != StmtKind::Pass || told {
            return;
        }
        let shown = self.sm.text(h.error.span).to_owned();
        self.out.push(
            warn(
                ErrorCode::SILENT_CATCH,
                format!("«{shown}» يُلتقط ثم يُهمل بصمت"),
            )
            .label(only.span, "لن يعرف أحد أن شيئاً فشل هنا")
            .help("سجّله، أو أعط قيمة بديلة، أو أعد رفعه: ارفع")
            .help("وإن كان الإهمال مقصوداً فاكتب سببه في تعليق فوق «تجاوز»"),
        );
    }

    /// ٠٫١ + ٠٫٢ ليس ٠٫٣ بالضبط، فالمقارنة بـ «==» تفشل دون سبب ظاهر.
    fn fraction(&mut self, first: &Expr, rest: &[(CmpOp, Expr)]) {
        // ٠٫٥ و٠٫٢٥ تُحفظ بالضبط، و٠٫١ لا.
        fn inexact(e: &Expr) -> bool {
            match &e.kind {
                ExprKind::Float(v) => (v * 1024.0).fract() != 0.0,
                ExprKind::Unary { op, expr } => *op != UnOp::Not && inexact(expr),
                ExprKind::Binary { lhs, rhs, .. } => inexact(lhs) || inexact(rhs),
                _ => false,
            }
        }
        let mut left = first;
        for (op, right) in rest {
            if matches!(op, CmpOp::Eq | CmpOp::NotEq) && (inexact(left) || inexact(right)) {
                let (a, b) = (self.sm.text(left.span), self.sm.text(right.span));
                let not = if *op == CmpOp::NotEq { "ليس " } else { "" };
                let help = format!("قارن بفرق صغير: {not}رياضيات.قريبان({a}، {b})");
                self.out.push(
                    warn(
                        ErrorCode::FRACTION_EQUALITY,
                        format!("«{}» بين كسور عشرية نتيجتها غير مضمونة", op.text()),
                    )
                    .label(
                        left.span.to(right.span),
                        "الحاسوب يقرّب الكسور: ٠٫١ + ٠٫٢ ليس ٠٫٣ بالضبط",
                    )
                    .help(help)
                    .help("وللنقود والحساب الدقيق استخدم وحدة «كسور»"),
                );
            }
            left = right;
        }
    }

    fn broad(&mut self, h: &CatchClause) {
        let one = match &h.error.kind {
            ExprKind::Name(n) if self.is(n, "خطا") || self.is(n, "استثناء") => n,
            _ => return,
        };
        let mut find = Raises(false);
        find.block(&h.body);
        if find.0 {
            return;
        }
        let name = self.text(*one).to_owned();
        self.out.push(
            warn(
                ErrorCode::BROAD_CATCH,
                format!("«التقط {name}» يخفي كل الأخطاء، حتى التي لم تتوقعها"),
            )
            .label(h.error.span, "خطأ إملائي في اسم خاصية سيمر هنا بصمت")
            .help("حدد النوع الذي تتوقعه، مثل: التقط خطأ_قيمة")
            .help("أو أعد رفعه بعد تسجيله: ارفع"),
        );
    }
}

/// دوال تأخذ أمر SQL: لقاعدة_بيانات، ولمكتبات بايثون.
const RUNS_SQL: &[&str] = &[
    "نفذ",
    "نفذ_لكل",
    "استعلم",
    "اول",
    "قيمة",
    "execute",
    "executemany",
];

/// مكان أول قيمة في نص يبدأ بأمر SQL: داخل الأقواس، أو بعد «+».
fn mixed_in(e: &Expr) -> Option<Span> {
    fn is_sql(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Str(parts) => matches!(parts.first(), Some(StrPart::Text(t)) if starts(t)),
            ExprKind::Binary { lhs, .. } => is_sql(lhs),
            _ => false,
        }
    }
    fn starts(text: &str) -> bool {
        let word = text.split_whitespace().next().unwrap_or("");
        ["select", "insert", "update", "delete", "replace", "with"]
            .iter()
            .any(|w| word.eq_ignore_ascii_case(w))
    }
    fn value(e: &Expr) -> Option<Span> {
        match &e.kind {
            ExprKind::Str(parts) => parts.iter().find_map(|p| match p {
                StrPart::Expr(e) => Some(e.span),
                StrPart::Text(_) => None,
            }),
            ExprKind::Binary {
                op: BinOp::Add,
                lhs,
                rhs,
            } => value(lhs).or_else(|| value(rhs)),
            _ => Some(e.span),
        }
    }
    is_sql(e).then(|| value(e)).flatten()
}

struct CallsSuper<'a> {
    names: &'a Interner,
    found: bool,
}

impl Visitor for CallsSuper<'_> {
    fn expr(&mut self, e: &Expr) {
        if let ExprKind::Attr { obj, name } = &e.kind {
            let of_super = matches!(&obj.kind, ExprKind::Super)
                || matches!(&obj.kind, ExprKind::Call { callee, .. } if callee.kind == ExprKind::Super);
            self.found |= of_super && self.names.resolve(name.sym) == "بناء";
        }
        walk_expr(self, e);
    }
}

/// هل في الكتلة «ارفع»؟
struct Raises(bool);

impl Visitor for Raises {
    fn stmt(&mut self, s: &Stmt) {
        self.0 |= matches!(s.kind, StmtKind::Raise { .. });
        walk_stmt(self, s);
    }
}

impl Visitor for Linter<'_> {
    fn block(&mut self, b: &Block) {
        self.block_rules(&b.stmts);
        self.unused(&b.stmts);
        for s in &b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::If { branches, .. } => {
                for (cond, _) in branches {
                    self.condition(cond, "إذا");
                }
            }
            StmtKind::While { cond, .. } => self.condition(cond, "طالما"),
            StmtKind::Match { cases, .. } => self.cases(cases),
            StmtKind::Try { handlers, .. } => {
                for h in handlers {
                    self.broad(h);
                    self.silent(h);
                }
            }
            StmtKind::FuncDecl(_) => {
                self.in_function += 1;
                walk_stmt(self, s);
                self.in_function -= 1;
                return;
            }
            StmtKind::ClassDecl(c) => {
                self.class(c);
                self.in_class += 1;
                walk_stmt(self, s);
                self.in_class -= 1;
                return;
            }
            _ => {}
        }
        walk_stmt(self, s);
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Compare { first, rest } => {
                self.fraction(first, rest);
                let mut left = &**first;
                for (op, right) in rest {
                    let word = match op {
                        CmpOp::Eq => "هو",
                        CmpOp::NotEq => "هو ليس",
                        _ => {
                            left = right;
                            continue;
                        }
                    };
                    if left.kind == ExprKind::Null || right.kind == ExprKind::Null {
                        let other = if right.kind == ExprKind::Null {
                            left
                        } else {
                            right
                        };
                        let shown = self.sm.text(other.span);
                        let span = left.span.to(right.span);
                        self.out.push(
                            warn(
                                ErrorCode::COMPARE_NULL,
                                format!("للمقارنة مع «عدم» استخدم «{word}»"),
                            )
                            .label(
                                span,
                                format!("كائن يعرّف عامل {} قد يغيّر النتيجة", op.text()),
                            )
                            .fix(
                                format!("اكتب «{shown} {word} عدم»"),
                                span,
                                format!("{shown} {word} عدم"),
                            ),
                        );
                    }
                    left = right;
                }
            }
            ExprKind::Call { callee, args } => self.value_in_sql(callee, args),
            ExprKind::Attr { obj, name } => {
                let shown = self.text(*name).to_owned();
                let private = shown.starts_with('_') && !shown.starts_with("__");
                if private && self.in_class == 0 {
                    self.out.push(
                        warn(
                            ErrorCode::PRIVATE_ACCESS,
                            format!("«{shown}» خاص بصنفه، ويُستعمل هنا من خارجه"),
                        )
                        .label(name.span, "الشرطة في أول الاسم تعني أنه قد يتغير دون إعلان")
                        .secondary(obj.span, "هذا الكائن")
                        .help("استعمل دالة أو خاصية عامة من الصنف، أو أضف واحدة"),
                    );
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}
