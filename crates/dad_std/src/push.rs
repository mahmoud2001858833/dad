use dad_macros::dad_module;

/// القنوات والمقابس كما يراها `std/http.dad`.
#[dad_module("_بث")]
mod module {
    use crate::background;
    use crate::live::{self, Hub, Message, Socket, Waiter, BINARY, TEXT};
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Gc, Handle, Value};
    use std::sync::Arc;

    const CLOSED: &str = "القناة مغلقة";

    /// قناة جديدة.
    #[dad_function("_قناة")]
    fn channel(_cx: &mut Cx) -> Eval<Value> {
        Ok(Handle::holding("قناة", Hub::default()))
    }

    /// طابور جديد لزائر، يأخذه «_رد_ببث».
    #[dad_function("_اشترك")]
    fn join(cx: &mut Cx, #[ar("القناة")] h: Gc<Handle>) -> Eval<Value> {
        let feed = cx.handle(h, CLOSED, |hub: &mut Hub| hub.join())?;
        Ok(Handle::holding("اشتراك", feed))
    }

    /// يرسل إلى كل من اشترك، ويرجع عددهم.
    #[dad_function("_انشر")]
    fn publish(
        cx: &mut Cx,
        #[ar("القناة")] h: Gc<Handle>,
        #[ar("الحدث")] name: String,
        #[ar("البيانات")] data: String,
    ) -> Eval<i64> {
        if name.contains(['\n', '\r']) {
            let m = "اسم الحدث في سطر واحد";
            return Err(cx.error(ErrorCode::BAD_ARGUMENT, m, "هنا").into());
        }
        let piece = live::event(&name, &data);
        cx.handle(h, CLOSED, |hub: &mut Hub| hub.send(piece) as i64)
    }

    /// كم زائراً مشترك الآن.
    #[dad_function("_كم_مشترك")]
    fn count(cx: &mut Cx, #[ar("القناة")] h: Gc<Handle>) -> Eval<i64> {
        cx.handle(h, CLOSED, |hub: &mut Hub| hub.count() as i64)
    }

    /// يصل ما أُرسل، ثم ينقطع كل من اشترك.
    #[dad_function("_أغلق_قناة")]
    fn end(cx: &mut Cx, #[ar("القناة")] h: Gc<Handle>) -> Eval<()> {
        cx.handle(h, CLOSED, |hub: &mut Hub| hub.end())
    }

    fn socket(cx: &Cx, h: Gc<Handle>) -> Eval<Arc<Socket>> {
        cx.handle(h, "المقبس مغلق", |s: &mut Arc<Socket>| s.clone())
    }

    /// (صح، الرسالة)، أو (صح، عدم) إن انتهى المقبس، أو (خطأ، عدم) إن لم يصل شيء بعد.
    #[dad_function("_خذ_رسالة")]
    fn take(cx: &mut Cx, #[ar("المقبس")] h: Gc<Handle>) -> Eval<Value> {
        let got = socket(cx, h)?.take();
        let ready = Value::Bool(got.is_some());
        let value = match got.flatten() {
            Some(Message::Text(s)) => Value::text(s),
            Some(Message::Bytes(b)) => Value::bytes(b),
            None => Value::Null,
        };
        Ok(Value::tuple(vec![ready, value]))
    }

    /// حدث يقع حين تصل رسالة أو ينتهي المقبس.
    #[dad_function("_ترقب_رسالة")]
    fn watch(cx: &mut Cx, #[ar("المقبس")] h: Gc<Handle>) -> Eval<i64> {
        let socket = socket(cx, h)?;
        let (id, tell, gone) = background::promise_until_cancelled();
        socket.watch(Waiter { tell, gone });
        Ok(id)
    }

    /// يضع نصاً أو بايتات في طابور الزائر. خطأ إن انتهى المقبس.
    #[dad_function("_ابعث")]
    fn send(
        cx: &mut Cx, #[ar("المقبس")] h: Gc<Handle>, #[ar("المحتوى")] v: Value
    ) -> Eval<bool> {
        let socket = socket(cx, h)?;
        Ok(match (&v.as_str(), &v) {
            (Some(s), _) => socket.send(TEXT, s.as_bytes()),
            (None, Value::Bytes(b)) => socket.send(BINARY, &b.get()),
            _ => return Err(cx.wrong(1, "نص أو بايتات")),
        })
    }

    /// هل يصل ما نرسله؟
    #[dad_function("_هل_مفتوح")]
    fn alive(cx: &mut Cx, #[ar("المقبس")] h: Gc<Handle>) -> Eval<bool> {
        Ok(!socket(cx, h)?.out.ended())
    }

    /// ما أُرسل قبله يصل.
    #[dad_function("_أغلق_مقبس")]
    fn close(
        cx: &mut Cx,
        #[ar("المقبس")] h: Gc<Handle>,
        #[ar("الرمز")] code: i64,
        #[ar("السبب")] why: String,
    ) -> Eval<()> {
        let fine = matches!(code, 1000 | 1001 | 1008 | 1011 | 3000..=4999) && why.len() <= 123;
        if !fine {
            let m = "الرمز ١٠٠٠، أو من ٣٠٠٠ إلى ٤٩٩٩، والسبب جملة قصيرة";
            return Err(cx.error(ErrorCode::BAD_ARGUMENT, m, "هنا").into());
        }
        socket(cx, h)?.close(code as u16, &why);
        Ok(())
    }
}

pub use module::MODULE;
