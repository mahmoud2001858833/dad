use dad_macros::dad_module;

/// رأس الدالة كما كُتب: أسماء معاملاتها وأنواعها. تبني منه «ذكي» و«موترات» ما يلزمهما.
#[dad_module("_توقيع")]
mod module {
    use dad_ast::{Basic, ModuleId, ParamKind};
    use dad_bytecode::{Flow, FuncInfo, Plain, TypeKind, TypeSpec};
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Args, Eval, Fixed, Function, Gc, Map, Named, Shared, Value};

    fn kind(t: &TypeSpec) -> &'static str {
        match t.kind {
            TypeKind::Open => "أي",
            TypeKind::Null => "عدم",
            TypeKind::Union => "اتحاد",
            TypeKind::Global(_) | TypeKind::Builtin(_) => "صنف",
            TypeKind::Basic(b) => match b {
                Basic::Any => "أي",
                Basic::Int => "صحيح",
                Basic::Float => "عشري",
                Basic::Number => "عدد",
                Basic::Str => "نص",
                Basic::Bytes => "بايتات",
                Basic::Bool => "منطقي",
                Basic::Range => "مدى",
                Basic::List => "قائمة",
                Basic::Set => "مجموعة",
                Basic::Dict => "قاموس",
                Basic::Tuple => "صف",
                Basic::Iter => "مكرر",
                Basic::Optional => "اختياري",
            },
        }
    }

    fn type_dict(cx: &mut Cx, t: Option<&TypeSpec>, module: ModuleId) -> Eval<Value> {
        let Some(t) = t else { return Ok(Value::Null) };
        let mut args = vec![];
        for a in &t.args {
            args.push(type_dict(cx, Some(a), module)?);
        }
        let class = match cx.rt.written_class(t, module) {
            Some(Value::Unset) | None => Value::Null,
            Some(c) => c,
        };
        let shown = cx.rt.shown_type(t);
        cx.dict(vec![
            ("الجنس", Value::text(kind(t))),
            ("المكتوب", Value::text(shown)),
            ("الوسائط", Value::list(args)),
            ("الصنف", class),
        ])
    }

    fn plain(p: &Plain) -> Value {
        match p {
            Plain::Null => Value::Null,
            Plain::Bool(b) => Value::Bool(*b),
            Plain::Int(n) => Value::Int(*n),
            Plain::Float(n) => Value::Float(*n),
            Plain::Str(s) => Value::text(s.as_str()),
            Plain::EmptyList => Value::list(vec![]),
            Plain::EmptyDict => Value::Dict(Shared::new(Map::default())),
        }
    }

    /// الدالة التي يصفها `v`: هي نفسها، أو «بناء» الصنف.
    fn function(cx: &mut Cx, v: &Value) -> Eval<Option<Gc<Fixed<Function>>>> {
        match v {
            Value::Function(f) => Ok(Some(*f)),
            Value::Class(c) => Ok(match c.find(cx.rt.syms.init) {
                Some(Value::Function(f)) => Some(f),
                _ => None,
            }),
            _ => Err(cx.wrong(0, "دالة أو صنفاً")),
        }
    }

    fn param_dict(cx: &mut Cx, info: &FuncInfo, i: usize, module: ModuleId) -> Eval<Value> {
        let p = &info.params[i];
        let ty = type_dict(cx, p.ty.as_ref(), module)?;
        let name = cx.rt.names.shown(p.name).to_owned();
        cx.dict(vec![
            ("الاسم", Value::text(name)),
            ("النوع", ty),
            ("له_معتاد", Value::Bool(p.default.is_some())),
            ("معتاده_ثابت", Value::Bool(p.plain.is_some())),
            ("يجمع", Value::Bool(p.kind != ParamKind::Normal)),
        ])
    }

    /// اسم الدالة وشرحها ومعاملاتها ونوع ناتجها. والصنف يوصف بمعاملات «بناء».
    #[dad_function("_وصف")]
    fn describe(cx: &mut Cx, #[ar("الدالة")] of: Value) -> Eval<Value> {
        let f = function(cx, &of)?;
        let (name, doc) = match &of {
            Value::Class(c) => (c.info().name.clone(), c.info().doc.clone()),
            _ => match f {
                Some(f) => (f.get().name.to_string(), f.get().info.doc.clone()),
                None => (String::new(), None),
            },
        };
        let is_class = matches!(of, Value::Class(_));
        let (mut params, mut ret, mut flow, mut inside) =
            (vec![], Value::Null, Flow::Normal, false);
        if let Some(f) = f {
            let (info, module) = (f.get().info.clone(), f.get().module);
            for i in usize::from(is_class)..info.params.len() {
                params.push(param_dict(cx, &info, i, module)?);
            }
            ret = type_dict(cx, info.ret.as_ref(), module)?;
            flow = info.flow;
            inside = info.in_class;
        }
        let built = Value::Bool(f.is_some());
        cx.dict(vec![
            ("الاسم", Value::text(name)),
            ("الشرح", Value::text(doc.unwrap_or_default())),
            ("المعاملات", Value::list(params)),
            ("الناتج", ret),
            ("عادية", Value::Bool(flow == Flow::Normal)),
            ("في_صنف", Value::Bool(inside)),
            ("لها_بناء", built),
        ])
    }

    /// القيم كما توزَّع على معاملات الدالة، دون تشغيلها. ترفع ما يرفعه استدعاؤها: قيمة ناقصة أو
    /// زائدة، أو من نوع غير المكتوب.
    #[dad_function("_وزع")]
    fn spread(
        cx: &mut Cx,
        #[ar("الدالة")] of: Value,
        #[ar("القيم")] values: Value,
        #[ar("المسماة")] named: Value,
    ) -> Eval<Value> {
        let Some(f) = function(cx, &of)? else {
            return Err(cx.wrong(0, "دالة"));
        };
        let f = f.get();
        let values = cx.collect(&values)?;
        let at = cx.span();
        let mut given: Vec<Named> = vec![];
        cx.rt.spread_named(&named, at, &mut given)?;
        let mut a = Args::inner(at, &values);
        a.named = &given;
        let bound = cx.rt.bind(&f, &a)?;
        cx.rt.check_types(&f, &bound, &a)?;
        let mut all = Map::default();
        for (p, mut v) in f.info.params.iter().zip(bound) {
            if matches!(v, Value::Unset) {
                v = match &p.plain {
                    Some(p) => plain(p),
                    None => {
                        let name = cx.rt.names.shown(p.name);
                        let m = format!("أعط قيمة «{name}»، فقيمتها المعتادة تُحسب داخل الدالة");
                        return Err(cx.error(ErrorCode::BAD_ARGUMENT, m, "قيمة ناقصة").into());
                    }
                };
            }
            let key = Value::text(cx.rt.names.shown(p.name));
            let key = cx.rt.key(&key, at)?;
            all.insert(key, v);
        }
        Ok(Value::Dict(Shared::new(all)))
    }
}

pub use module::MODULE;
