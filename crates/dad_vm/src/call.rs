//! الاستدعاء: القيم التي وضعها المستدعي على المكدس تصبح أول خانات الدالة، بلا نسخ.

use crate::Vm;
use dad_bytecode::{ArgKind, FuncKind, Op};
use dad_runtime::{
    is_foreign, Args, Body, Class, Code, Eval, Frame, FrameKind, Func, Function, Gc, NativeFn,
    Spans, Up, Upvalue, Value, Writer,
};
use dad_span::{Span, Symbol};
use std::cell::Cell;
use std::rc::Rc;

/// ما الذي نفعله بعد تعليمة الاستدعاء؟
pub enum Next {
    /// الناتج على المكدس، ونكمل.
    Same,
    /// أُضيف إطار جديد.
    Entered,
}

/// «بناء» نفسها قد تكون صنفاً، والناتج الكائن الأول دائماً.
fn constructing(kind: FrameKind, made: Value) -> FrameKind {
    match kind {
        FrameKind::Construct(first) => FrameKind::Construct(first),
        _ => FrameKind::Construct(made),
    }
}

impl Vm<'_> {
    pub fn pop(&mut self) -> Value {
        self.vm.stack.pop().unwrap_or(Value::Unset)
    }

    pub fn push(&mut self, v: Value) {
        self.vm.stack.push(v);
    }

    /// `at` مكان الدالة على المكدس، و`first` مكان أول قيمة. وما بينهما خانة للكائن في `CallMethod`.
    pub fn call(&mut self, code: &Code, site: usize, at: usize, first: usize) -> Eval<Next> {
        let site = &code.object.sites[site];
        // الدالة العادية أولاً، لأنها الأغلب.
        let mut func = self.take(at);
        let mut this = match first - at {
            1 => None,
            _ => Some(self.take(first - 1)).filter(|v| !matches!(v, Value::Unset)),
        };
        let mut kind = FrameKind::Call;
        loop {
            match func {
                Value::Function(f) => {
                    let base = match this {
                        Some(v) => {
                            self.vm.stack[first - 1] = v;
                            first - 1
                        }
                        None => first,
                    };
                    self.enter_function(
                        f,
                        base,
                        at,
                        kind,
                        site.span,
                        true,
                        |vm, f, base| {
                            // القيم لا تطابق المعاملات واحداً لواحد: نوزعها كما يوزعها المفسّر الشجري.
                            let mut values = vm.values_from(first);
                            let this = match base == first {
                                true => Value::Unset,
                                false => vm.take(base),
                            };
                            let a = Args {
                                span: site.span,
                                name: site.callee,
                                this,
                                positional: &values,
                                spans: Spans::Site(&site.args),
                                named: &[],
                            };
                            let bound = vm.fill(f, &a, base);
                            vm.recycle(&mut values);
                            bound
                        },
                        |i, _| {
                            let i = i.checked_sub(first - base);
                            let arg = i.and_then(|i| site.args.get(i));
                            arg.map_or(site.span, |a| a.span)
                        },
                    )?;
                    return Ok(Next::Entered);
                }
                Value::Native(f) => {
                    let mut values = self.values_from(first);
                    self.vm.stack.truncate(at);
                    let mut a = Args {
                        span: site.span,
                        name: site.callee,
                        this: Value::Unset,
                        positional: &values,
                        spans: Spans::Site(&site.args),
                        named: &[],
                    };
                    let result = self.native(f, this, &mut a);
                    self.recycle(&mut values);
                    let v = self.made(kind, result?);
                    self.push(v);
                    return Ok(Next::Same);
                }
                Value::Bound(b) => {
                    let b = b.get();
                    this = Some(b.this);
                    func = b.func;
                }
                Value::Class(c) => {
                    if let Some(make) = self.maker(c, site.callee)? {
                        this = None;
                        func = Value::Native(make);
                        continue;
                    }
                    let made = self.instance_of(&c);
                    match c.find(self.syms.init) {
                        Some(init) => {
                            func = init;
                            this = Some(made);
                            kind = constructing(kind, made);
                        }
                        None => {
                            let mut values = self.values_from(first);
                            let mut a = Args::inner(site.span, &values);
                            a.spans = Spans::Site(&site.args);
                            let checked = self.no_init(c, &a);
                            self.recycle(&mut values);
                            checked?;
                            self.vm.stack.truncate(at);
                            let v = self.made(kind, made);
                            self.push(v);
                            return Ok(Next::Same);
                        }
                    }
                }
                other if is_foreign(&other) => {
                    let mut values = self.values_from(first);
                    self.vm.stack.truncate(at);
                    let mut a = Args::inner(site.span, &values);
                    a.spans = Spans::Site(&site.args);
                    let result = self.call_with(&other, None, a);
                    self.recycle(&mut values);
                    self.push(result?);
                    return Ok(Next::Same);
                }
                other => match self.callable(&other) {
                    Some(f) => {
                        func = f;
                        this = Some(other);
                    }
                    None => return Err(self.not_callable(&other, site.callee)),
                },
            }
        }
    }

    /// ناتج «بناء» هو الكائن الجديد.
    pub fn made(&self, kind: FrameKind, result: Value) -> Value {
        match kind {
            FrameKind::Construct(v) => v,
            _ => result,
        }
    }

    fn native(
        &mut self,
        f: &'static NativeFn,
        this: Option<Value>,
        a: &mut Args<'_>,
    ) -> Eval<Value> {
        match this {
            Some(v) => a.this = v,
            None if f.method => a.shift(),
            None => {}
        }
        self.heap.direct();
        self.call_native(f, a)
    }

    /// استدعاء فيه قيم مسماة أو منشورة.
    pub fn call_kw(&mut self, code: &Code, site: usize, at: usize) -> Eval<Next> {
        let site = &code.object.sites[site];
        let func = self.take(at);
        let this = Some(self.take(at + 1)).filter(|v| !matches!(v, Value::Unset));
        let given: Vec<Value> = self.vm.stack.drain(at + 2..).collect();
        self.vm.stack.truncate(at);
        let (mut values, mut spans, mut named) = (vec![], vec![], vec![]);
        for (v, a) in given.into_iter().zip(&site.args) {
            match a.kind {
                ArgKind::Positional => {
                    values.push(v);
                    spans.push(a.span);
                }
                ArgKind::Named(name) => named.push((name, v, a.span)),
                // نُشرت من قبل بـ SpreadList وSpreadDict.
                ArgKind::Star => {
                    values.extend(self.collect(&v, a.span)?);
                    spans.resize(values.len(), a.span);
                }
                ArgKind::DoubleStar => self.spread_named(&v, a.span, &mut named)?,
            }
        }
        let a = Args {
            span: site.span,
            name: site.callee,
            this: Value::Unset,
            positional: &values,
            spans: Spans::Each(&spans),
            named: &named,
        };
        self.call_args(func, this, a, at)
    }

    /// مثل [`dad_runtime::Runtime::call_with`]، لكن دالة ضاد تأخذ إطاراً بدل حلقة تنفيذ جديدة.
    fn call_args(
        &mut self,
        mut func: Value,
        mut this: Option<Value>,
        mut a: Args<'_>,
        ret: usize,
    ) -> Eval<Next> {
        let mut kind = FrameKind::Call;
        loop {
            match func {
                Value::Function(f) => {
                    a.this = this.unwrap_or(Value::Unset);
                    self.begin(f, &a, ret, kind)?;
                    return Ok(Next::Entered);
                }
                Value::Native(f) => {
                    let result = self.native(f, this, &mut a)?;
                    let v = self.made(kind, result);
                    self.push(v);
                    return Ok(Next::Same);
                }
                Value::Bound(b) => {
                    let b = b.get();
                    this = Some(b.this);
                    func = b.func;
                }
                Value::Class(c) => {
                    if let Some(make) = self.maker(c, a.name)? {
                        this = None;
                        func = Value::Native(make);
                        continue;
                    }
                    let made = self.instance_of(&c);
                    match c.find(self.syms.init) {
                        Some(init) => {
                            func = init;
                            this = Some(made);
                            kind = constructing(kind, made);
                        }
                        None => {
                            self.no_init(c, &a)?;
                            let v = self.made(kind, made);
                            self.push(v);
                            return Ok(Next::Same);
                        }
                    }
                }
                other if is_foreign(&other) => {
                    let v = self.call_with(&other, None, a)?;
                    self.push(v);
                    return Ok(Next::Same);
                }
                other => match self.callable(&other) {
                    Some(f) => {
                        func = f;
                        this = Some(other);
                    }
                    None => return Err(self.not_callable(&other, a.name)),
                },
            }
        }
    }

    /// يضيف إطاراً لدالة قيمها في `a` لا على المكدس.
    pub fn begin(&mut self, f: Gc<Func>, a: &Args, ret: usize, kind: FrameKind) -> Eval<()> {
        let base = self.vm.stack.len();
        let ordered = a.named.is_empty();
        if ordered {
            if !matches!(a.this, Value::Unset) {
                self.push(a.this);
            }
            self.vm.stack.extend_from_slice(a.positional);
        }
        let slow = |vm: &mut Self, f: &Function, base: usize| vm.fill(f, a, base);
        let place = |i: usize, name| a.place(i, name);
        let entered = self.enter_function(f, base, ret, kind, a.span, ordered, slow, place);
        if entered.is_err() {
            self.vm.stack.truncate(base);
        }
        entered
    }

    /// `base` أول خانة، والقيم التي أُعطيت بعدها إلى نهاية المكدس. `slow` توزعها إن لم تكن
    /// في أماكنها، و`ordered` أنها كلها بلا أسماء، و`place` مكان ما أُعطي لمعامل.
    #[allow(clippy::too_many_arguments)]
    fn enter_function(
        &mut self,
        f: Gc<Func>,
        base: usize,
        ret: usize,
        kind: FrameKind,
        span: Span,
        ordered: bool,
        slow: impl FnOnce(&mut Self, &Function, usize) -> Eval<usize>,
        place: impl Fn(usize, Symbol) -> Span,
    ) -> Eval<()> {
        if self.attention() {
            self.step(span)?;
        }
        if self.calls >= self.max_calls || self.stack_low() {
            return Err(self.too_deep(span));
        }
        let function = f.get();
        let Body::Code(code, _) = &function.body else {
            return Ok(());
        };
        let code = code.clone();
        let given = self.vm.stack.len() - base;
        let mut ip = 0;
        if ordered && code.simple && code.required <= given && given <= code.most {
            self.vm.stack.resize(base + code.num_locals, Value::Unset);
        } else {
            ip = slow(self, &function, base)?;
        }
        if function.info.typed {
            self.check_given(&function, &self.vm.stack[base..], place)?;
        }
        self.calls += 1;
        self.vm.frames.push(Frame {
            module: function.module,
            code,
            func: Some(f),
            ip,
            base,
            ret,
            kind,
        });
        Ok(())
    }

    /// يوزع القيم على خانات تبدأ من `base`، ويرجع رقم أول تعليمة.
    fn fill(&mut self, f: &Function, a: &Args, base: usize) -> Eval<usize> {
        let Body::Code(code, _) = &f.body else {
            return Ok(0);
        };
        let values = self.bind(f, a)?;
        let stack = &mut self.vm.stack;
        stack.truncate(base);
        stack.extend(values);
        stack.resize(base + code.num_locals, Value::Unset);
        // «الأصل» تعمل على أول قيمة أُعطيت، لا على ما صار في أول معامل.
        match code.instrs.first() {
            Some(i) if i.op == Op::SaveThis => {
                stack[base + i.arg as usize] = a.first().copied().unwrap_or(Value::Unset);
                Ok(1)
            }
            _ => Ok(0),
        }
    }

    /// الكائن والصنف اللذان تعمل عليهما «الأصل» في الدالة الحالية.
    pub fn super_of(&self, this: Value) -> Option<(Value, Gc<Class>)> {
        let f = self.vm.frames.last()?.func?;
        let f = f.get();
        if f.info.kind == FuncKind::Static || matches!(this, Value::Unset) {
            return None;
        }
        Some((this, f.owner?))
    }

    /// من يُسند إلى حقل الآن؟
    pub fn writer(&self) -> Writer {
        let f = self.vm.frames.last().and_then(|f| f.func);
        f.map_or(Writer::default(), |f| Writer::of(&f.get()))
    }

    // ───── قوائم القيم ─────

    pub fn take(&mut self, at: usize) -> Value {
        std::mem::replace(&mut self.vm.stack[at], Value::Unset)
    }

    /// ينقل ما على المكدس من `first` إلى قائمة نعيد استعمالها.
    fn values_from(&mut self, first: usize) -> Vec<Value> {
        let m = &mut self.0.vm;
        let mut out = m.spare.pop().unwrap_or_default();
        out.extend(m.stack.drain(first..));
        out
    }

    fn recycle(&mut self, values: &mut Vec<Value>) {
        values.clear();
        self.vm.spare.push(std::mem::take(values));
    }

    // ───── المتغيرات الملتقطة ─────

    /// دالة جديدة تلتقط ما تحتاجه من الإطار الحالي.
    pub fn closure(&mut self, code: &Rc<Code>, owner: Option<Gc<Class>>) -> Function {
        let (base, module, outer) = match self.vm.frames.last() {
            Some(f) => (f.base, f.module, f.func),
            None => (0, dad_ast::ModuleId(0), None),
        };
        let mut all = Vec::with_capacity(code.upvalues.len());
        for u in &code.upvalues {
            let i = u.index as usize;
            let outer = outer.map(|f| f.object().get());
            all.push(match outer.as_ref().map(|f| &f.body) {
                _ if u.local => self.capture(base + i),
                Some(Body::Code(_, outer)) => outer[i],
                _ => Gc::new(Cell::new(Up::Closed(Value::Unset))),
            });
        }
        Function {
            name: code.name.clone(),
            info: code.info.clone(),
            module,
            owner,
            body: Body::Code(code.clone(), all),
        }
    }

    /// كل الدوال التي تلتقط المتغير نفسه تتشارك خانة واحدة.
    fn capture(&mut self, slot: usize) -> Gc<Upvalue> {
        let open = &mut self.vm.open;
        let i = open.partition_point(|(s, _)| *s < slot);
        if let Some((s, u)) = open.get(i) {
            if *s == slot {
                return *u;
            }
        }
        let made = Gc::new(Cell::new(Up::Open(slot)));
        open.insert(i, (slot, made));
        made
    }

    /// المتغيرات الملتقطة من `from` فما فوق تنفصل عن المكدس بقيمها الحالية.
    pub fn close(&mut self, from: usize) {
        let m = &mut self.0.vm;
        while let Some((slot, u)) = m.open.pop_if(|(slot, _)| *slot >= from) {
            let v = m.stack.get(slot).copied().unwrap_or(Value::Unset);
            u.set(Up::Closed(v));
        }
    }

    /// مكان تعليمة الاستدعاء التي توقف عندها الإطار الأعلى.
    pub fn current(&self) -> Option<Span> {
        let f = self.vm.frames.last()?;
        let place = f.code.places.get(f.ip.checked_sub(1)?)?;
        f.code.spans.get(*place as usize).copied()
    }
}
