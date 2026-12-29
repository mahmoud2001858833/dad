//! حلقة التنفيذ. تعليمة واحدة في كل دورة.

use crate::call::Next;
use crate::Vm;
use dad_ast::{BinOp, CmpOp};
use dad_bytecode::arith::{floats, ints, Num};
use dad_bytecode::{Failure, Op};
use dad_runtime::{
    bind, generator::generator, matching, too_many, AttrCache, Body, Bounds, By, Code, Eval,
    FrameKind, Gc, Iter, IterObj, Key, Map, Raise, Shared, Up, Value, MAX_ITEMS,
};
use dad_span::{Span, Symbol};
use std::rc::Rc;

impl Vm<'_> {
    /// ينفذ حتى ينتهي الإطار الذي على القمة الآن. `called` مكان استدعائه.
    pub fn execute(&mut self, called: Span) -> Eval<Value> {
        loop {
            match self.steps() {
                Ok(v) => return Ok(v),
                Err(r) => self.unwind(r, called)?,
            }
        }
    }

    /// ينفذ إلى أن يرجع إطار البداية، أو يقع خطأ. عندها الإطار الأعلى فيه مكان الخطأ.
    #[allow(clippy::too_many_lines)]
    fn steps(&mut self) -> Eval<Value> {
        let mut ip;
        // كل دورة لإطار: نبدؤها عند دخول دالة أو الرجوع منها.
        let raised: Box<Raise> = 'run: loop {
            self.safepoint();
            let Some(frame) = self.vm.frames.last() else {
                return Ok(Value::Null);
            };
            // كل قيم البرنامج الآن على المكدس أو في الإطارات.
            // نسخ محلية من الإطار الأعلى، فالوصول إليه في كل تعليمة بطيء.
            let code: Rc<Code> = frame.code.clone();
            let instrs = code.instrs.as_slice();
            let (base, module) = (frame.base, frame.module.0 as usize);
            ip = frame.ip;
            macro_rules! ok {
                ($e:expr) => {
                    match $e {
                        Ok(v) => v,
                        Err(r) => break 'run r,
                    }
                };
            }
            macro_rules! at {
                ($i:expr) => {
                    code.spans[code.places[ip - 1] as usize + $i]
                };
            }
            macro_rules! binary {
                ($op:expr) => {{
                    let stack = &mut self.0.vm.stack;
                    if quick($op, stack) {
                        continue;
                    }
                    ok!(self.slow_binary($op, at!(0), at!(1)));
                }};
            }
            macro_rules! compare {
                ($op:expr, $quick:tt) => {{
                    let stack = &mut self.0.vm.stack;
                    if let [.., a @ Value::Int(_), Value::Int(y)] = stack.as_mut_slice() {
                        if let Value::Int(x) = *a {
                            *a = Value::Bool(x $quick *y);
                            stack.pop();
                            continue;
                        }
                    }
                    ok!(self.slow_compare($op, at!(0), at!(1)));
                }};
                ($op:expr) => {{
                    ok!(self.slow_compare($op, at!(0), at!(1)));
                }};
            }
            macro_rules! condition {
                () => {
                    match self.pop() {
                        Value::Bool(b) => b,
                        v => ok!(self.boolean(&v, at!(0))),
                    }
                };
            }
            // متغير محلي، أو خطأ إن لم تكن له قيمة بعد.
            macro_rules! load_local {
                ($arg:expr) => {
                    match self.vm.stack[base + $arg] {
                        Value::Unset => break 'run self.no_value(at!(0)),
                        v => self.push(v),
                    }
                };
            }
            // التعليمات المدموجة. `ip` عند التعليمة التي بعد أولها.
            macro_rules! second {
                (Local) => {
                    &self.0.vm.stack[base + instrs[ip].arg as usize]
                };
                (Const) => {
                    &code.constants[instrs[ip].arg as usize]
                };
            }
            macro_rules! test_with {
                ($arg:expr, $from:ident) => {{
                    let a = &self.0.vm.stack[base + $arg];
                    if let Some(yes) = test(instrs[ip + 1].op, a, second!($from)) {
                        ip = match yes {
                            true => ip + 3,
                            false => instrs[ip + 2].arg as usize,
                        };
                        continue;
                    }
                    load_local!($arg);
                }};
            }
            macro_rules! math_with {
                ($arg:expr, $from:ident) => {{
                    let a = &self.0.vm.stack[base + $arg];
                    if let Some(v) = math(instrs[ip + 1].op, a, second!($from)) {
                        self.push(v);
                        ip += 2;
                        continue;
                    }
                    load_local!($arg);
                }};
            }
            macro_rules! item_with {
                ($arg:expr, $from:ident) => {{
                    let a = &self.0.vm.stack[base + $arg];
                    if let Some(v) = item(a, second!($from)) {
                        self.push(v);
                        ip += 2;
                        continue;
                    }
                    load_local!($arg);
                }};
            }
            macro_rules! top_with {
                ($b:expr, $make:expr) => {{
                    let b = $b;
                    if let Some(top) = self.0.vm.stack.last_mut() {
                        if let Some(v) = $make(top, &b) {
                            *top = v;
                            ip += 1;
                            continue;
                        }
                    }
                }};
            }
            macro_rules! called {
                ($e:expr) => {{
                    if let Some(f) = self.vm.frames.last_mut() {
                        f.ip = ip;
                    }
                    if let Next::Entered = ok!($e) {
                        continue 'run;
                    }
                    self.safepoint();
                }};
            }

            loop {
                if cfg!(feature = "gc-stress") {
                    self.safepoint();
                }
                let i = instrs[ip];
                ip += 1;
                let arg = i.arg as usize;
                match i.op {
                    // ───── الثوابت والمتغيرات ─────
                    Op::LoadConst => self.push(code.constants[arg]),
                    Op::LoadNull => self.push(Value::Null),
                    Op::LoadTrue => self.push(Value::Bool(true)),
                    Op::LoadFalse => self.push(Value::Bool(false)),
                    Op::LoadUnset => self.push(Value::Unset),
                    Op::LoadLocal => load_local!(arg),
                    Op::LoadParam => {
                        let v = self.vm.stack[base + arg];
                        self.push(v);
                    }
                    Op::StoreLocal => {
                        let v = self.pop();
                        self.vm.stack[base + arg] = v;
                    }
                    Op::LoadUpvalue => match self.upvalue(arg) {
                        Value::Unset => break 'run self.no_value(at!(0)),
                        v => self.push(v),
                    },
                    Op::StoreUpvalue => {
                        let v = self.pop();
                        self.set_upvalue(arg, v);
                    }
                    Op::LoadGlobal => match self.modules[module].globals[arg] {
                        Value::Unset => break 'run self.no_value(at!(0)),
                        v => self.push(v),
                    },
                    Op::StoreGlobal => {
                        let v = self.pop();
                        self.modules[module].globals[arg] = v;
                    }
                    Op::LoadBuiltin => {
                        let v = self.builtins[arg];
                        self.push(v);
                    }
                    Op::LoadIsMain => {
                        let v = self.is_main(dad_ast::ModuleId(module as u32));
                        self.push(Value::Bool(v));
                    }
                    Op::CloseUpvalue => {
                        self.close(base + arg);
                        self.vm.stack[base + arg..base + code.num_locals].fill(Value::Unset);
                    }
                    Op::ClearLocals => {
                        self.vm.stack[base + arg..base + code.num_locals].fill(Value::Unset);
                    }

                    // ───── المكدس ─────
                    Op::Pop => {
                        self.vm.stack.pop();
                    }
                    Op::Dup => {
                        let v = self.peek(0);
                        self.push(v);
                    }
                    Op::DupTwo => {
                        let (a, b) = (self.peek(1), self.peek(0));
                        self.push(a);
                        self.push(b);
                    }
                    Op::Pick => {
                        let v = self.peek(arg);
                        self.push(v);
                    }
                    Op::Swap => {
                        let n = self.vm.stack.len();
                        self.vm.stack.swap(n - 1, n - 2);
                    }
                    Op::RotThree => {
                        let n = self.vm.stack.len();
                        self.vm.stack[n - 3..].rotate_right(1);
                    }

                    // ───── الحساب والمقارنة ─────
                    Op::Add => binary!(BinOp::Add),
                    Op::Sub => binary!(BinOp::Sub),
                    Op::Mul => binary!(BinOp::Mul),
                    Op::Div => binary!(BinOp::Div),
                    Op::FloorDiv => binary!(BinOp::FloorDiv),
                    Op::Mod => binary!(BinOp::Rem),
                    Op::Pow => binary!(BinOp::Pow),
                    Op::Union => binary!(BinOp::Union),
                    Op::Intersect => binary!(BinOp::Intersect),
                    Op::AddInPlace => {
                        if quick(BinOp::Add, &mut self.0.vm.stack) {
                            continue;
                        }
                        let (add, old) = (self.pop(), self.pop());
                        if ok!(self.extend_in_place(&old, &add, at!(0).to(at!(1)))) {
                            ip = arg;
                        } else {
                            let v = ok!(self.binary(BinOp::Add, &old, &add, at!(0), at!(1)));
                            self.push(v);
                        }
                    }
                    Op::Neg | Op::Pos => {
                        let v = self.pop();
                        let v = ok!(self.negate(&v, i.op == Op::Neg, at!(0), at!(1)));
                        self.push(v);
                    }
                    Op::Not => {
                        let v = condition!();
                        self.push(Value::Bool(!v));
                    }
                    Op::Eq => compare!(CmpOp::Eq, ==),
                    Op::NotEq => compare!(CmpOp::NotEq, !=),
                    Op::Lt => compare!(CmpOp::Lt, <),
                    Op::Gt => compare!(CmpOp::Gt, >),
                    Op::LtEq => compare!(CmpOp::LtEq, <=),
                    Op::GtEq => compare!(CmpOp::GtEq, >=),
                    Op::In => compare!(CmpOp::In),
                    Op::NotIn => compare!(CmpOp::NotIn),
                    Op::Is => compare!(CmpOp::Is),
                    Op::IsNot => compare!(CmpOp::IsNot),
                    Op::CheckBool => {
                        let v = condition!();
                        self.push(Value::Bool(v));
                    }

                    // ───── القفزات ─────
                    Op::Jump => ip = arg,
                    Op::JumpIfFalse => {
                        if !condition!() {
                            ip = arg;
                        }
                    }
                    Op::JumpIfTrue => {
                        if condition!() {
                            ip = arg;
                        }
                    }
                    Op::JumpIfFalseOrPop => {
                        if !condition!() {
                            self.push(Value::Bool(false));
                            ip = arg;
                        }
                    }
                    Op::JumpIfTrueOrPop => {
                        if condition!() {
                            self.push(Value::Bool(true));
                            ip = arg;
                        }
                    }
                    Op::JumpIfSet => {
                        if !matches!(self.pop(), Value::Unset) {
                            ip = arg;
                        }
                    }
                    Op::JumpIfNull => {
                        if matches!(self.vm.stack.last(), Some(Value::Null)) {
                            ip = arg;
                        }
                    }
                    Op::JumpIfValueOrPop => match self.vm.stack.last() {
                        Some(Value::Null) => {
                            self.pop();
                        }
                        _ => ip = arg,
                    },
                    Op::Loop => {
                        if self.attention() {
                            ok!(self.step(at!(0)));
                        }
                        self.safepoint();
                        ip = arg;
                    }

                    Op::Pause => ok!(self.paused(ip, at!(0))),

                    // ───── الدوال ─────
                    Op::Call => {
                        let count = code.object.sites[arg].args.len();
                        let at = self.vm.stack.len() - count - 1;
                        called!(self.call(&code, arg, at, at + 1));
                    }
                    Op::CallMethod => {
                        let count = code.object.sites[arg].args.len();
                        let at = self.vm.stack.len() - count - 2;
                        called!(self.call(&code, arg, at, at + 2));
                    }
                    Op::CallKw => {
                        let count = code.object.sites[arg].args.len();
                        let at = self.vm.stack.len() - count - 2;
                        called!(self.call_kw(&code, arg, at));
                    }
                    Op::SpreadList => {
                        let v = self.pop();
                        let all = ok!(self.collect(&v, at!(0)));
                        self.push(Value::list(all));
                    }
                    Op::SpreadDict => {
                        let v = self.pop();
                        // الفحص الآن، قبل حساب القيم التالية. والنسخة لا يغيّرها ما بعدها.
                        ok!(self.spread_named(&v, at!(0), &mut vec![]));
                        let copy = match v.base() {
                            Value::Dict(d) => Value::Dict(Shared::new(d.data.borrow().clone())),
                            _ => v,
                        };
                        self.push(copy);
                    }
                    Op::CheckReturn => {
                        let v = self.vm.stack[self.vm.stack.len() - 1];
                        let (name, info) = (&code.name, &code.info);
                        let module = dad_ast::ModuleId(module as u32);
                        ok!(self.check_result(name, info, module, &v, at!(0)));
                    }
                    Op::Return | Op::ReturnNull => {
                        let v = match i.op {
                            Op::Return => self.pop(),
                            _ => Value::Null,
                        };
                        debug_assert_eq!(
                            self.vm.stack.len(),
                            base + code.num_locals,
                            "بقيت قيم على المكدس بعد «{}»",
                            code.name
                        );
                        if self.attention() {
                            // الوقت الذي مضى للدالة المنتهية، لا للتي استدعتها.
                            self.leaving(last_place(&code, ip - 1));
                        }
                        if !self.vm.open.is_empty() {
                            self.close(base);
                        }
                        let Some(frame) = self.vm.frames.pop() else {
                            return Ok(v);
                        };
                        self.vm.stack.truncate(frame.ret);
                        self.calls -= usize::from(frame.func.is_some());
                        match frame.kind {
                            FrameKind::Entry => return Ok(v),
                            FrameKind::Generator(g, by) => {
                                self.ended(g);
                                if by == By::Engine {
                                    return Ok(v);
                                }
                                if by == By::Send {
                                    self.push(v);
                                }
                                if let Some(f) = self.vm.frames.last_mut() {
                                    f.ip = f.code.instrs[f.ip - 1].arg as usize;
                                }
                            }
                            kind => {
                                let v = self.made(kind, v);
                                self.push(v);
                            }
                        }
                        continue 'run;
                    }
                    Op::MakeClosure => {
                        let f = self.closure(&code.functions[arg], None);
                        self.push(Value::function(f));
                    }

                    // ───── المولدات والانتظار ─────
                    Op::MakeGenerator => {
                        let Some((kind, v)) = self.make_generator(ip) else {
                            return Ok(Value::Null);
                        };
                        if let FrameKind::Entry = kind {
                            return Ok(v);
                        }
                        let v = self.made(kind, v);
                        self.push(v);
                        continue 'run;
                    }
                    Op::MakeLazy => {
                        let v = self.make_lazy(&code.functions[arg]);
                        self.push(v.unwrap_or(Value::Null));
                    }
                    Op::CheckIter | Op::GetSource => {
                        let v = self.pop();
                        let v = ok!(self.source(&v, at!(0)));
                        self.push(v);
                    }
                    Op::Yield | Op::YieldFrom => {
                        let v = self.pop();
                        if self.suspend(ip) == By::Engine {
                            return Ok(v);
                        }
                        self.push(v);
                        continue 'run;
                    }
                    Op::GetAwait => {
                        let v = self.pop();
                        let v = ok!(self.awaitable(&v, at!(0)));
                        self.push(v);
                    }
                    Op::SendNext => {
                        let sent = self.pop();
                        let Value::Iter(source) = self.peek(0) else {
                            self.push(Value::Null);
                            ip = arg;
                            continue;
                        };
                        if let Some(g) = generator(&Value::Iter(source)) {
                            if let Some(f) = self.vm.frames.last_mut() {
                                f.ip = ip;
                            }
                            if ok!(self.restart(g, sent, By::Send, at!(0))) {
                                continue 'run;
                            }
                            self.push(Value::Null);
                            ip = arg;
                            continue;
                        }
                        if !matches!(sent, Value::Null) {
                            break 'run self.cannot_send(at!(0));
                        }
                        match ok!(self.advance_shared(source, at!(0))) {
                            Some(v) => self.push(v),
                            None => {
                                self.push(Value::Null);
                                ip = arg;
                            }
                        }
                    }
                    Op::GetAsyncIter => {
                        let v = self.pop();
                        let v = ok!(self.async_iter(&v, at!(0)));
                        self.push(v);
                    }
                    Op::AsyncNext => {
                        let v = self.peek(0);
                        let v = ok!(self.async_next(&v, at!(0)));
                        self.push(v);
                    }
                    Op::EndAsyncIter => {
                        if let Some(r) = self.vm.pending.pop() {
                            if !self.raise_is(&r, "توقف_التكرار") {
                                break 'run r;
                            }
                        }
                    }

                    // ───── المطابقة ─────
                    Op::MatchLen => {
                        let v = self.pop();
                        let yes = matching::has_len(&v, arg & 0xffff, arg >> 16 != 0);
                        self.push(Value::Bool(yes));
                    }
                    Op::MatchSplit => {
                        let v = self.pop();
                        let star = (arg >> 16).checked_sub(1);
                        let all = matching::split(&v, arg & 0xffff, star);
                        self.vm.stack.extend(all.into_iter().rev());
                    }
                    Op::MatchFail => {
                        let v = self.pop();
                        break 'run self.no_case(&v, at!(0));
                    }
                    Op::MatchDict => {
                        let v = self.pop();
                        self.push(Value::Bool(matches!(v.base(), Value::Dict(_))));
                    }
                    Op::MatchKey => {
                        let (key, v) = (self.pop(), self.pop());
                        let v = ok!(self.match_key(&v, &key, at!(1)));
                        self.push(v);
                    }
                    Op::MatchRest => {
                        let keys = self.pop_many(arg);
                        let v = self.pop();
                        let v = ok!(self.match_rest(&v, &keys, at!(0)));
                        self.push(v);
                    }
                    Op::MatchClass => {
                        let (class, v) = (self.pop(), self.pop());
                        let yes = ok!(self.match_class(&v, &class, at!(0)));
                        self.push(Value::Bool(yes));
                    }
                    Op::MatchAttr => {
                        let v = self.pop();
                        let v = ok!(self.match_attr(&v, code.object.names[arg], at!(0)));
                        self.push(v);
                    }
                    Op::MatchPosition => {
                        let (class, v) = (self.pop(), self.pop());
                        let v = ok!(self.match_position(&v, &class, arg, (at!(0), at!(1))));
                        self.push(v);
                    }

                    // ───── الكائنات ─────
                    Op::GetAttr => {
                        // حقل عادي في كائن: لا حاجة لنسخ الكائن.
                        if let Some(top @ Value::Instance(_)) = self.0.vm.stack.last_mut() {
                            let cache = &code.caches[code.cached[ip - 1] as usize];
                            if let Some(v) = field(top, code.object.names[arg], cache) {
                                *top = v;
                                continue;
                            }
                        }
                        let o = self.pop();
                        let v = ok!(self.get_attr(&o, (code.object.names[arg], at!(0)), at!(1)));
                        self.push(v);
                    }
                    Op::GetMethod => {
                        let o = self.pop();
                        let cache = &code.caches[code.cached[ip - 1] as usize];
                        if let Some(f) = method(&o, code.object.names[arg], cache) {
                            self.push(f);
                            self.push(o);
                            continue;
                        }
                        let found = ok!(self.method(&o, (code.object.names[arg], at!(0)), at!(1)));
                        self.push(found.0);
                        self.push(found.1.unwrap_or(Value::Unset));
                    }
                    Op::SetAttr => {
                        let (o, v) = (self.pop(), self.pop());
                        let cache = &code.caches[code.cached[ip - 1] as usize];
                        if set_field(&o, code.object.names[arg], v, cache) {
                            continue;
                        }
                        let name = code.object.names[arg];
                        ok!(self.may_set(&o, name, self.writer(), at!(0)));
                        ok!(self.set_attr(&o, name, v, at!(0)));
                    }
                    Op::DelAttr => {
                        let o = self.pop();
                        ok!(self.del_attr(&o, (code.object.names[arg], at!(0)), at!(1)));
                    }
                    Op::SaveThis => {
                        let v = self.vm.stack[base];
                        self.vm.stack[base + arg] = v;
                    }
                    Op::GetSuper | Op::GetSuperMethod => {
                        let this = self.pop();
                        let this = self.super_of(this);
                        let name = (code.object.names[arg], at!(0));
                        let found = ok!(self.super_attr(this, name, at!(1)));
                        if i.op == Op::GetSuper {
                            self.push(bind(found));
                        } else {
                            self.push(found.0);
                            self.push(found.1.unwrap_or(Value::Unset));
                        }
                    }
                    Op::GetIndex => {
                        let stack = &mut self.0.vm.stack;
                        if let [.., o, n] = stack.as_mut_slice() {
                            if let Some(v) = item(o, n) {
                                *o = v;
                                stack.pop();
                                continue;
                            }
                        }
                        let (index, o) = (self.pop(), self.pop());
                        let v = ok!(self.index(&o, &index, at!(0), at!(1)));
                        self.push(v);
                    }
                    Op::SetIndex => {
                        let stack = &mut self.0.vm.stack;
                        if let [.., v, Value::List(l), Value::Int(n)] = stack.as_slice() {
                            let (v, l, n) = (*v, *l, *n);
                            let mut items = l.data.borrow_mut();
                            let slot = usize::try_from(n).ok().and_then(|n| items.get_mut(n));
                            if let Some(slot) = slot {
                                *slot = v;
                                let len = stack.len();
                                stack.truncate(len - 3);
                                continue;
                            }
                        }
                        let (index, o, v) = (self.pop(), self.pop(), self.pop());
                        ok!(self.set_index(&o, index, v, at!(0), at!(1)));
                    }
                    Op::DelIndex => {
                        let (index, o) = (self.pop(), self.pop());
                        ok!(self.del_index(&o, &index, at!(0), at!(1)));
                    }
                    Op::CheckBound => {
                        let v = self.peek(0);
                        ok!(self.bound(&v, at!(0)));
                    }
                    Op::GetSlice => {
                        let b = ok!(self.pop_bounds(at!(1)));
                        let o = self.pop();
                        let v = ok!(self.slice(&o, b, at!(0)));
                        self.push(v);
                    }
                    Op::SetSlice => {
                        let b = ok!(self.pop_bounds(at!(1)));
                        let (o, v) = (self.pop(), self.pop());
                        ok!(self.set_slice(&o, b, Some(&v), at!(0)));
                    }
                    Op::DelSlice => {
                        let b = ok!(self.pop_bounds(at!(1)));
                        let o = self.pop();
                        ok!(self.set_slice(&o, b, None, at!(0)));
                    }
                    Op::BuildList => {
                        let items = self.pop_many(arg);
                        self.push(Value::list(items));
                    }
                    Op::BuildTuple => {
                        let items = self.pop_many(arg);
                        self.push(Value::tuple(items));
                    }
                    Op::BuildDict => self.push(Value::Dict(Shared::new(Map::default()))),
                    Op::DictKey => {
                        let v = self.peek(0);
                        let k = ok!(self.key(&v, at!(0)));
                        self.push(pack(&k));
                    }
                    Op::DictInsert => {
                        let (v, hash, value) = (self.pop(), self.pop(), self.pop());
                        if let Value::Dict(d) = self.peek(arg) {
                            let key = ok!(self.known_key(&d, unpack(value, &hash), at!(0)));
                            d.grow(|d| d.insert(key, v));
                        }
                    }
                    Op::ListAppend => {
                        let v = self.pop();
                        if let Value::List(l) = self.peek(arg) {
                            if l.data.borrow().len() >= MAX_ITEMS {
                                break 'run too_many(at!(0));
                            }
                            l.grow(|l| l.push(v));
                        }
                    }
                    Op::Show => {
                        if !matches!(self.vm.stack.last(), Some(Value::Str(_))) {
                            let v = self.pop();
                            let text = ok!(self.show(&v, at!(0)));
                            self.push(Value::text(text));
                        }
                    }
                    Op::BuildString => {
                        let first = self.vm.stack.len() - arg;
                        let mut text = String::new();
                        for s in self.vm.stack[first..].iter().filter_map(Value::as_str) {
                            text.push_str(&s);
                        }
                        self.vm.stack.truncate(first);
                        self.push(Value::text(text));
                    }
                    Op::Unpack => {
                        let v = self.pop();
                        let items = ok!(self.spread(&v, arg, at!(1), at!(0)));
                        self.vm.stack.extend(items.into_iter().rev());
                    }
                    Op::MakeClass => {
                        let c = &code.object.classes[arg];
                        let parent = c.has_parent.then(|| (self.pop(), at!(0)));
                        let made = ok!(self.new_class(c.name.clone(), parent, c.doc.clone()));
                        self.push(Value::Class(made));
                    }
                    Op::MakeMethod => {
                        if let Value::Class(c) = self.peek(0) {
                            let f = self.closure(&code.functions[arg], Some(c));
                            if let Some(name) = f.info.name {
                                c.put(name, Value::function(f));
                            }
                        }
                    }
                    Op::MakeOwned => {
                        if let Value::Class(c) = self.pop() {
                            let f = self.closure(&code.functions[arg], Some(c));
                            self.push(Value::function(f));
                        }
                    }
                    Op::SetClassAttr => {
                        let v = self.pop();
                        if let Value::Class(c) = self.peek(0) {
                            c.put(code.object.names[arg], v);
                        }
                    }

                    // ───── التكرار ─────
                    Op::GetIter => {
                        let v = self.pop();
                        let it = ok!(self.iterate(&v, at!(0), true));
                        self.push(match it {
                            Iter::Shared(it) => Value::Iter(it),
                            it => Value::Iter(IterObj::new(it)),
                        });
                    }
                    Op::ForIter => {
                        let Some(Value::Iter(it)) = self.vm.stack.last() else {
                            ip = arg;
                            continue;
                        };
                        let it = *it;
                        let mut made = None;
                        let quick = match &mut *it.iter.borrow_mut() {
                            Iter::Range(r, n) if *n < r.len() => {
                                *n += 1;
                                Some(Value::Int(r.nth(*n - 1)))
                            }
                            Iter::List(l, n, _) => {
                                *n += 1;
                                l.data.borrow().get(*n - 1).copied()
                            }
                            Iter::Generator(g) => {
                                made = Some(*g);
                                None
                            }
                            _ => None,
                        };
                        if let Some(v) = quick {
                            self.push(v);
                            continue;
                        }
                        if let Some(g) = made {
                            if let Some(f) = self.vm.frames.last_mut() {
                                f.ip = ip;
                            }
                            if ok!(self.restart(g, Value::Null, By::For, at!(0))) {
                                continue 'run;
                            }
                            ip = arg;
                            continue;
                        }
                        let next = self.advance_shared(it, at!(0));
                        match ok!(next) {
                            Some(v) => self.push(v),
                            None => ip = arg,
                        }
                    }
                    Op::EndIter => {
                        if let Value::Iter(it) = self.pop() {
                            it.iter.borrow_mut().release();
                        }
                    }

                    // ───── الاستثناءات ─────
                    Op::MakeError => {
                        let v = self.pop();
                        let made = ok!(self.as_error(v, at!(0)));
                        self.push(Value::Instance(made));
                    }
                    Op::MakeCause => {
                        let v = self.pop();
                        let made = ok!(self.as_cause(v, at!(0)));
                        self.push(made);
                    }
                    Op::Raise | Op::RaiseFrom => {
                        let cause = (i.op == Op::RaiseFrom).then(|| self.pop());
                        if let Value::Instance(made) = self.pop() {
                            break 'run self.raise(made, cause, at!(0));
                        }
                    }
                    Op::RaiseAgain => break 'run self.raise_again(at!(0)),
                    Op::Reraise => {
                        if let Some(r) = self.vm.pending.pop() {
                            break 'run r;
                        }
                    }
                    Op::MatchError => {
                        let wanted = self.pop();
                        let mut found = false;
                        if let Some(r) = self.vm.pending.last() {
                            let class = self.raised_class(r);
                            let first = code.places[ip - 1] as usize;
                            let parts = &code.spans[first + 1..=first + arg];
                            found = ok!(self.catches(&wanted, class, parts, at!(0)));
                        }
                        self.push(Value::Bool(found));
                    }
                    Op::EnterHandler => {
                        if let Some(r) = self.vm.pending.pop() {
                            let caught = self.to_instance(*r);
                            let outer = self.handling.replace(caught);
                            self.push(outer.map_or(Value::Null, Value::Instance));
                            self.push(Value::Instance(caught));
                        }
                    }
                    Op::ExitHandler => {
                        self.handling = match self.pop() {
                            Value::Instance(i) => Some(i),
                            _ => None,
                        };
                    }
                    Op::EndFinally | Op::EndFinallyOr => match self.vm.stack.last() {
                        Some(Value::Int(1)) => {
                            self.pop_many(2);
                            if let Some(r) = self.vm.pending.pop() {
                                break 'run r;
                            }
                        }
                        Some(Value::Int(2..)) if i.op == Op::EndFinallyOr => ip = arg,
                        _ => {
                            self.pop_many(2);
                        }
                    },
                    Op::AbandonFinally => {
                        if let Value::Int(1) = self.pop() {
                            self.vm.pending.pop();
                        }
                        self.pop();
                    }
                    Op::WithOpen | Op::WithOpenAsync => {
                        let v = self.pop();
                        let (enter, exit) = ok!(self.managed(&v, at!(0)));
                        self.push(exit);
                        self.push(enter);
                    }
                    Op::WithArgs => {
                        let mut values = [Value::Null; 3];
                        if let [.., Value::Int(1), _] = self.vm.stack[..] {
                            if let Some(r) = self.vm.pending.pop() {
                                let (r, all) = self.exit_values(*r);
                                self.vm.pending.push(r);
                                values = all;
                            }
                        }
                        self.vm.stack.extend(values);
                    }
                    Op::WithEnd => {
                        let swallow = matches!(self.pop(), Value::Bool(true));
                        if let (true, Some(why @ Value::Int(1))) =
                            (swallow, self.vm.stack.last_mut())
                        {
                            *why = Value::Int(0);
                            self.vm.pending.pop();
                        }
                    }
                    Op::AssertFail => break 'run self.assert_failed(None, at!(0)),
                    Op::AssertFailWith => {
                        let text = self.pop().as_str().map(|s| s.to_owned());
                        break 'run self.assert_failed(text, at!(0));
                    }
                    Op::Fail => {
                        break 'run match Failure::ALL.get(arg) {
                            Some(Failure::BareSuper) => self.bare_super(at!(0)),
                            Some(Failure::SuperArgs) => self.super_args(at!(0)),
                            Some(Failure::NoReturn) => self.no_return(&code.name, at!(0)),
                            _ => self.too_nested(at!(0)),
                        }
                    }

                    // ───── الوحدات والطرفية التفاعلية ─────
                    Op::Import => {
                        let site = &code.object.imports[arg];
                        ok!(self.import_path(site.targets.iter().copied(), at!(0)));
                        self.push(Value::Module(site.bind));
                    }
                    Op::ImportFrom => {
                        let n = &code.object.import_names[arg];
                        let v = ok!(self.imported(n.from, (n.name, at!(0)), n.module, at!(1)));
                        self.push(v);
                    }
                    Op::PrintResult => {
                        let v = self.pop();
                        ok!(self.print_result(&v, at!(0)));
                    }
                    Op::Extended => {}

                    // ───── المدموجة ─────
                    Op::TestLocal => test_with!(arg, Local),
                    Op::TestConst => test_with!(arg, Const),
                    Op::MathLocal => math_with!(arg, Local),
                    Op::MathConst => math_with!(arg, Const),
                    Op::ItemLocal => item_with!(arg, Local),
                    Op::ItemConst => item_with!(arg, Const),
                    Op::TopMathLocal => {
                        top_with!(self.vm.stack[base + arg], |a, b| math(instrs[ip].op, a, b));
                        load_local!(arg);
                    }
                    Op::TopMathConst => {
                        top_with!(code.constants[arg], |a, b| math(instrs[ip].op, a, b));
                        self.push(code.constants[arg]);
                    }
                    Op::TopItemLocal => {
                        top_with!(self.vm.stack[base + arg], item);
                        load_local!(arg);
                    }
                    Op::FieldLocal => {
                        let cache = &code.caches[code.cached[ip] as usize];
                        let name = code.object.names[instrs[ip].arg as usize];
                        if let Some(v) = field(&self.vm.stack[base + arg], name, cache) {
                            self.push(v);
                            ip += 1;
                            continue;
                        }
                        load_local!(arg);
                    }
                }
            }
        };
        if let Some(f) = self.vm.frames.last_mut() {
            f.ip = ip;
        }
        Err(raised)
    }

    /// القيمة التي تبعد `n` عن القمة.
    fn peek(&self, n: usize) -> Value {
        let s = &self.vm.stack;
        s[s.len() - 1 - n]
    }

    fn pop_many(&mut self, n: usize) -> Vec<Value> {
        let first = self.vm.stack.len() - n;
        self.vm.stack.split_off(first)
    }

    fn pop_bounds(&mut self, step: Span) -> Eval<Bounds> {
        let mut b: Bounds = [None; 3];
        for slot in b.iter_mut().rev() {
            // فحصتها CheckBound، فهي عدد أو عدم.
            if let Value::Int(n) = self.pop() {
                *slot = Some(n);
            }
        }
        self.check_step(&b, step)?;
        Ok(b)
    }

    fn upvalue(&self, i: usize) -> Value {
        let Some(u) = self.cell(i) else {
            return Value::Unset;
        };
        match u.get() {
            Up::Open(slot) => self.vm.stack[slot],
            Up::Closed(v) => v,
        }
    }

    fn set_upvalue(&mut self, i: usize, v: Value) {
        let Some(u) = self.cell(i) else {
            return;
        };
        match u.get() {
            Up::Open(slot) => self.vm.stack[slot] = v,
            Up::Closed(_) => u.set(Up::Closed(v)),
        }
    }

    fn cell(&self, i: usize) -> Option<Gc<dad_runtime::Upvalue>> {
        match &self.vm.frames.last()?.func?.get().body {
            Body::Code(_, all) => all.get(i).copied(),
            Body::Tree(..) => None,
        }
    }
}

