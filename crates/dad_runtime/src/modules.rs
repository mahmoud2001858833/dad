//! الوحدات أثناء التشغيل: الاستيراد، وقيم الأسماء المستوردة.

use crate::ops::error;
use crate::value::Value;
use crate::{Eval, Runtime};
use dad_ast::ModuleId;
use dad_diagnostics::ErrorCode;
use dad_lexer::normalize_ident;
use dad_span::{Span, Symbol};

impl Runtime {
    /// ينفذ وحدة مستوردة، ويضيف سطر الاستيراد إلى سلسلة الخطأ إن وقع فيها.
    fn import_module(&mut self, id: ModuleId, span: Span) -> Eval<()> {
        self.run_module(id).map_err(|mut r| {
            let name = &self.modules[id.0 as usize].name;
            r.leave(format!("الوحدة «{name}»"), span);
            r
        })
    }

    /// `استورد أ.ب`: تعمل أ ثم ب، وتصبح ب خاصية في أ.
    pub fn import_path(
        &mut self,
        path: impl IntoIterator<Item = (ModuleId, Symbol)>,
        span: Span,
    ) -> Eval<()> {
        let mut parent: Option<ModuleId> = None;
        for (id, name) in path {
            self.import_module(id, span)?;
            if let Some(p) = parent.replace(id) {
                self.modules[p.0 as usize].children.insert(name, id);
            }
        }
        Ok(())
    }

    /// قيمة اسم مستورد. `module` إن كان الاسم وحدة فرعية.
    pub fn imported(
        &mut self,
        from: Option<ModuleId>,
        name: (Symbol, Span),
        module: Option<ModuleId>,
        span: Span,
    ) -> Eval<Value> {
        let value = match (module, from) {
            (Some(id), _) => {
                self.import_module(id, span)?;
                Value::Module(id)
            }
            (None, Some(id)) => self.exported(id, name.0),
            (None, None) => Value::Unset,
        };
        if !matches!(value, Value::Unset) {
            return Ok(value);
        }
        let shown = self.sm.text(name.1);
        Err(error(
            ErrorCode::UNDEFINED,
            format!("«{shown}» ليست له قيمة بعد في الوحدة التي نستورد منها"),
        )
        .label(name.1, "لم تكتمل الوحدة بعد")
        .help("انقل سطر الاستيراد إلى داخل الدالة التي تحتاجه")
        .into())
    }

    pub fn exported(&self, id: ModuleId, name: Symbol) -> Value {
        let m = &self.modules[id.0 as usize];
        if !m.exports.contains(&name) {
            return Value::Unset;
        }
        m.slots
            .get(&name)
            .and_then(|s| m.globals.get(*s as usize).cloned())
            .unwrap_or(Value::Unset)
    }

    /// اسم خانته فارغة.
    pub fn no_value(&self, at: Span) -> Box<crate::raise::Raise> {
        let shown = self.sm.text(at);
        error(ErrorCode::UNDEFINED, format!("«{shown}» ليست له قيمة بعد"))
            .label(at, "السطر الذي يعرّفه لم يُنفَّذ، أو حُذف الاسم")
            .help("انقل التعريف إلى ما قبل هذا الاستعمال")
            .into()
    }

    /// يملأ وحدة مدمجة بقيمها. كل اسم خانته ترتيبه في القائمة.
    pub(crate) fn fill_native(&mut self, i: usize, name: &str) {
        let Some(m) = self.natives.iter().find(|m| m.name == name).copied() else {
            return;
        };
        for (slot, n) in m.names.iter().enumerate() {
            let function = m.functions.iter().find(|f| f.name == *n);
            let value = m.values.iter().find(|(name, _, _)| name == n);
            let value = match (function, value) {
                (Some(f), _) => Value::Native(f),
                (None, Some((_, _, make))) => make(self),
                (None, None) => continue,
            };
            let sym = self.names.intern_as(&normalize_ident(n), n);
            self.modules[i].slots.insert(sym, slot as u32);
            self.modules[i].globals.push(value);
        }
        self.modules[i].state = crate::State::Done;
    }
}
