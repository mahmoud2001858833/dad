//! تجهيز كائن الشيفرة للتنفيذ: فك التعليمات مرة واحدة بدل فكها في كل دورة.

use dad_bytecode::{Action, CodeObject, Constant, Op};
use dad_runtime::{from_big, AttrCache, Code, Instr, Value};
use num_bigint::BigInt;
use std::cell::Cell;
use std::rc::Rc;

pub fn prepare(mut object: CodeObject) -> Rc<Code> {
    let all = object.instructions().unwrap_or_default();
    // عنوان بالبايت ← رقم التعليمة. نهاية الشيفرة رقمها عدد التعليمات.
    let number = |at: u32| all.partition_point(|i| i.at < at);
    let instrs = all.iter().map(|i| Instr {
        op: i.op,
        arg: i.target().map_or(i.arg, |t| number(t) as u32),
    });
    let mut instrs: Vec<Instr> = instrs.collect();
    fuse(&mut instrs);
    let mut caches = 0;
    let cached = instrs.iter().map(|i| {
        caches += u32::from(matches!(i.op, Op::GetAttr | Op::SetAttr | Op::GetMethod));
        caches
    });
    let cached = cached.collect();
    // التعليمة قد يسبقها Extended، وأماكنها مسجلة عند عنوان بدايتها.
    let places = all.iter().map(|i| object.lines.find(i.at)).collect();
    let mut exceptions = std::mem::take(&mut object.exceptions);
    for t in &mut exceptions {
        (t.start, t.end) = (number(t.start) as u32, number(t.end) as u32);
        if let Action::Catch(at) = &mut t.action {
            *at = number(*at) as u32;
        }
    }
    let body_start = number(object.body_start);
    object.exceptions = exceptions;
    let constants = object.constants.iter().map(|c| match c {
        Constant::Int(n) => Value::Int(*n),
        Constant::Float(v) => Value::Float(*v),
        Constant::Str(s) => Value::text(s.as_str()),
        Constant::Big(s) => from_big(s.parse::<BigInt>().unwrap_or_default()),
    });
    let constants = constants.collect();
    let functions = std::mem::take(&mut object.functions);
    let params = &object.info.params;
    let required = params.iter().rposition(|p| p.default.is_none());
    Rc::new(Code {
        name: object.name.as_str().into(),
        info: Rc::new(object.info.clone()),
        instrs,
        places,
        spans: std::mem::take(&mut object.lines.spans),
        constants,
        functions: functions.into_iter().map(prepare).collect(),
        upvalues: std::mem::take(&mut object.upvalues),
        num_locals: object.num_locals as usize,
        body_start,
        simple: object.simple(),
        required: required.map_or(0, |i| i + 1),
        most: params.len(),
        object,
        cached,
        caches: (0..=caches).map(|_| AttrCache::default()).collect(),
        seen: Cell::new(0),
    })
}

fn fuse(all: &mut [Instr]) {
    use Op::*;
    let math = |op: Op| matches!(op, Add | AddInPlace | Sub | Mul | FloorDiv | Mod | Div);
    let test = |op: Op| matches!(op, Lt | Gt | LtEq | GtEq | Eq | NotEq);
    // من الأول إلى الآخر: ما بعد التعليمة الحالية ما زال كما كتبه المترجم.
    for i in 0..all.len() {
        let op = |n: usize| all.get(i + n).map_or(Extended, |x| x.op);
        let fused = match (op(0), op(1), op(2)) {
            (LoadLocal, LoadLocal, x) if test(x) && op(3) == JumpIfFalse => TestLocal,
            (LoadLocal, LoadConst, x) if test(x) && op(3) == JumpIfFalse => TestConst,
            (LoadLocal, LoadLocal, x) if math(x) => MathLocal,
            (LoadLocal, LoadConst, x) if math(x) => MathConst,
            (LoadLocal, LoadLocal, GetIndex) => ItemLocal,
            (LoadLocal, LoadConst, GetIndex) => ItemConst,
            (LoadLocal, GetIndex, _) => TopItemLocal,
            (LoadLocal, GetAttr, _) => FieldLocal,
            (LoadLocal, x, _) if math(x) => TopMathLocal,
            (LoadConst, x, _) if math(x) => TopMathConst,
            _ => continue,
        };
        all[i].op = fused;
    }
}
