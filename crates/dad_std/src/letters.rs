use dad_macros::dad_module;

#[dad_module("_يونيكود")]
mod module {
    use dad_runtime::bridge::Cx;
    use dad_runtime::Eval;

    /// رقم الحرف في يونيكود.
    #[dad_function("_رقم")]
    fn number(cx: &mut Cx, #[ar("الحرف")] letter: String) -> Eval<i64> {
        let mut all = letter.chars();
        match (all.next(), all.next()) {
            (Some(c), None) => Ok(i64::from(u32::from(c))),
            _ => Err(cx.invalid(0, "المطلوب حرف واحد", "ليس حرفاً واحداً").into()),
        }
    }

    /// الحرف الذي رقمه هذا في يونيكود.
    #[dad_function("_حرف")]
    fn letter(cx: &mut Cx, #[ar("الرقم")] number: i64) -> Eval<String> {
        match u32::try_from(number).ok().and_then(char::from_u32) {
            Some(c) => Ok(c.to_string()),
            None => Err(cx
                .invalid(0, "لا حرف بهذا الرقم في يونيكود", "رقم بلا حرف")
                .into()),
        }
    }
}

pub use module::MODULE;
