use dad_span::{Span, Symbol};

#[derive(Clone, Debug, PartialEq)]
pub enum IntLit {
    Small(i64),
    /// أكبر من i64: أرقامه العشرية الغربية، ويحوّلها المفسّر إلى عدد كبير.
    Big(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// أول رمز في سطره. يحتاجه المحلل النحوي للتعافي من الأخطاء.
    pub line_start: bool,
}

/// جدول الكلمات المفتاحية: النوع، ثم الشكل المطبَّع للمقارنة، ثم الشكل القياسي للعرض.
macro_rules! token_kinds {
    ($($kw:ident $norm:literal $text:literal;)*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum TokenKind {
            $($kw,)*
            Ident(Symbol),
            Int(IntLit),
            Float(f64),
            StrStart,
            StrPart(String),
            InterpStart,
            InterpEnd,
            StrEnd,
            Plus, Minus, Star, Slash, SlashSlash, Percent, StarStar,
            Eq, EqEq, NotEq, Lt, Gt, LtEq, GtEq,
            PlusEq, MinusEq, StarEq, SlashEq, SlashSlashEq, PercentEq, StarStarEq,
            LParen, RParen, LBracket, RBracket, LBrace, RBrace,
            Comma, Dot, Colon, Arrow, FatArrow, Pipe, Amp, At,
            /// ؟. و؟؟ و|>
            SafeDot, Coalesce, Pour,
            Newline,
            Eof,
            Comment,
            DocComment,
            /// جزء لم يفهمه المحلل، وقد سُجّل له تشخيص.
            Error,
        }

        /// كل الكلمات المفتاحية: (الشكل المطبَّع، الشكل القياسي).
        pub const KEYWORDS: &[(&str, &str)] = &[$(($norm, $text)),*];

        /// يبحث عن كلمة مفتاحية بشكلها المطبَّع.
        pub fn keyword(normalized: &str) -> Option<TokenKind> {
            match normalized {
                $($norm => Some(TokenKind::$kw),)*
                _ => None,
            }
        }

        /// الشكل القياسي للكلمة المفتاحية، أو None إن لم يكن الرمز كلمة مفتاحية.
        pub fn keyword_text(kind: &TokenKind) -> Option<&'static str> {
            match kind {
                $(TokenKind::$kw => Some($text),)*
                _ => None,
            }
        }
    };
}

token_kinds! {
    KwVar "متغير" "متغير";
    KwConst "ثابت" "ثابت";
    KwIf "اذا" "إذا";
    KwElse "والا" "وإلا";
    KwWhile "طالما" "طالما";
    KwFor "لكل" "لكل";
    KwIn "في" "في";
    KwBreak "توقف" "توقف";
    KwContinue "تابع" "تابع";
    KwFunc "دالة" "دالة";
    KwReturn "ارجع" "أرجع";
    KwEnd "انتهي" "انتهى";
    KwTrue "صح" "صح";
    KwFalse "خطا" "خطأ";
    KwNull "عدم" "عدم";
    KwAnd "و" "و";
    KwOr "او" "أو";
    KwNot "ليس" "ليس";
    KwIs "هو" "هو";
    KwClass "صنف" "صنف";
    KwInherits "يرث" "يرث";
    KwSuper "الاصل" "الأصل";
    KwTry "حاول" "حاول";
    KwCatch "التقط" "التقط";
    KwFinally "اخيرا" "أخيراً";
    KwRaise "ارفع" "ارفع";
    KwAs "باسم" "باسم";
    KwImport "استورد" "استورد";
    KwFrom "من" "من";
    KwNonlocal "خارجي" "خارجي";
    KwGlobal "عام" "عام";
    KwYield "انتج" "أنتج";
    KwAsync "غير_متزامن" "غير_متزامن";
    KwAwait "انتظر" "انتظر";
    KwWith "مع" "مع";
    KwMatch "طابق" "طابق";
    KwCase "حالة" "حالة";
    KwPass "تجاوز" "تجاوز";
    KwAssert "اكد" "أكد";
    KwDel "احذف" "احذف";
}

impl TokenKind {
    /// عامل يحتاج قيمة بعده، فنهاية السطر بعده لا تنهي الجملة.
    /// علامة «=» مستثناة عمداً: «متغير س =» بلا قيمة خطأ شائع نريد كشفه في سطره.
    pub fn continues_line(&self) -> bool {
        use TokenKind::*;
        matches!(
            self,
            Plus | Minus
                | Star
                | Slash
                | SlashSlash
                | Percent
                | Pipe
                | Amp
                | StarStar
                | EqEq
                | NotEq
                | Lt
                | Gt
                | LtEq
                | GtEq
                | KwAnd
                | KwOr
                | Coalesce
                | Pour
        )
    }

    pub fn is_comment(&self) -> bool {
        matches!(self, TokenKind::Comment | TokenKind::DocComment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalize_ident;

    #[test]
    fn table_is_stored_normalized() {
        assert_eq!(KEYWORDS.len(), 40);
        for (norm, text) in KEYWORDS {
            assert_eq!(&normalize_ident(text), norm, "{text}");
            let kind = keyword(norm).unwrap();
            assert_eq!(keyword_text(&kind), Some(*text));
        }
    }
}
