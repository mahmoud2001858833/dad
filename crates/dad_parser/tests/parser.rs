//! اختبارات المحلل النحوي: الأولويات، والأخطاء بمواقعها، والتعافي، وعدم الانهيار.

use dad_ast::*;
use dad_diagnostics::Diagnostic;
use dad_lexer::{tokenize, Token, TokenKind};
use dad_parser::parse;
use dad_span::{FileId, Interner, SourceMap, Span};
use proptest::prelude::*;

fn parse_src(src: &str) -> (Program, Vec<Diagnostic>, Interner) {
    let mut names = Interner::new();
    let (tokens, mut diags) = tokenize(src, FileId(0), &mut names);
    let (program, more) = parse(tokens, src, &mut names);
    diags.extend(more);
    (program, diags, names)
}

/// (الرمز، السطر، العمود) لكل خطأ بترتيب ظهوره.
fn errors(src: &str) -> Vec<(u16, usize, usize)> {
    let mut sm = SourceMap::new();
    let f = sm.add("t", src);
    let (_, d, _) = parse_src(src);
    d.iter()
        .map(|d| {
            let lc = sm.line_col(f, d.primary_span().unwrap().start as usize);
            (d.code.0, lc.line, lc.col)
        })
        .collect()
}

/// التعبير بأقواس كاملة تُظهر كيف جمّعه المحلل.
fn show(e: &Expr, n: &Interner) -> String {
    let s = |e: &Expr| show(e, n);
    match &e.kind {
        ExprKind::Int(IntLit::Small(v)) => v.to_string(),
        ExprKind::Bool(b) => if *b { "صح" } else { "خطأ" }.into(),
        ExprKind::Null => "عدم".into(),
        ExprKind::Name(i) => n.resolve(i.sym).into(),
        ExprKind::Binary { op, lhs, rhs } => format!("({} {} {})", s(lhs), op.text(), s(rhs)),
        ExprKind::Logical { op, lhs, rhs } => format!("({} {} {})", s(lhs), op.text(), s(rhs)),
        ExprKind::Unary { op, expr } => format!("({} {})", op.text(), s(expr)),
        ExprKind::Compare { first, rest } => {
            let tail: String = rest
                .iter()
                .map(|(o, e)| format!(" {} {}", o.text(), s(e)))
                .collect();
            format!("({}{tail})", s(first))
        }
        ExprKind::IfExpr { cond, then, else_ } => {
            format!("({} ؟ {} : {})", s(cond), s(then), s(else_))
        }
        ExprKind::Call { callee, args } => {
            format!(
                "{}({})",
                s(callee),
                args.iter()
                    .map(|a| s(&a.value))
                    .collect::<Vec<_>>()
                    .join("، ")
            )
        }
        ExprKind::Attr { obj, name } => format!("{}.{}", s(obj), n.resolve(name.sym)),
        ExprKind::Index { obj, index } => format!("{}[{}]", s(obj), s(index)),
        k => format!("{k:?}"),
    }
}

fn expr(src: &str) -> String {
    let (p, d, n) = parse_src(src);
    assert!(d.is_empty(), "{src}: {d:?}");
    match &p.stmts[0].kind {
        StmtKind::Expr(e) => show(e, &n),
        k => panic!("{k:?}"),
    }
}

#[test]
fn precedence_table() {
    for (src, want) in [
        ("١ + ٢ * ٣", "(1 + (2 * 3))"),
        ("(١ + ٢) * ٣", "((1 + 2) * 3)"),
        ("ا + ب * ج - د", "((ا + (ب * ج)) - د)"),
        ("١ - ٢ - ٣", "((1 - 2) - 3)"),
        ("٨ / ٤ // ٢ % ٣", "(((8 / 4) // 2) % 3)"),
        ("-٢ ** ٢", "(- (2 ** 2))"),
        ("٢ ** -١", "(2 ** (- 1))"),
        ("٢ ** ٣ ** ٢", "(2 ** (3 ** 2))"),
        ("٢ ** ٣ * ٤", "((2 ** 3) * 4)"),
        ("-س * ٢", "((- س) * 2)"),
        ("ليس ا == ب", "(ليس (ا == ب))"),
        ("ا أو ب و ج", "(ا أو (ب و ج))"),
        ("ليس ا و ب", "((ليس ا) و ب)"),
        ("ليس ليس ا", "(ليس (ليس ا))"),
        ("ا + ١ < ب * ٢", "((ا + 1) < (ب * 2))"),
        ("٠ < س < ١٠", "(0 < س < 10)"),
        ("ا ليس في ب", "(ا ليس في ب)"),
        ("ا هو ليس عدم", "(ا هو ليس عدم)"),
        ("ا في ب و ج هو د", "((ا في ب) و (ج هو د))"),
        (
            "ا إذا ب أو ج وإلا د إذا هـ وإلا ز",
            "((ب أو ج) ؟ ا : (ه ؟ د : ز))",
        ),
        ("ا.ب(١)[٢].ج ** ٢", "(ا.ب(1)[2].ج ** 2)"),
        ("-ا.ب", "(- ا.ب)"),
    ] {
        assert_eq!(expr(src), want, "{src}");
    }
}

