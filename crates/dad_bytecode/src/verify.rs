//! المدقق: يتأكد أن الشيفرة لا تطلب من الآلة شيئاً مستحيلاً.
//!
//! يمشي على كل مسار ممكن مرة واحدة، ويتحقق أن عمق المكدس عند كل تعليمة واحد مهما كان الطريق
//! إليها، وأنه لا يتجاوز `max_stack`، وأن كل قفزة تصل إلى أول تعليمة، وكل رقم موجود في جدوله.

use crate::{Action, ArgKind, CodeObject, Failure, Instruction, Op, Operand};
use dad_ast::ParamKind;

/// أثر التعليمة على عمق المكدس.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    /// أقل عدد قيم يجب أن يكون على المكدس.
    pub needs: u32,
    /// التغير إن أكملنا إلى التعليمة التالية.
    pub next: i32,
    /// التغير إن قفزنا.
    pub jump: i32,
}

/// أثر كل تعليمة. القيم على يسار السهم في تعليقات [`Op`] هي `needs`.
pub fn stack_effect(code: &CodeObject, op: Op, arg: u32) -> Effect {
    use Op::*;
    let n = arg as i32;
    let same = |needs: u32, next: i32| Effect {
        needs,
        next,
        jump: next,
    };
    let args = || code.sites.get(arg as usize).map_or(0, |s| s.args.len()) as u32;
    match op {
        LoadConst | LoadNull | LoadTrue | LoadFalse | LoadUnset | LoadLocal | LoadParam
        | LoadUpvalue | LoadGlobal | LoadBuiltin | LoadIsMain | MakeClosure | BuildDict
        | Import | ImportFrom => same(0, 1),
        MakeGenerator | EndAsyncIter => same(0, 0),
        Pick => same(arg.saturating_add(1), 1),
        CloseUpvalue | ClearLocals | Jump | Loop | ReturnNull | SaveThis | RaiseAgain | Reraise
        | AssertFail | Fail | Pause | Extended => same(0, 0),
        // داخلية: لا تُقرأ من بايت، فلا تصل إلى هنا.
        TestLocal | TestConst | MathLocal | MathConst | TopMathLocal | TopMathConst | ItemLocal
        | ItemConst | TopItemLocal | FieldLocal => same(0, 0),
        StoreLocal | StoreUpvalue | StoreGlobal | Pop | JumpIfFalse | JumpIfTrue | JumpIfSet
        | Return | DelAttr | EndIter | Raise | ExitHandler | AssertFailWith | PrintResult => {
            same(1, -1)
        }
        JumpIfFalseOrPop | JumpIfTrueOrPop => Effect {
            needs: 1,
            next: -1,
            jump: 0,
        },
        Dup => same(1, 1),
        DupTwo => same(2, 2),
        Swap => same(2, 0),
        RotThree => same(3, 0),
        Add | Sub | Mul | Div | FloorDiv | Mod | Pow | Union | Intersect | Eq | NotEq | Lt | Gt
        | LtEq | GtEq | In | NotIn | Is | IsNot | GetIndex => same(2, -1),
        AddInPlace => Effect {
            needs: 2,
            next: -1,
            jump: -2,
        },
        Neg | Pos | Not | CheckBool | CheckBound | SpreadList | SpreadDict | GetAttr | GetSuper
        | Show | GetIter | MakeError | MakeCause | MatchError | MakeMethod | MakeOwned
        | CheckIter | Yield | GetSource | GetAwait | GetAsyncIter | MatchLen | MatchDict
        | CheckReturn | JumpIfNull | MatchAttr => same(1, 0),
        MatchFail => same(1, -1),
        JumpIfValueOrPop => Effect {
            needs: 1,
            next: -1,
            jump: 0,
        },
        SendNext | YieldFrom => same(2, 0),
        MatchKey | MatchClass | MatchPosition => same(2, -1),
        MatchRest => same(arg.saturating_add(1), -n),
        MatchSplit => same(1, (n & 0xffff) - 1),
        MakeLazy => {
            let taken = code.functions.get(arg as usize);
            let taken = taken.map_or(0, |f| f.info.params.len() as u32);
            same(taken, 1 - taken as i32)
        }
        GetMethod | GetSuperMethod | DictKey | WithOpen | WithOpenAsync | AsyncNext => same(1, 1),
        WithArgs => same(3, 3),
        WithEnd => same(3, -1),
        Call => same(args() + 1, -(args() as i32)),
        CallMethod | CallKw => same(args() + 2, -(args() as i32) - 1),
        SetAttr | DelIndex | RaiseFrom | EndFinally | AbandonFinally => same(2, -2),
        EndFinallyOr => Effect {
            needs: 2,
            next: -2,
            jump: 0,
        },
        SetIndex => same(3, -3),
        GetSlice => same(4, -3),
        SetSlice => same(5, -5),
        DelSlice => same(4, -4),
        BuildList | BuildTuple | BuildString => same(arg, 1 - n),
        DictInsert => same(arg.saturating_add(4), -3),
        ListAppend => same(arg.saturating_add(2), -1),
        Unpack => same(1, n - 1),
        MakeClass => match code.classes.get(arg as usize) {
            Some(c) if c.has_parent => same(1, 0),
            _ => same(0, 1),
        },
        SetClassAttr => same(2, -1),
        ForIter => Effect {
            needs: 1,
            next: 1,
            jump: 0,
        },
        EnterHandler => same(0, 2),
    }
}

/// يفحص الكائن وكل ما بداخله. عند النجاح يرجع أقصى عمق وصل إليه المكدس في الكائن نفسه.
pub fn verify(code: &CodeObject) -> Result<u32, String> {
    let max = max_depth(code)?;
    for f in &code.functions {
        verify(f)?;
    }
    Ok(max)
}

