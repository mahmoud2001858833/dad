//! `dad dis`: التعليمات مع المصدر بجانبها.

use crate::{Action, CodeObject, Constant, Failure, Instruction, Operand};
use dad_span::{to_eastern, Interner, SourceMap, Symbol};
use std::fmt::Write;

/// يعرض الكائن وكل الدوال التي بداخله.
pub fn disassemble(
    code: &CodeObject,
    sm: &SourceMap,
    names: &Interner,
    builtins: &[String],
) -> String {
    let mut out = String::new();
    let cx = Cx {
        sm,
        names,
        builtins,
    };
    code.each(&mut |c| {
        if !out.is_empty() {
            out.push('\n');
        }
        cx.object(c, &mut out);
    });
    out
}

struct Cx<'a> {
    sm: &'a SourceMap,
    names: &'a Interner,
    builtins: &'a [String],
}

impl Cx<'_> {
    fn name(&self, s: Symbol) -> &str {
        self.names.shown(s)
    }

    fn object(&self, c: &CodeObject, out: &mut String) {
        let _ = writeln!(
            out,
            "== {} ==  معاملات {}، خانات {}، مكدس {}",
            c.name,
            c.info.params.len(),
            c.num_locals,
            c.max_stack
        );
        for (i, u) in c.upvalues.iter().enumerate() {
            let from = if u.local { "خانة" } else { "ملتقط" };
            let _ = writeln!(
                out,
                "   ملتقط {i}: {} من {from} {}",
                self.name(u.name),
                u.index
            );
        }
        let Ok(all) = c.instructions() else {
            out.push_str("   (شيفرة تالفة)\n");
            return;
        };
        let mut line = 0;
        for i in &all {
            let span = c.lines.spans.get(c.lines.find(i.at) as usize);
            if let Some(span) = span {
                let file = self.sm.file(span.file);
                let n = file.line_col(span.start as usize).line;
                if n != line {
                    line = n;
                    let text = file.line_text(n).trim();
                    let _ = writeln!(out, "{n:>4} | {text}");
                }
            }
            let text = format!("{:>8}  {:<20}", i.at, i.op.text());
            let _ = write!(out, "{}", text);
            if i.op.operand() != Operand::None {
                let _ = write!(out, " {}", i.arg);
            }
            if let Some(note) = self.note(c, i) {
                let _ = write!(out, " ({note})");
            }
            let trimmed = out.trim_end().len();
            out.truncate(trimmed);
            out.push('\n');
        }
        for t in &c.exceptions {
            let action = match t.action {
                Action::Catch(target) => format!("إلى {target}"),
                Action::Matching => "مطابقة التقط".into(),
                Action::Handling => "جسم التقط".into(),
                Action::Finally => "جسم أخيراً".into(),
            };
            let _ = writeln!(
                out,
                "   محمي {} .. {}: {action}، العمق {}",
                t.start, t.end, t.depth
            );
        }
    }

    fn note(&self, c: &CodeObject, i: &Instruction) -> Option<String> {
        let n = i.arg as usize;
        Some(match i.op.operand() {
            Operand::Const => match c.constants.get(n)? {
                Constant::Int(v) => to_eastern(&v.to_string()),
                Constant::Big(v) => to_eastern(v),
                Constant::Float(v) => to_eastern(&format!("{v:?}").replace('.', "٫")),
                Constant::Str(s) => format!("{s:?}"),
            },
            Operand::Local => self.name((*c.local_names.get(n)?)?).to_owned(),
            Operand::Upvalue => self.name(c.upvalues.get(n)?.name).to_owned(),
            Operand::Builtin => self.builtins.get(n)?.clone(),
            Operand::Global => {
                let span = c.lines.spans.get(c.lines.find(i.at) as usize)?;
                self.sm.text(*span).lines().next()?.to_owned()
            }
            Operand::Name => self.name(*c.names.get(n)?).to_owned(),
            Operand::Forward | Operand::Back => format!("إلى {}", i.target()?),
            Operand::Function => c.functions.get(n)?.name.clone(),
            Operand::Class => c.classes.get(n)?.name.clone(),
            Operand::Site => format!("قيم {}", c.sites.get(n)?.args.len()),
            Operand::ImportName => self.name(c.import_names.get(n)?.name).to_owned(),
            Operand::Failure => match Failure::ALL.get(n)? {
                Failure::BareSuper => "الأصل وحدها",
                Failure::SuperArgs => "الأصل بقيمة",
                Failure::TooDeep => "تداخل عميق",
                Failure::NoReturn => "انتهت بلا أرجع",
            }
            .to_owned(),
            _ => return None,
        })
    }
}