#[test]
fn whole_syntax_is_accepted() {
    let src = r#"
من رياضيات استورد جذر، ط باسم باي
من ..أدوات استورد شيء
استورد أ.ب باسم ج
ثابت حد: عدد = ٥٠
متغير ق: قائمة[عدد] = [١، ٢، ٣،]
دالة جمع(أ: عدد، ب = ٢، *الباقي، **خيارات) -> عدد
    خارجي س
    عام ص
    إذا أ > ب
        أرجع
    وإلا إذا أ == ب
        أرجع أ
    وإلا
        تجاوز
    انتهى
انتهى
صنف طفل يرث أب
    متغير عدد_الأطفال = ٠
    دالة بناء(ذات، اسم)
        الأصل().بناء(اسم)
        ذات.اسم = اسم
    انتهى
انتهى
حاول
    ارفع خطأ("أ")
التقط خطأ_قيمة باسم خ
    اطبع(خ)
التقط خطأ
    ارفع
التقط (خطأ_نوع، خطأ_قيمة)
    ارفع خطأ("ب") بسبب خ
أخيراً
    أكد س == ١، "رسالة"
انتهى
طالما صح
    لكل (أ، ب) في د.عناصر()
        توقف
    انتهى
    لكل أ، ب في د
        تابع
    انتهى
انتهى
ق[١] = س[::٢]
ق[٠] += ١
احذف ق[٠]، س
متغير ض = دالة(س) => س * ٢
رتب(ق، المفتاح = دالة(ط) => ط.المعدل، *أ، **ب)
متغير م = [س * س لكل س في ق إذا س > ٢ لكل ص في س]
متغير ن = {ك: ق لكل ك، ق في د}
مجموع(س لكل س في ق)
متغير هـ = {"أ": ١، "ب": (١،)، "ج": ()، "د": {}}
"#;
    assert_eq!(errors(src), []);
}

#[test]
fn spans_cover_the_text() {
    let src = "متغير س = (١ + ٢) * ٣";
    let (p, _, _) = parse_src(src);
    let StmtKind::VarDecl { value, .. } = &p.stmts[0].kind else {
        panic!()
    };
    let text = |s: Span| &src[s.start as usize..s.end as usize];
    assert_eq!(text(p.stmts[0].span), src);
    assert_eq!(text(value.span), "(١ + ٢) * ٣");
}

