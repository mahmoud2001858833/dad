//! الطرفية التفاعلية: يكتب المستخدم جملة فيرى نتيجتها، وتبقى متغيراته بين الجمل.

use crate::session::{watch_interrupt, Session};
use crate::Format;
use dad_ast::ModuleId;
use dad_diagnostics::Diagnostic;
use dad_interp::Stop;
use dad_lexer::{keyword_text, normalize_ident, strip_marks, tokenize, TokenKind, KEYWORDS};
use dad_span::{FileId, Interner};
use rustyline::completion::{Completer, Pair};
use rustyline::error::ReadlineError;
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::history::DefaultHistory;
use rustyline::{Config, Context, Editor, Helper, Hinter, Validator};
use std::borrow::Cow;
use std::cell::RefCell;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

const NAME: &str = "<الطرفية>";
const PROMPT: &str = ">>> ";
const MORE: &str = "... ";

const HELP: &str = "\
اكتب أي جملة من ضاد لتُنفَّذ فوراً. التعبير وحده تظهر قيمته: ٢ + ٣
الكتلة تنتظر «انتهى» قبل أن تُنفَّذ.

  مساعدة             هذه الصفحة
  مساعدة(اطبع)       شرح دالة أو صنف
  .تحميل ملف.dad     تنفيذ ملف هنا، وتبقى أسماؤه
  امسح               مسح الشاشة (المتغيرات تبقى)
  خروج               إنهاء الجلسة، ومثله Ctrl+D
  Ctrl+C             إلغاء ما تكتبه، أو إيقاف برنامج يعمل
  Tab                إكمال الاسم، والسهم الأعلى للجمل السابقة

لشرح خطأ، من خارج هذه الجلسة: dad explain ض٠٣٠١
";

struct Repl {
    session: Session,
    id: ModuleId,
}

/// ماذا بعد هذا المدخل؟
enum Next {
    Continue,
    /// المدخل ناقص، ننتظر سطراً آخر.
    More,
    Exit(ExitCode),
}

pub fn repl_command(format: Format) -> ExitCode {
    let mut session = Session::new(format, vec![]);
    let file = session.interp.sm.add(NAME, String::new());
    let id = session.load(file, None).id;
    session.interp.take_modules(&session.loader.modules);
    let repl = Repl { session, id };
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        interactive(repl)
    } else {
        piped(repl)
    }
}

/// إدخال من ملف أو أنبوب: بلا تحرير ولا ترحيب.
fn piped(mut repl: Repl) -> ExitCode {
    watch_interrupt();
    let mut entry = String::new();
    loop {
        let mut line = String::new();
        let ended = !matches!(io::stdin().read_line(&mut line), Ok(n) if n > 0);
        entry.push_str(&line);
        if entry.trim().is_empty() && !ended {
            continue;
        }
        match repl.entry(&entry, ended) {
            Next::More => {}
            Next::Exit(code) => return code,
            Next::Continue => entry.clear(),
        }
        if ended {
            return ExitCode::SUCCESS;
        }
    }
}