/// ما لا تكفيه المسارات السريعة. خارج حلقة التنفيذ عمداً: كل ما يكبّرها يبطئ كل تعليمة فيها.
impl Vm<'_> {
    #[inline(never)]
    fn paused(&mut self, ip: usize, at: Span) -> Eval<()> {
        if let Some(f) = self.vm.frames.last_mut() {
            f.ip = ip;
        }
        self.statement(at)
    }

    #[inline(never)]
    fn slow_binary(&mut self, op: BinOp, lhs: Span, rhs: Span) -> Eval<()> {
        let (b, a) = (self.pop(), self.pop());
        let v = self.binary(op, &a, &b, lhs, rhs)?;
        self.push(v);
        Ok(())
    }

    #[inline(never)]
    fn slow_compare(&mut self, op: CmpOp, lhs: Span, rhs: Span) -> Eval<()> {
        let (b, a) = (self.pop(), self.pop());
        let v = self.compared(op, &a, &b, lhs, rhs)?;
        self.push(v);
        Ok(())
    }
}

/// مكان التعليمة، أو أقرب مكان قبلها: «أرجع» نفسها بلا مكان.
fn last_place(code: &Code, i: usize) -> Span {
    let has = |i: &usize| code.places.get(i + 1).is_none_or(|n| *n > code.places[*i]);
    let found = (0..=i).rev().find(has);
    let span = found.and_then(|i| code.spans.get(code.places[i] as usize));
    span.copied().unwrap_or(code.info.head)
}