#[test]
fn each_error_with_its_place() {
    for (src, want) in [
        ("اطبع(١ ٢)", (201, 1, 8)),
        ("متغير س = ١ +", (202, 1, 13)),
        ("س = * ٢", (202, 1, 5)),
        ("متغير إذا = ٥", (203, 1, 7)),
        ("إذا س = ٥\nانتهى", (204, 1, 7)),
        ("طالما س = ٥\nانتهى", (204, 1, 9)),
        ("إذا س:\nانتهى", (201, 1, 6)),
        ("وإلا\n", (206, 1, 1)),
        ("إذا س\nوإلا\nوإلا\nانتهى", (206, 3, 1)),
        ("انتهى", (207, 1, 1)),
        ("٥ = س", (208, 1, 1)),
        ("ق() = ١", (208, 1, 1)),
        ("اطبع(\"أ\"", (209, 1, 5)),
        ("س = [١، ٢", (209, 1, 5)),
        ("اطبع \"أ\"", (210, 1, 6)),
        ("if س > ٥\n", (210, 1, 1)),
        ("أرجع ٥", (211, 1, 1)),
        ("توقف", (212, 1, 1)),
        ("طالما صح\nدالة ف()\nتابع\nانتهى\nانتهى", (212, 3, 1)),
        ("دالة ف(أ، أ)\nانتهى", (214, 1, 11)),
        ("دالة ف(أ = ١، ب)\nانتهى", (214, 1, 15)),
        ("ف(أ = ١، ٢)", (214, 1, 10)),
        ("ارفع", (220, 1, 1)),
        ("صنف أ\nدالة ف(س)\nانتهى\nانتهى", (221, 2, 6)),
        ("حاول\nالتقط\nانتهى", (223, 2, 1)),
        ("من أ استورد *", (224, 1, 13)),
        ("\"أ {}\"", (216, 1, 4)),
        ("متغير س", (217, 1, 7)),
        ("حاول\nانتهى", (218, 1, 1)),
        ("اطبع(١))", (219, 1, 8)),
    ] {
        assert_eq!(errors(src), [want], "{src}");
    }
}

#[test]
fn scattered_errors_are_all_reported() {
    let src = "متغير = ٥\nاطبع(١)\nإذا س = ٣\n    اطبع(س +)\nانتهى\nمتغير ص = ٢\n٧ = ص\n";
    assert_eq!(
        errors(src),
        [(201, 1, 7), (204, 3, 7), (202, 4, 12), (208, 7, 1)]
    );
}

#[test]
fn unclosed_bracket_does_not_hide_the_rest() {
    let src = "اطبع(\"أ\"\nاطبع(\"ب\")\nمتغير س = ٥ = ٦\nاطبع((١ + ٢)\nمتغير ص\n";
    assert_eq!(
        errors(src),
        [(209, 1, 5), (210, 3, 13), (209, 4, 5), (217, 5, 7)]
    );
}

#[test]
fn missing_comma_across_lines_is_one_error() {
    assert_eq!(
        errors("متغير ق = [\n  ١\n  ٢،\n  ٣\n]\nاطبع(ق)\n"),
        [(201, 2, 4)]
    );
}

#[test]
fn lexical_errors_do_not_cascade() {
    assert_eq!(
        errors("متغير س = ٣ × ٤\nمتغير ص = $\nاطبع(\"أ)\nس = ١\n"),
        [(101, 1, 13), (101, 2, 11), (102, 3, 6)]
    );
}

fn block_error(src: &str) -> (usize, Option<usize>) {
    let mut sm = SourceMap::new();
    let f = sm.add("t", src);
    let (_, d, _) = parse_src(src);
    assert_eq!(
        d.iter().map(|d| d.code.0).collect::<Vec<_>>(),
        [205],
        "{src}\n{d:?}"
    );
    let line = |s: Span| sm.line_col(f, s.start as usize).line;
    let guess = d[0]
        .labels
        .iter()
        .find(|l| !l.primary)
        .map(|l| line(l.span));
    (line(d[0].primary_span().unwrap()), guess)
}

#[test]
fn missing_end_is_located_by_indentation() {
    // الكتلة وحدها.
    assert_eq!(block_error("إذا س\n    اطبع(١)\nاطبع(٢)\n"), (1, Some(3)));
    // «انتهى» الخارجية أغلقت الداخلية، والملام هو الداخلية.
    assert_eq!(
        block_error("طالما س\n    إذا ص\n        اطبع(١)\nانتهى\nاطبع(٢)\n"),
        (2, Some(4))
    );
    // «وإلا» في مستوى «إذا» ليست مكان النقص.
    assert_eq!(
        block_error("إذا س\n    اطبع(١)\nوإلا\n    اطبع(٢)\nاطبع(٣)\n"),
        (1, Some(5))
    );
    // لا توجد إزاحة تساعد.
    assert_eq!(block_error("إذا س\n    اطبع(١)"), (1, None));
}

#[test]
fn applying_the_missing_end_fix_solves_it() {
    for src in [
        "طالما س\n    إذا ص\n        اطبع(١)\nانتهى\n",
        "إذا س\n    اطبع(١)",
        "إذا س\n    اطبع(١)\nاطبع(٢)\n",
    ] {
        let (_, d, _) = parse_src(src);
        let (span, text) = &d[0].fixes[0].edits[0];
        let mut fixed = src.to_owned();
        fixed.replace_range(span.start as usize..span.end as usize, text);
        assert_eq!(errors(&fixed), [], "{fixed}");
    }
}