/// مثل [`verify`]، للكائن وحده دون الدوال التي بداخله.
pub fn max_depth(code: &CodeObject) -> Result<u32, String> {
    one(code).map_err(|(at, why)| format!("{} عند {at}: {why}", code.name))
}

fn one(code: &CodeObject) -> Result<u32, (u32, String)> {
    let all = code
        .instructions()
        .map_err(|at| (at, "بايتات لا تمثل تعليمة".to_owned()))?;
    let end = code.code.len() as u32;
    if all.is_empty() {
        return Err((0, "لا توجد تعليمات".into()));
    }
    let find = |at: u32| all.binary_search_by_key(&at, |i| i.at).ok();
    let index = |at: u32, from: u32| {
        find(at).ok_or_else(|| (from, format!("العنوان {at} ليس بداية تعليمة")))
    };
    if (code.info.params.len() as u32) > code.num_locals {
        return Err((0, "المعاملات أكثر من الخانات".into()));
    }
    if code.body_start != 0 {
        index(code.body_start, 0)?;
    }
    for i in &all {
        operand(code, i).map_err(|why| (i.at, why))?;
    }
    for t in &code.exceptions {
        index(t.start, t.start)?;
        if t.end != end {
            index(t.end, t.start)?;
        }
        if t.start >= t.end {
            return Err((t.start, "نطاق محمي فارغ".into()));
        }
    }

    let mut depths: Vec<Option<u32>> = vec![None; all.len()];
    let mut work = vec![(0usize, 0u32)];
    let mut max = 0;
    while let Some((i, depth)) = work.pop() {
        let ins = &all[i];
        match depths[i] {
            Some(d) if d == depth => continue,
            Some(d) => {
                return Err((ins.at, format!("عمق المكدس {depth} من طريق و{d} من آخر")));
            }
            None => depths[i] = Some(depth),
        }
        max = max.max(depth);
        let effect = stack_effect(code, ins.op, ins.arg);
        if depth < effect.needs {
            return Err((
                ins.at,
                format!(
                    "{} تحتاج {} قيم والموجود {depth}",
                    ins.op.text(),
                    effect.needs
                ),
            ));
        }
        let after = |change: i32| depth.checked_add_signed(change).unwrap_or(0);
        if let Some(target) = ins.target() {
            work.push((index(target, ins.at)?, after(effect.jump)));
        }
        if !ins.op.ends() {
            if i + 1 == all.len() {
                return Err((ins.at, "ينتهي الكود بلا رجوع".into()));
            }
            work.push((i + 1, after(effect.next)));
        }
        max = max.max(after(effect.next.max(effect.jump)));
        // أي تعليمة داخل نطاق محمي قد تنتقل إلى معالجه.
        for t in &code.exceptions {
            if !(t.start..t.end).contains(&ins.at) {
                continue;
            }
            if depth < t.depth {
                return Err((ins.at, "المكدس أقصر من عمق النطاق المحمي".into()));
            }
            if let Action::Catch(target) = t.action {
                work.push((index(target, ins.at)?, t.depth));
                break; // ما بعده أوسع منه، ولا يصل إليه الخطأ من هنا
            }
        }
    }
    if max > code.max_stack {
        return Err((
            0,
            format!("وصل المكدس إلى {max}، والمعلن {}", code.max_stack),
        ));
    }
    Ok(max)
}

/// المعامل ضمن حدود جدوله.
fn operand(code: &CodeObject, i: &Instruction) -> Result<(), String> {
    let limit = match i.op.operand() {
        Operand::Const => code.constants.len(),
        Operand::Local => code.num_locals as usize,
        Operand::Upvalue => code.upvalues.len(),
        Operand::Name => code.names.len(),
        Operand::Function => code.functions.len(),
        Operand::Class => code.classes.len(),
        Operand::Site => code.sites.len(),
        Operand::Import => code.imports.len(),
        Operand::ImportName => code.import_names.len(),
        Operand::Failure => Failure::ALL.len(),
        Operand::Pause => code.pauses.len(),
        _ => usize::MAX,
    };
    // تفريغ الخانات من بعد آخرها لا يفعل شيئاً، وهو مقبول.
    let clear = matches!(i.op, Op::ClearLocals | Op::CloseUpvalue);
    if i.arg as usize >= limit && !(clear && i.arg as usize == limit) {
        return Err(format!("{} {} خارج الجدول ({limit})", i.op.text(), i.arg));
    }
    let site = code.sites.get(i.arg as usize);
    let plain = |s: &crate::CallSite| s.args.iter().all(|a| a.kind == ArgKind::Positional);
    if matches!(i.op, Op::Call | Op::CallMethod) && !site.is_some_and(plain) {
        return Err("استدعاء بسيط فيه قيم مسماة".into());
    }
    if let Op::MakeClosure | Op::MakeMethod | Op::MakeOwned | Op::MakeLazy = i.op {
        let f = &code.functions[i.arg as usize];
        for u in &f.upvalues {
            let limit = match u.local {
                true => code.num_locals as usize,
                false => code.upvalues.len(),
            };
            if u.index as usize >= limit {
                return Err(format!("متغير ملتقط خارج الجدول في {}", f.name));
            }
        }
    }
    Ok(())
}

impl CodeObject {
    /// كل المعاملات عادية، فتصبح القيم على المكدس خاناتها مباشرة.
    pub fn simple(&self) -> bool {
        self.info.params.iter().all(|p| p.kind == ParamKind::Normal)
    }
}