fn interactive(repl: Repl) -> ExitCode {
    println!(
        "ضاد {} ― اكتب «مساعدة» للمساعدة، و«خروج» للخروج",
        dad_span::to_eastern(&env!("CARGO_PKG_VERSION").replace('.', "٫"))
    );
    let repl = Rc::new(RefCell::new(repl));
    let config = Config::builder().auto_add_history(false).build();
    let Ok(mut editor) = Editor::<Tools, DefaultHistory>::with_config(config) else {
        eprintln!("تعذر تجهيز الطرفية للكتابة");
        return ExitCode::FAILURE;
    };
    // بعد تجهيز المحرر، لأنه يضع معالجه الخاص لـ Ctrl+C.
    watch_interrupt();
    let color = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    editor.set_helper(Some(Tools {
        repl: repl.clone(),
        color,
    }));
    let history = history_file();
    if let Some(h) = &history {
        let _ = editor.load_history(h);
    }
    let mut entry = String::new();
    let code = loop {
        let prompt = if entry.is_empty() { PROMPT } else { MORE };
        match editor.readline(prompt) {
            Ok(line) => {
                if line.trim().is_empty() && entry.is_empty() {
                    continue;
                }
                let _ = editor.add_history_entry(&line);
                if entry.is_empty() && command_name(&line) == "امسح" {
                    let _ = editor.clear_screen();
                    continue;
                }
                entry.push_str(&line);
                entry.push('\n');
            }
            Err(ReadlineError::Interrupted) => {
                if entry.is_empty() {
                    println!("للخروج اكتب: خروج");
                }
                entry.clear();
                continue;
            }
            Err(ReadlineError::Eof) => break ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("تعذرت القراءة من الطرفية: {e}");
                break ExitCode::FAILURE;
            }
        }
        match repl.borrow_mut().entry(&entry, false) {
            Next::More => {}
            Next::Exit(code) => break code,
            Next::Continue => entry.clear(),
        }
    };
    if let Some(h) = history {
        let folder = h.parent().map(std::fs::create_dir_all);
        if folder.is_some_and(|r| r.is_ok()) {
            let _ = editor.save_history(&h);
        }
    }
    code
}

/// مكان الجمل السابقة، في مجلد إعدادات المستخدم. DAD_HISTORY تغيّره.
fn history_file() -> Option<PathBuf> {
    let var = |n| {
        std::env::var_os(n)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(p) = var("DAD_HISTORY") {
        return Some(p);
    }
    let config = if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(config.join("dad").join("history.txt"))
}

fn command_name(entry: &str) -> String {
    normalize_ident(entry.trim())
}

impl Repl {
    /// ينفذ مدخلاً. `ended`: لا أسطر بعده، فالناقص خطأ.
    fn entry(&mut self, text: &str, ended: bool) -> Next {
        let command = command_name(text);
        // متغير عرّفه المستخدم بالاسم نفسه أولى من الأمر.
        let taken = |s: &Repl, n: &str| {
            let sym = s.session.interp.names.find(&normalize_ident(n));
            let m = &s.session.loader.modules[s.id.0 as usize];
            sym.is_some_and(|x| m.scope.names.contains_key(&x))
        };
        match command.as_str() {
            "" => return Next::Continue,
            "مساعدة" if !taken(self, "مساعدة") => {
                crate::print_out(HELP);
                return Next::Continue;
            }
            "خروج" if !taken(self, "خروج") => return Next::Exit(ExitCode::SUCCESS),
            "امسح" if !taken(self, "امسح") => return Next::Continue,
            _ => {}
        }
        if let Some(rest) = command.strip_prefix(".تحميل") {
            // المسار من النص الأصلي: التطبيع قد يغيّر اسم الملف.
            let raw = text.trim().split_once(char::is_whitespace);
            let path = raw.map_or("", |(_, p)| p).trim().trim_matches('"');
            if rest.trim().is_empty() || path.is_empty() {
                eprintln!("اكتب اسم الملف بعد الأمر: .تحميل برنامج.dad");
                return Next::Continue;
            }
            return match self.session.open_file(Path::new(path)) {
                Ok(file) => self.execute(file),
                Err(_) => Next::Continue,
            };
        }
        if !ended && self.incomplete(text) {
            return Next::More;
        }
        let file = self.session.interp.sm.add(NAME, text.to_owned());
        self.execute(file)
    }

    fn incomplete(&mut self, text: &str) -> bool {
        // أسماء مدخل ناقص لا نريدها في الجدول الحقيقي.
        let mut names = Interner::new();
        let (tokens, mut diags) = tokenize(text, FileId(0), &mut names);
        let (_, more) = dad_parser::parse(tokens.clone(), text, &mut names);
        diags.extend(more);
        dad_parser::is_incomplete(&tokens, &diags)
    }

    fn execute(&mut self, file: FileId) -> Next {
        let s = &mut self.session;
        let loaded = s.load_more(file, self.id);
        s.show(&loaded.diags);
        if loaded.diags.iter().any(Diagnostic::is_error) {
            return Next::Continue;
        }
        s.interp.take_modules(&s.loader.modules);
        match s.interp.run_entry(self.id) {
            Ok(()) => Next::Continue,
            Err(Stop::Interrupted) => {
                eprintln!("\nتوقف. المتغيرات باقية.");
                Next::Continue
            }
            Err(Stop::Exit(code)) => Next::Exit(ExitCode::from(code as u8)),
            Err(stop) => {
                let _ = s.stopped(Err(stop));
                let _ = io::stderr().flush();
                Next::Continue
            }
        }
    }
}

// ───── التلوين والإكمال ─────

#[derive(Helper, Hinter, Validator)]
struct Tools {
    repl: Rc<RefCell<Repl>>,
    color: bool,
}

impl Highlighter for Tools {
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> Cow<'l, str> {
        if !self.color {
            return Cow::Borrowed(line);
        }
        let mut names = Interner::new();
        let (tokens, _) = tokenize(line, FileId(0), &mut names);
        let mut out = String::with_capacity(line.len() * 2);
        let mut last = 0;
        for t in &tokens {
            let (from, to) = (t.span.start as usize, t.span.end as usize);
            let color = match &t.kind {
                k if k.is_comment() => "90",
                TokenKind::Int(_) | TokenKind::Float(_) => "36",
                TokenKind::StrStart | TokenKind::StrPart(_) | TokenKind::StrEnd => "32",
                k if keyword_text(k).is_some() => "35",
                _ => continue,
            };
            // رموز المحلل عند الخطأ قد تتداخل أو تكون فارغة.
            if from < last || from >= to {
                continue;
            }
            out.push_str(&line[last..from]);
            out.push_str(&format!("\x1b[{color}m{}\x1b[0m", &line[from..to]));
            last = to;
        }
        out.push_str(&line[last..]);
        Cow::Owned(out)
    }

    fn highlight_char(&self, _line: &str, _pos: usize, _kind: CmdKind) -> bool {
        self.color
    }
}