#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    // البرنامج الحقيقي يعمل في خيط مكدسه مئات الميغابايت، وخيط الاختبار الافتراضي ٢ فقط.
    let worker = std::thread::Builder::new().stack_size(16 << 20);
    worker.spawn(deep_nesting).unwrap().join().unwrap();
}

fn deep_nesting() {
    let deep = |n: usize| format!("س = {}١{}", "(".repeat(n), ")".repeat(n));
    assert_eq!(errors(&deep(200)), []);
    let e = errors(&deep(1000));
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].0, 213);
    for src in [
        "-".repeat(100_000),
        "ليس ".repeat(50_000),
        "[".repeat(100_000),
        "إذا س\n".repeat(20_000),
    ] {
        assert!(errors(&src).iter().any(|e| e.0 == 213));
    }
}

#[test]
fn errors_inside_cases_do_not_spread() {
    let src = "طابق س\n    حالة ١ +\n        إذا ص\n        انتهى\n    حالة _\n        اطبع(٢)\nانتهى\nمتغير\n";
    let found = errors(src);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!((found[0].1, found[1]), (2, (201, 8, 6)));
}

fn pieces() -> impl Strategy<Value = String> {
    let bits = [
        "متغير ",
        "ثابت ",
        "إذا ",
        "وإلا ",
        "طالما ",
        "لكل ",
        "في ",
        "دالة ",
        "صنف ",
        "انتهى",
        "أرجع ",
        "حاول",
        "التقط ",
        "أخيراً",
        "طابق ",
        "من ",
        "استورد ",
        "باسم ",
        "ليس ",
        "هو ",
        "و ",
        "أو ",
        "س",
        " ص ",
        "٥",
        "\"",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "=",
        "==",
        "=>",
        "->",
        "+",
        "-",
        "**",
        "*",
        "،",
        ":",
        ".",
        "\n",
        "\n",
        "\n    ",
        "؛",
        "@",
        " ",
    ];
    prop::collection::vec(prop::sample::select(bits.to_vec()), 0..80).prop_map(|v| v.concat())
}

fn any_kind() -> impl Strategy<Value = TokenKind> {
    use TokenKind::*;
    prop::sample::select(vec![
        KwVar,
        KwIf,
        KwElse,
        KwWhile,
        KwFor,
        KwIn,
        KwFunc,
        KwEnd,
        KwReturn,
        KwClass,
        KwTry,
        KwCatch,
        KwFinally,
        KwMatch,
        KwCase,
        KwNot,
        KwIs,
        KwAnd,
        StrStart,
        StrPart("أ".into()),
        InterpStart,
        InterpEnd,
        StrEnd,
        LParen,
        RParen,
        LBracket,
        RBracket,
        LBrace,
        RBrace,
        Comma,
        Colon,
        Dot,
        Eq,
        FatArrow,
        Plus,
        Minus,
        StarStar,
        Newline,
        Error,
        Eof,
        Int(IntLit::Small(1)),
        Ident(dad_span::Symbol(0)),
    ])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(5000))]

    #[test]
    fn never_panics_and_always_ends(src in pieces()) { parse_src(&src); }

    /// رموز عشوائية تماماً، حتى ما لا ينتجه المحلل اللفظي أبداً.
    #[test]
    fn survives_any_token_sequence(kinds in prop::collection::vec((any_kind(), any::<bool>()), 0..60)) {
        let span = Span::new(FileId(0), 0, 0);
        let mut toks: Vec<Token> =
            kinds.into_iter().map(|(kind, line_start)| Token { kind, span, line_start }).collect();
        toks.push(Token { kind: TokenKind::Eof, span, line_start: false });
        parse(toks, "", &mut Interner::new());
    }

    /// برنامج ناجح لا يحتوي أي عقدة خطأ.
    #[test]
    fn clean_programs_have_no_error_nodes(src in pieces()) {
        let (p, d, _) = parse_src(&src);
        if d.iter().all(|d| !d.is_error()) {
            prop_assert!(!format!("{p:?}").contains("Error"), "{src}");
        }
    }
}