/// ناتج الحساب إن كان الطرفان عددين صغيرين.
#[inline(always)]
fn math(op: Op, a: &Value, b: &Value) -> Option<Value> {
    let op = match op {
        Op::Add | Op::AddInPlace => BinOp::Add,
        Op::Sub => BinOp::Sub,
        Op::Mul => BinOp::Mul,
        Op::Div => BinOp::Div,
        Op::FloorDiv => BinOp::FloorDiv,
        Op::Mod => BinOp::Rem,
        _ => return None,
    };
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => ints(op, *x, *y).map(|n| match n {
            Num::Int(n) => Value::Int(n),
            Num::Float(v) => Value::Float(v),
        }),
        (Value::Float(x), Value::Float(y)) => floats(op, *x, *y).map(Value::Float),
        _ => None,
    }
}

#[inline(always)]
fn test(op: Op, a: &Value, b: &Value) -> Option<bool> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => ordered(op, x, y),
        (Value::Float(x), Value::Float(y)) => test_floats(op, *x, *y),
        _ => None,
    }
}

#[inline(never)]
fn test_floats(op: Op, x: f64, y: f64) -> Option<bool> {
    // «ليس عدداً» لا ترتيب له، فيذهب إلى المسار العام.
    if x.is_nan() || y.is_nan() {
        return None;
    }
    ordered(op, &x, &y)
}