impl Completer for Tools {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _cx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let before = &line[..pos];
        let word = |s: &str| {
            s.char_indices()
                .rev()
                .take_while(|(_, c)| c.is_alphanumeric() || *c == '_' || is_mark(*c))
                .last()
                .map_or(s.len(), |(i, _)| i)
        };
        let start = word(before);
        let wanted = normalize_ident(&before[start..]);
        let repl = self.repl.borrow();
        // «أ.ب.جـ»: نمشي للخلف لنعرف الكائن الذي قبل النقطة.
        let mut path = vec![];
        let mut rest = &before[..start];
        while let Some(owner) = rest.strip_suffix('.') {
            // «"نص".»: دوال النصوص، أياً كان النص.
            if owner.ends_with(['"', '»']) {
                path.insert(0, "نص");
                break;
            }
            let from = word(owner);
            if from == owner.len() {
                return Ok((start, vec![]));
            }
            path.insert(0, &owner[from..]);
            rest = &owner[..from];
        }
        let all = if path.is_empty() {
            if wanted.is_empty() {
                return Ok((start, vec![]));
            }
            repl.names()
        } else {
            repl.session.interp.completions(repl.id, &path)
        };
        let mut found: Vec<String> = all
            .iter()
            .filter(|n| normalize_ident(n).starts_with(&wanted))
            .map(|n| strip_marks(n))
            .collect();
        found.sort();
        found.dedup();
        let pairs = found.into_iter().map(|n| Pair {
            display: n.clone(),
            replacement: n,
        });
        Ok((start, pairs.collect()))
    }
}

fn is_mark(c: char) -> bool {
    dad_lexer::strip_diacritics(c.encode_utf8(&mut [0; 4])).is_empty()
}

impl Repl {
    fn names(&self) -> Vec<String> {
        let interp = &self.session.interp;
        let mine = &self.session.loader.modules[self.id.0 as usize].scope.names;
        let mut all = interp.builtin_names();
        all.extend(mine.keys().map(|s| interp.names.shown(*s).to_owned()));
        all.extend(KEYWORDS.iter().map(|(_, k)| (*k).to_owned()));
        all
    }
}
