//! اختبارات المحلل اللفظي من خارجه، كما تستخدمه بقية الحزم.

use dad_diagnostics::Diagnostic;
use dad_lexer::{tokenize, IntLit, Token, TokenKind, KEYWORDS};
use dad_span::{FileId, Interner, SourceMap};
use proptest::prelude::*;
use TokenKind::*;

fn lex(src: &str) -> (Vec<Token>, Vec<Diagnostic>, Interner) {
    let mut i = Interner::new();
    let (t, d) = tokenize(src, FileId(0), &mut i);
    (t, d, i)
}

fn kinds(src: &str) -> Vec<TokenKind> {
    let (t, d, _) = lex(src);
    assert!(d.is_empty(), "{src}: {d:?}");
    t.into_iter()
        .map(|t| t.kind)
        .filter(|k| !matches!(k, Newline | Eof))
        .collect()
}

/// الرموز بصورة قصيرة سهلة القراءة، والأسماء بشكلها المطبَّع.
fn brief(src: &str) -> String {
    let (t, _, i) = lex(src);
    t.iter()
        .map(|t| match &t.kind {
            Ident(s) => i.resolve(*s).to_owned(),
            Int(IntLit::Small(n)) => n.to_string(),
            StrPart(s) => format!("{s:?}"),
            k => format!("{k:?}"),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn codes(src: &str) -> Vec<u16> {
    lex(src).1.iter().map(|d| d.code.0).collect()
}

/// (الرمز، السطر، العمود) لكل تشخيص.
fn places(src: &str) -> Vec<(u16, usize, usize)> {
    let mut sm = SourceMap::new();
    let f = sm.add("t", src);
    let mut i = Interner::new();
    let (_, d) = tokenize(src, f, &mut i);
    d.iter()
        .map(|d| {
            let lc = sm.line_col(f, d.primary_span().unwrap().start as usize);
            (d.code.0, lc.line, lc.col)
        })
        .collect()
}

#[test]
fn the_example_from_the_plan() {
    let (t, d, _) = lex("متغير المجموع = ١٠ + ٥\n");
    assert!(d.is_empty());
    let got: Vec<_> = t.iter().map(|t| (t.span.start, t.span.end)).collect();
    assert_eq!(
        got,
        [
            (0, 10),
            (11, 25),
            (26, 27),
            (28, 32),
            (33, 34),
            (35, 37),
            (37, 38),
            (38, 38)
        ]
    );
}

#[test]
fn every_keyword_in_every_spelling() {
    for (norm, text) in KEYWORDS {
        assert_eq!(kinds(norm), kinds(text));
        assert!(!matches!(kinds(text)[0], Ident(_)), "{text}");
        let stretched: String = text.chars().flat_map(|c| [c, '\u{064E}']).collect();
        assert_eq!(kinds(&stretched), kinds(text), "{text} مع التشكيل");
    }
}

#[test]
fn spellings_of_one_name_are_one_symbol() {
    let want = brief("اطبع");
    for s in ["أطبع", "إطبع", "اطبـــع", "اِطْبَعْ"] {
        assert_eq!(brief(s), want, "{s}");
    }
}

#[test]
fn keyword_inside_a_longer_word_is_a_name() {
    assert_eq!(brief("وإلا"), "KwElse Newline Eof");
    assert_eq!(
        brief("ولديه خطأ_قيمة وطالما"),
        "ولديه خطا_قيمة وطالما Newline Eof"
    );
    assert_eq!(brief("س و ص"), "س KwAnd ص Newline Eof");
}

#[test]
fn numbers() {
    assert_eq!(kinds("١٢٣ 123 ۱۲۳"), vec![Int(IntLit::Small(123)); 3]);
    assert_eq!(kinds("٣٫٢٥ 3.25 ٣.٢٥"), vec![Float(3.25); 3]);
    assert_eq!(
        kinds("١_٠٠٠_٠٠٠ 1_000_000"),
        vec![Int(IntLit::Small(1_000_000)); 2]
    );
    assert_eq!(
        kinds("١٫٥e٣ 1.5e-3 2E2"),
        [Float(1500.0), Float(0.0015), Float(200.0)]
    );
    assert_eq!(kinds("0x1F"), [Int(IntLit::Small(31))]);
    assert_eq!(
        kinds("٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٨"),
        [Int(IntLit::Big("9223372036854775808".into()))]
    );
}

#[test]
fn dot_after_a_name_is_not_decimal() {
    assert_eq!(brief("س.طول"), "س Dot طول Newline Eof");
    assert_eq!(brief("١.س"), "1 Dot س Newline Eof");
    assert_eq!(
        brief("مدى(١، ٢).طول"),
        "مدي LParen 1 Comma 2 RParen Dot طول Newline Eof"
    );
}

#[test]
fn mixed_digits_point_at_the_change() {
    assert_eq!(places("١٢3"), [(104, 1, 3)]);
    assert_eq!(places("متغير س = 12٣"), [(104, 1, 13)]);
    assert_eq!(places("٣٫14"), [(104, 1, 3)]);
}

#[test]
fn bad_numbers() {
    assert_eq!(codes("١.٢.٣"), [105]);
    assert_eq!(codes("١__٢"), [105]);
    assert_eq!(codes("١٢_"), [105]);
    assert_eq!(codes("0xZZ"), [105]);
    assert_eq!(codes("1e999"), [105]);
    assert_eq!(codes("٢س"), [106]);
    assert_eq!(codes("٠x١F"), [106]);
}

#[test]
fn both_commas_are_one_token() {
    assert_eq!(kinds("،,"), [Comma, Comma]);
}

#[test]
fn semicolon_is_reported_and_ends_the_statement() {
    assert_eq!(codes("س = ١؛ ص = ٢;"), [110, 110]);
    assert_eq!(brief("س؛ ص"), "س Newline ص Newline Eof");
}

#[test]
fn strings_and_escapes() {
    assert_eq!(brief("\"مرحبا\""), "StrStart \"مرحبا\" StrEnd Newline Eof");
    assert_eq!(
        brief("«قال \"نعم\"»"),
        "StrStart \"قال \\\"نعم\\\"\" StrEnd Newline Eof"
    );
    assert_eq!(
        kinds(r#""أ\n\t\\\"\u{0628}""#)[1],
        StrPart("أ\n\t\\\"ب".into())
    );
    assert_eq!(kinds("\"{{س}}\"")[1], StrPart("{س}".into()));
    assert_eq!(kinds("\"\""), [StrStart, StrEnd]);
    assert_eq!(codes(r#""\ق""#), [107]);
    assert_eq!(codes(r#""\u{FFFFFFFF}""#), [107]);
    assert_eq!(codes("\"أ } ب\""), [108]);
}

#[test]
fn text_inside_strings_is_never_normalized() {
    assert_eq!(
        kinds("\"أُحِبُّ الـــعربية ى\"")[1],
        StrPart("أُحِبُّ الـــعربية ى".into())
    );
}

#[test]
fn triple_strings_span_lines() {
    assert_eq!(
        kinds("\"\"\"أ\r\nب \"س\" {١}\"\"\"")[1],
        StrPart("أ\nب \"س\" ".into())
    );
}

#[test]
fn nested_interpolation() {
    assert_eq!(
        brief("\"أ {ق[\"ب {ج}\"]} د\""),
        "StrStart \"أ \" InterpStart ق LBracket StrStart \"ب \" InterpStart ج InterpEnd StrEnd RBracket InterpEnd \" د\" StrEnd Newline Eof"
    );
    assert_eq!(
        brief("\"{ {١: ٢} }\""),
        "StrStart InterpStart LBrace 1 Colon 2 RBrace InterpEnd StrEnd Newline Eof"
    );
}

#[test]
fn unclosed_strings_point_at_their_start() {
    assert_eq!(places("اطبع(\"مرحبا)\nس = ١\n"), [(102, 1, 6)]);
    assert_eq!(places("س = «أهلاً"), [(102, 1, 5)]);
    assert_eq!(places("\n\"\"\"أ\nب"), [(102, 2, 1)]);
    assert_eq!(places("اطبع(\"قيمة {س\")\nص = ١\n"), [(111, 1, 12)]);
    // السطر التالي يبقى سليماً.
    assert!(brief("اطبع(\"مرحبا)\nس = ١").ends_with("Newline س Eq 1 Newline Eof"));
}

#[test]
fn quotes_pasted_from_word() {
    assert_eq!(codes("اطبع(“مرحبا”)"), [109]);
    assert_eq!(codes("اطبع('مرحبا')"), [109]);
    let d = &lex("“أ”").1[0];
    assert_eq!(d.fixes[0].edits[0].1, "\"أ\"");
}

#[test]
fn hidden_characters() {
    assert_eq!(places("متغير \u{200F}س = ١"), [(103, 1, 7)]);
    assert_eq!(places("اط\u{202E}بع"), [(103, 1, 3)]);
    assert_eq!(places("اط\u{200C}بع"), [(112, 1, 3)]);
    assert_eq!(codes("\"أ\u{200F}ب\" # \u{200F}"), Vec::<u16>::new());
    assert_eq!(codes("# \u{202E}"), [113]);
    // الاسم نفسه يبقى مفهوماً بعد التشخيص.
    assert_eq!(brief("اط\u{200C}بع"), "اطبع Newline Eof");
}

#[test]
fn mixed_scripts_warn_per_part() {
    assert_eq!(codes("عددx"), [114]);
    assert_eq!(codes("ملف_csv"), Vec::<u16>::new());
    assert_eq!(codes("ـــ"), [116]);
}

#[test]
fn comments() {
    assert_eq!(
        kinds("# أ\n## ب\n#[ ج #[ د ]# هـ ]#"),
        [Comment, DocComment, Comment]
    );
    assert_eq!(codes("#[ أ"), [115]);
}

#[test]
fn newlines() {
    assert_eq!(
        brief("\n\nأ\n\n\n# تعليق\nب\n\n"),
        "ا Newline Comment ب Newline Eof"
    );
    assert_eq!(
        brief("ق(١،\n٢)\nأ"),
        "ق LParen 1 Comma 2 RParen Newline ا Newline Eof"
    );
    assert_eq!(brief("أ +\nب"), "ا Plus ب Newline Eof");
    assert_eq!(brief("أ =\nب"), "ا Eq Newline ب Newline Eof");
    assert_eq!(brief("أ\r\nب\r\n"), "ا Newline ب Newline Eof");
}

#[test]
fn edge_files() {
    assert_eq!(brief(""), "Eof");
    assert_eq!(brief("\n \n"), "Eof");
    assert_eq!(brief("\u{FEFF}أ"), "ا Newline Eof");
}

#[test]
fn reports_all_errors_not_just_the_first() {
    let src = "متغير أ = ١٢3\nمتغير ب = ٢س\nمتغير ج = ٣ × ٤\nمتغير د = \"نص\nمتغير هـ = ١؛\n";
    assert_eq!(
        places(src),
        [
            (104, 1, 13),
            (106, 2, 11),
            (101, 3, 13),
            (102, 4, 11),
            (110, 5, 13)
        ]
    );
}

#[test]
fn unknown_symbols_suggest_the_right_one() {
    for (src, want) in [
        ("×", "*"),
        ("÷", "/"),
        ("≥", ">="),
        ("&&", " و "),
        ("٪", "%"),
    ] {
        assert_eq!(lex(src).1[0].fixes[0].edits[0].1, want, "{src}");
    }
}

/// محارف تثير كل مسارات المحلل، بدل الاعتماد على الحظ في العشوائية الكاملة.
fn spicy() -> impl Strategy<Value = String> {
    let bits = [
        "\"", "\"\"\"", "«", "»", "{", "}", "{{", "}}", "(", ")", "[", "]", "#", "#[", "]#", "\n",
        "\r\n", "\r", " ", "\\", "\\u{", "٣", "5", "۴", "٫", ".", "_", "e", "0x", "س", "ـ", "َ",
        "و", "وإلا", "،", "؛", "\u{202E}", "\u{200C}", "\u{FEFF}", "“", "'", "+", "**", "=", "🎉",
        "×",
    ];
    prop::collection::vec(prop::sample::select(bits.to_vec()), 0..40).prop_map(|v| v.concat())
}

fn check(src: &str) {
    let (t, d, _) = lex(src);
    assert_eq!(t.last().map(|t| &t.kind), Some(&Eof));
    let mut previous = 0;
    for t in &t {
        assert!(t.span.start <= t.span.end && t.span.end as usize <= src.len());
        assert!(t.span.start >= previous, "رمز يرجع إلى الوراء");
        previous = t.span.start;
        assert!(
            src.is_char_boundary(t.span.start as usize)
                && src.is_char_boundary(t.span.end as usize)
        );
    }
    let count = |a: TokenKind| t.iter().filter(|t| t.kind == a).count();
    assert_eq!(count(StrStart), count(StrEnd));
    assert_eq!(count(InterpStart), count(InterpEnd));
    if count(Error) > 0 {
        assert!(!d.is_empty(), "رمز خطأ بلا تشخيص");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(5000))]

    #[test]
    fn never_panics_on_any_text(src in ".*") { check(&src); }

    #[test]
    fn never_panics_on_tricky_text(src in spicy()) { check(&src); }
}