#[inline(always)]
fn ordered<T: PartialOrd>(op: Op, x: &T, y: &T) -> Option<bool> {
    Some(match op {
        Op::Lt => x < y,
        Op::Gt => x > y,
        Op::LtEq => x <= y,
        Op::GtEq => x >= y,
        Op::Eq => x == y,
        Op::NotEq => x != y,
        _ => return None,
    })
}

/// حساب عددين صغيرين في مكانهما على المكدس. خطأ إن كان غير ذلك، والمكدس كما هو.
#[inline(always)]
fn quick(op: BinOp, stack: &mut Vec<Value>) -> bool {
    match stack.as_mut_slice() {
        [.., a @ Value::Int(_), Value::Int(y)] => {
            let Value::Int(x) = a else { return false };
            match ints(op, *x, *y) {
                Some(Num::Int(n)) => *x = n,
                Some(Num::Float(v)) => *a = Value::Float(v),
                None => return false,
            }
        }
        [.., Value::Float(x), Value::Float(y)] => match floats(op, *x, *y) {
            Some(v) => *x = v,
            None => return false,
        },
        _ => return false,
    }
    stack.pop();
    true
}

/// عنصر قائمة برقم غير سالب ضمن طولها.
#[inline(always)]
fn item(list: &Value, n: &Value) -> Option<Value> {
    let (Value::List(l), Value::Int(n)) = (list, n) else {
        return None;
    };
    l.data.borrow().get(usize::try_from(*n).ok()?).copied()
}

/// حقل في كائن لا يحسب صنفه خصائص.
#[inline(never)]
fn field(o: &Value, name: Symbol, cache: &AttrCache) -> Option<Value> {
    let Value::Instance(i) = o else { return None };
    if !cache.plain(i.class()) {
        return None;
    }
    i.fields.borrow().get_near(name, &cache.place).copied()
}

/// دالة من صنف الكائن. خارج حلقة التنفيذ عمداً: كبر الحلقة يبطئ كل تعليمة فيها.
#[inline(never)]
fn method(o: &Value, name: Symbol, cache: &AttrCache) -> Option<Value> {
    let Value::Instance(i) = o else { return None };
    let class = i.class();
    // الحقل يسبق الدالة التي في الصنف.
    if !cache.plain(class) || i.fields.borrow().get(name).is_some() {
        return None;
    }
    cache.method(class, name)
}

/// قيمة جديدة لحقل موجود.
#[inline(never)]
fn set_field(o: &Value, name: Symbol, v: Value, cache: &AttrCache) -> bool {
    let Value::Instance(i) = o else { return false };
    cache.plain(i.class()) && i.fields.borrow_mut().set_near(name, v, &cache.place)
}

/// تجزئة المفتاح على المكدس. المفتاح الذي تحتاج مساواته شيفرة المستخدم نضعها له في صف.
fn pack(k: &Key) -> Value {
    let hash = Value::Int(k.hash as i64);
    match k.custom {
        true => Value::tuple(vec![hash]),
        false => hash,
    }
}

fn unpack(value: Value, hash: &Value) -> Key {
    let (n, custom) = match hash {
        Value::Tuple(t) => (t.get().first().copied(), true),
        v => (Some(*v), false),
    };
    Key {
        hash: match n {
            Some(Value::Int(n)) => n as u64,
            _ => 0,
        },
        value,
        custom,
    }
}
