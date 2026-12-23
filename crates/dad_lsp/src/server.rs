//! حلقة البروتوكول: تقرأ رسائل المحرر، وتسأل قاعدة التحليل، وترد.
//!
//! الخادم خيط واحد. الأخطاء تُحسب حين تفرغ قائمة الرسائل، فالكتابة السريعة لا تُراكم عملاً قديماً.
//! كل معالج محاط بـ catch_unwind: عطل في التحليل يعيد بناء القاعدة ولا يوقف الخادم.

use crate::complete::{self, Shape};
use crate::db::Db;
use crate::index::{Occ, To, What};
use crate::pos::{to_path, to_uri, Encoding, Lines};
use crate::{hover, rename, view};
use dad_ast::ModuleId;
use dad_lexer::DigitSystem;
use dad_span::Span;
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types as lsp;
use serde_json::{from_value, json, to_value, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// أكثر ما نمر عليه بحثاً عن ملفات المشروع، حتى لا نقرأ القرص كله إن فُتح المجلد الرئيسي.
const MAX_ENTRIES: usize = 50_000;

type Fail = Box<dyn std::error::Error + Send + Sync>;
type Answer = Result<Value, (ErrorCode, String)>;

/// يعمل عبر stdin وstdout حتى يطلب المحرر الخروج.
pub fn stdio() -> Result<(), Fail> {
    let (connection, threads) = Connection::stdio();
    let done = serve(&connection);
    drop(connection);
    threads.join()?;
    done
}

pub fn serve(c: &Connection) -> Result<(), Fail> {
    let (id, params) = c.initialize_start()?;
    let to = c.sender.clone();
    // فشل الإرسال يعني أن المحرر أُغلق، وتنتهي الحلقة عند القراءة التالية.
    let mut s = Server::new(Box::new(move |m| drop(to.send(m))), &params);
    c.initialize_finish(id, s.abilities())?;
    s.watch_files(&params);
    s.run(c)
}

/// الخادم نفسه بلا حلقة ولا خيوط: رسالة تدخل، ورسائل تخرج. لنسخة المتصفح.
#[derive(Default)]
pub struct Talk {
    server: Option<Server>,
    out: Rc<RefCell<Vec<Message>>>,
}

impl Talk {
    /// رسالة JSON-RPC من المحرر، والردود عليها بالترتيب. ما لا يُفهم يُترك.
    pub fn message(&mut self, text: &str) -> Vec<String> {
        if let Ok(m) = serde_json::from_str::<Message>(text) {
            self.handle(m);
        }
        let all = std::mem::take(&mut *self.out.borrow_mut());
        all.iter()
            .filter_map(|m| {
                let mut v = to_value(m).ok()?;
                v.as_object_mut()?.insert("jsonrpc".into(), "2.0".into());
                Some(v.to_string())
            })
            .collect()
    }

    /// يرسل الأخطاء التي تغيرت. نناديها حين لا تنتظر رسالة أخرى، فلا تتراكم مع الكتابة السريعة.
    pub fn settle(&mut self) -> Vec<String> {
        if let Some(s) = &mut self.server {
            s.settle();
        }
        self.message("")
    }

    fn handle(&mut self, m: Message) {
        match (&mut self.server, m) {
            (Some(s), m) => s.receive(m),
            (None, Message::Request(r)) if r.method == "initialize" => {
                let out = self.out.clone();
                let send = Box::new(move |m| out.borrow_mut().push(m));
                let mut s = Server::new(send, &r.params);
                s.send(Response::new_ok(r.id, s.abilities()));
                s.watch_files(&r.params);
                self.server = Some(s);
            }
            _ => {}
        }
    }
}

struct Doc {
    uri: lsp::Uri,
    path: Option<PathBuf>,
    version: i32,
    /// نسخة مستقلة عن قاعدة التحليل، لنعيد بناءها إن تعطلت.
    text: String,
    id: Option<ModuleId>,
}

struct Server {
    out: Box<dyn Fn(Message)>,
    db: Db,
    enc: Encoding,
    digits: DigitSystem,
    snippets: bool,
    related: bool,
    roots: Vec<PathBuf>,
    docs: BTreeMap<String, Doc>,
    /// آخر ما أرسلناه عن كل ملف.
    sent: HashMap<String, Vec<lsp::Diagnostic>>,
    /// تغير شيء منذ آخر إرسال للأخطاء.
    stale: bool,
    asked: i32,
}

fn invalid(e: impl std::fmt::Display) -> (ErrorCode, String) {
    (ErrorCode::InvalidParams, e.to_string())
}

fn refuse(message: String) -> (ErrorCode, String) {
    (ErrorCode::RequestFailed, message)
}

fn send(v: impl serde::Serialize) -> Answer {
    to_value(v).map_err(|e| (ErrorCode::InternalError, e.to_string()))
}

impl Server {
    fn new(out: Box<dyn Fn(Message)>, params: &Value) -> Self {
        let has = |path: &str| params.pointer(path).and_then(Value::as_bool) == Some(true);
        let encodings = params.pointer("/capabilities/general/positionEncodings");
        let utf8 = encodings
            .and_then(Value::as_array)
            .is_some_and(|all| all.iter().any(|e| e == "utf-8"));
        let folders = params.get("workspaceFolders").and_then(Value::as_array);
        let folders = folders.into_iter().flatten().filter_map(|f| f.get("uri"));
        let mut uris: Vec<&Value> = folders.collect();
        if uris.is_empty() {
            uris.extend(params.get("rootUri"));
        }
        let roots = uris
            .into_iter()
            .filter_map(|u| to_path(&from_value(u.clone()).ok()?))
            .collect();
        let digits = params.pointer("/initializationOptions/digits");
        Server {
            out,
            db: Db::new(),
            enc: if utf8 {
                Encoding::Utf8
            } else {
                Encoding::Utf16
            },
            digits: match digits.and_then(Value::as_str) {
                Some("western") => DigitSystem::Western,
                _ => DigitSystem::Eastern,
            },
            snippets: has("/capabilities/textDocument/completion/completionItem/snippetSupport"),
            related: has("/capabilities/textDocument/publishDiagnostics/relatedInformation"),
            roots,
            docs: BTreeMap::new(),
            sent: HashMap::new(),
            stale: false,
            asked: 0,
        }
    }

    fn abilities(&self) -> Value {
        json!({
            "serverInfo": { "name": "dad", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": {
                "positionEncoding": match self.enc {
                    Encoding::Utf8 => "utf-8",
                    Encoding::Utf16 => "utf-16",
                },
                "textDocumentSync": { "openClose": true, "change": 2, "save": true },
                "completionProvider": { "triggerCharacters": [".", "@"] },
                "hoverProvider": true,
                "signatureHelpProvider": { "triggerCharacters": ["(", "،", ","] },
                "definitionProvider": true,
                "referencesProvider": true,
                "renameProvider": { "prepareProvider": true },
                "documentSymbolProvider": true,
                "codeActionProvider": { "codeActionKinds": ["quickfix"] },
                "documentFormattingProvider": true,
                "inlayHintProvider": true,
                "semanticTokensProvider": {
                    "legend": {
                        "tokenTypes": view::TOKEN_TYPES,
                        "tokenModifiers": view::TOKEN_MODIFIERS,
                    },
                    "full": true,
                },
            },
        })
    }

    /// نطلب من المحرر أن يخبرنا حين يتغير ملف خارجه، إن كان يستطيع.
    fn watch_files(&mut self, params: &Value) {
        let can = "/capabilities/workspace/didChangeWatchedFiles/dynamicRegistration";
        if params.pointer(can).and_then(Value::as_bool) == Some(true) {
            self.ask(
                "client/registerCapability",
                json!({ "registrations": [{
                    "id": "dad-files",
                    "method": "workspace/didChangeWatchedFiles",
                    "registerOptions": { "watchers": [{ "globPattern": "**/*.dad" }] },
                }] }),
            );
        }
    }

    // ───── الإرسال ─────

    fn send(&self, m: impl Into<Message>) {
        (self.out)(m.into());
    }

    fn ask(&mut self, method: &str, params: Value) {
        self.asked += 1;
        let id = format!("dad-{}", self.asked).into();
        self.send(Request::new(id, method.to_owned(), params));
    }

    fn tell(&self, method: &str, params: impl serde::Serialize) {
        self.send(Notification::new(method.to_owned(), params));
    }

    // ───── الحلقة ─────

    fn run(&mut self, c: &Connection) -> Result<(), Fail> {
        // بعد `shutdown` ننتظر `exit`. قد تسبقها رسائل أرسلها المحرر قبل أن يصله ردنا، كإلغاء طلب.
        let mut ending = false;
        loop {
            let waiting = c.receiver.try_recv().ok();
            let next = match waiting {
                Some(m) => m,
                None => {
                    self.settle();
                    match c.receiver.recv() {
                        Ok(m) => m,
                        Err(_) => return Ok(()),
                    }
                }
            };
            match next {
                Message::Notification(n) if n.method == "exit" => return Ok(()),
                Message::Request(r) if r.method == "shutdown" => {
                    ending = true;
                    self.send(Response::new_ok(r.id, Value::Null));
                }
                Message::Request(r) if ending => {
                    let code = ErrorCode::InvalidRequest as i32;
                    self.send(Response::new_err(r.id, code, "الخادم يُغلق".into()));
                }
                _ if ending => {}
                m => self.receive(m),
            }
        }
    }

    fn settle(&mut self) {
        if std::mem::take(&mut self.stale) {
            self.guard(Self::publish);
        }
    }

    fn receive(&mut self, m: Message) {
        match m {
            Message::Request(r) => {
                let id = r.id.clone();
                let answer = self.guard(|s| s.request(&r.method, r.params));
                let answer = answer.unwrap_or_else(|| {
                    Err((ErrorCode::InternalError, "عطل داخلي في خادم ضاد".into()))
                });
                self.send(match answer {
                    Ok(v) => Response::new_ok(id, v),
                    Err((code, message)) => Response::new_err(id, code as i32, message),
                });
            }
            Message::Notification(n) => {
                self.guard(|s| s.notice(&n.method, n.params));
            }
            Message::Response(_) => {}
        }
    }

    /// يشغّل العمل. إن انهار أعاد بناء القاعدة من نصوص المحرر، ورجع None.
    fn guard<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if let Ok(out) = catch_unwind(AssertUnwindSafe(|| work(self))) {
            return Some(out);
        }
        self.db = Db::new();
        self.docs.values_mut().for_each(|d| d.id = None);
        let keys: Vec<String> = self.docs.keys().cloned().collect();
        for k in keys {
            // ملف يعطل التحليل نفسه يبقى بلا ميزات حتى يتغير نصه.
            if catch_unwind(AssertUnwindSafe(|| self.load(&k))).is_err() {
                self.db = Db::new();
            }
        }
        None
    }

    fn load(&mut self, key: &str) {
        let Some(d) = self.docs.get_mut(key) else {
            return;
        };
        if let Some(p) = &d.path {
            let real = dad_loader::real(p);
            self.db.loader.unsaved.insert(real, d.text.clone());
        }
        d.id = Some(self.db.set(d.path.as_deref(), d.id, d.text.clone()));
        self.stale = true;
    }

    // ───── الإشعارات ─────

    fn notice(&mut self, method: &str, params: Value) {
        // إشعار لا نفهمه يُترك، كما يطلب البروتوكول.
        let _ = self.try_notice(method, params);
    }

    fn try_notice(&mut self, method: &str, params: Value) -> Result<(), serde_json::Error> {
        match method {
            "textDocument/didOpen" => {
                let p: lsp::DidOpenTextDocumentParams = from_value(params)?;
                let d = p.text_document;
                let key = d.uri.as_str().to_owned();
                let doc = Doc {
                    path: to_path(&d.uri),
                    uri: d.uri,
                    version: d.version,
                    text: d.text,
                    id: None,
                };
                self.docs.insert(key.clone(), doc);
                self.load(&key);
            }
            "textDocument/didChange" => {
                let p: lsp::DidChangeTextDocumentParams = from_value(params)?;
                let key = p.text_document.uri.as_str().to_owned();
                let enc = self.enc;
                let Some(d) = self.docs.get_mut(&key) else {
                    return Ok(());
                };
                d.version = p.text_document.version;
                for change in p.content_changes {
                    let Some(r) = change.range else {
                        d.text = change.text;
                        continue;
                    };
                    let lines = Lines::new(&d.text, enc);
                    let (a, b) = (lines.offset(r.start), lines.offset(r.end));
                    d.text.replace_range(a.min(b)..a.max(b), &change.text);
                }
                self.load(&key);
            }
            "textDocument/didClose" => {
                let p: lsp::DidCloseTextDocumentParams = from_value(params)?;
                let key = p.text_document.uri.as_str();
                if let Some(path) = self.docs.remove(key).and_then(|d| d.path) {
                    self.db.loader.unsaved.remove(&dad_loader::real(&path));
                    self.reread(&path);
                }
                self.sent.remove(key);
                self.publish_one(p.text_document.uri.clone(), None, vec![]);
                self.stale = true;
            }
            "textDocument/didSave" => {
                // ملف جديد قد يكون وحدة لم يجدها غيره.
                self.db.files_changed();
                self.stale = true;
            }
            "workspace/didChangeWatchedFiles" => {
                let p: lsp::DidChangeWatchedFilesParams = from_value(params)?;
                for c in p.changes {
                    if let Some(path) = to_path(&c.uri) {
                        self.reread(&path);
                    }
                }
                self.db.files_changed();
                self.stale = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// يحدّث ملفاً نعرفه وليس مفتوحاً في المحرر.
    fn reread(&mut self, path: &Path) {
        let real = dad_loader::real(path);
        let same = |d: &Doc| d.path.as_ref().is_some_and(|p| dad_loader::real(p) == real);
        if self.docs.values().any(same) || !self.db.loader.has(path) {
            return;
        }
        match dad_loader::read_source(path) {
            Ok(text) => {
                self.db.set(Some(path), None, text);
            }
            Err(_) => self.db.forget(path),
        }
    }

    // ───── الأخطاء ─────

    fn publish(&mut self) {
        let docs = self.docs.iter();
        let docs: Vec<_> = docs
            .filter_map(|(k, d)| Some((k.clone(), d.uri.clone(), d.version, d.id?)))
            .collect();
        for (key, uri, version, id) in docs {
            let Some(file) = self.db.module(id).file else {
                continue;
            };
            let all = self.db.diagnostics(id);
            let lines = Lines::new(self.db.text(id), self.enc);
            let place = |s: Span| self.location(s);
            let all: Vec<_> = all
                .iter()
                .map(|d| view::diagnostic(d, file, &lines, &place, self.related))
                .collect();
            if self.sent.get(&key) != Some(&all) {
                self.sent.insert(key, all.clone());
                self.publish_one(uri, Some(version), all);
            }
        }
    }

    fn publish_one(&self, uri: lsp::Uri, version: Option<i32>, diagnostics: Vec<lsp::Diagnostic>) {
        self.tell(
            "textDocument/publishDiagnostics",
            lsp::PublishDiagnosticsParams {
                uri,
                diagnostics,
                version,
            },
        );
    }

    // ───── الأماكن ─────

    /// عنوان الوحدة كما يعرفه المحرر.
    fn uri(&self, id: ModuleId) -> Option<lsp::Uri> {
        let open = self.docs.values().find(|d| d.id == Some(id));
        match open {
            Some(d) => Some(d.uri.clone()),
            None => to_uri(&self.db.path(id)?),
        }
    }

    fn location(&self, s: Span) -> Option<lsp::Location> {
        let id = self.db.of_file(s.file)?;
        let lines = Lines::new(self.db.text(id), self.enc);
        Some(lsp::Location::new(self.uri(id)?, lines.range(s)))
    }

    fn range(&self, id: ModuleId, s: Span) -> lsp::Range {
        Lines::new(self.db.text(id), self.enc).range(s)
    }

    fn doc(&self, uri: &lsp::Uri) -> Result<ModuleId, (ErrorCode, String)> {
        let doc = self.docs.get(uri.as_str()).and_then(|d| d.id);
        doc.ok_or_else(|| invalid("ملف غير مفتوح"))
    }

    fn at(
        &self,
        p: &lsp::TextDocumentPositionParams,
    ) -> Result<(ModuleId, usize), (ErrorCode, String)> {
        let id = self.doc(&p.text_document.uri)?;
        let lines = Lines::new(self.db.text(id), self.enc);
        Ok((id, lines.offset(p.position)))
    }

    fn occ(
        &mut self,
        p: &lsp::TextDocumentPositionParams,
    ) -> Result<Option<(ModuleId, Occ)>, (ErrorCode, String)> {
        let (id, offset) = self.at(p)?;
        Ok(self.db.index(id).at(offset).map(|o| (id, *o)))
    }

    // ───── المشروع كله ─────

    /// يحمّل كل ملفات المشروع، ويقرأ من جديد ما تغير منها على القرص. false إن كان المجلد أكبر من أن نقرأه.
    fn whole_project(&mut self, near: ModuleId) -> bool {
        let mut roots = self.roots.clone();
        if roots.is_empty() {
            let dir = self
                .db
                .path(near)
                .and_then(|p| Some(p.parent()?.to_owned()));
            roots.extend(dir.and_then(|d| dad_loader::project_root(&d).or(Some(d))));
        }
        let (mut files, mut count) = (vec![], 0);
        while let Some(dir) = roots.pop() {
            let Ok(read) = dad_host::fs::read_dir(&dir) else {
                continue;
            };
            for e in read.flatten() {
                count += 1;
                if count > MAX_ENTRIES {
                    return false;
                }
                let (path, name) = (e.path(), e.file_name());
                let name = name.to_string_lossy();
                let Ok(ty) = e.file_type() else { continue };
                if ty.is_dir() {
                    if !name.starts_with('.') && name != "target" && name != "node_modules" {
                        roots.push(path);
                    }
                } else if path.extension().is_some_and(|x| x == "dad") {
                    files.push(path);
                }
            }
        }
        // ملفات محمّلة من خارج المجلد، أو حُذفت.
        let known: Vec<_> = self.db.modules().filter_map(|m| self.db.path(m)).collect();
        for p in known {
            self.reread(&p);
        }
        files.sort();
        for p in files {
            if !self.db.loader.has(&p) {
                if let Ok(text) = dad_loader::read_source(&p) {
                    self.db.set(Some(&p), None, text);
                }
            }
        }
        self.db.refresh();
        true
    }

    // ───── الطلبات ─────

    fn request(&mut self, method: &str, params: Value) -> Answer {
        match method {
            "textDocument/completion" => {
                let p: lsp::CompletionParams = from_value(params).map_err(invalid)?;
                self.completion(&p.text_document_position)
            }
            "textDocument/hover" => {
                let p: lsp::HoverParams = from_value(params).map_err(invalid)?;
                let (id, offset) = self.at(&p.text_document_position_params)?;
                let found = hover::hover(&mut self.db, id, offset);
                send(found.map(|(at, text)| lsp::Hover {
                    contents: lsp::HoverContents::Markup(markdown(text)),
                    range: Some(self.range(id, at)),
                }))
            }
            "textDocument/signatureHelp" => {
                let p: lsp::SignatureHelpParams = from_value(params).map_err(invalid)?;
                let (id, offset) = self.at(&p.text_document_position_params)?;
                let found = hover::signature(&mut self.db, id, offset);
                send(found.map(help))
            }
            "textDocument/definition" => {
                let p: lsp::GotoDefinitionParams = from_value(params).map_err(invalid)?;
                let found = self.occ(&p.text_document_position_params)?;
                let place = found.and_then(|(_, o)| match o.near {
                    To::At(at) => self.location(at),
                    To::Module(m) => self.location(Span::new(self.db.module(m).file?, 0, 0)),
                    _ => None,
                });
                send(place)
            }
            "textDocument/references" => {
                let p: lsp::ReferenceParams = from_value(params).map_err(invalid)?;
                let Some((id, o)) = self.occ(&p.text_document_position)? else {
                    return Ok(Value::Null);
                };
                self.whole_project(id);
                let all = rename::uses(&mut self.db, o.to).into_iter();
                let wanted = all.filter(|(_, o)| p.context.include_declaration || !o.def);
                let all: Vec<_> = wanted.filter_map(|(_, o)| self.location(o.span)).collect();
                send(all)
            }
            "textDocument/prepareRename" => {
                let p: lsp::TextDocumentPositionParams = from_value(params).map_err(invalid)?;
                let Some((id, o)) = self.occ(&p)? else {
                    return Ok(Value::Null);
                };
                rename::allowed(&self.db, &o).map_err(refuse)?;
                Ok(json!({
                    "range": self.range(id, o.span),
                    "placeholder": self.db.sm.text(o.span),
                }))
            }
            "textDocument/rename" => {
                let p: lsp::RenameParams = from_value(params).map_err(invalid)?;
                self.rename(&p)
            }
            "textDocument/documentSymbol" => {
                let p: lsp::DocumentSymbolParams = from_value(params).map_err(invalid)?;
                let id = self.doc(&p.text_document.uri)?;
                send(view::symbols(&mut self.db, id, self.enc))
            }
            "textDocument/codeAction" => {
                let p: lsp::CodeActionParams = from_value(params).map_err(invalid)?;
                self.actions(&p)
            }
            "textDocument/formatting" => {
                let p: lsp::DocumentFormattingParams = from_value(params).map_err(invalid)?;
                let id = self.doc(&p.text_document.uri)?;
                let edit = view::format(&mut self.db, id, self.digits);
                let edit = edit.map(|(at, text)| lsp::TextEdit::new(self.range(id, at), text));
                send(edit.into_iter().collect::<Vec<_>>())
            }
            "textDocument/inlayHint" => {
                let p: lsp::InlayHintParams = from_value(params).map_err(invalid)?;
                let id = self.doc(&p.text_document.uri)?;
                self.hints(id, p.range)
            }
            "textDocument/semanticTokens/full" => {
                let p: lsp::SemanticTokensParams = from_value(params).map_err(invalid)?;
                let id = self.doc(&p.text_document.uri)?;
                send(lsp::SemanticTokens {
                    result_id: None,
                    data: view::semantic_tokens(&mut self.db, id, self.enc),
                })
            }
            _ => Err((ErrorCode::MethodNotFound, format!("«{method}» غير مدعوم"))),
        }
    }

    fn completion(&mut self, p: &lsp::TextDocumentPositionParams) -> Answer {
        let (id, offset) = self.at(p)?;
        let Some(found) = complete::complete(&mut self.db, id, offset) else {
            return Ok(Value::Null);
        };
        let lines = Lines::new(self.db.text(id), self.enc);
        let range = lsp::Range::new(lines.position(found.start), lines.position(found.end));
        let typed = &self.db.text(id)[found.start..offset];
        let items = found.items.into_iter().enumerate().filter_map(|(n, i)| {
            if i.what == Shape::Block && !self.snippets {
                return None;
            }
            let snippet = i.snippet.filter(|_| self.snippets);
            // بعد الاسم قوس من قبل، فلا نضيف آخر.
            let called = self.db.text(id)[found.end..].starts_with('(');
            let snippet = snippet.filter(|_| !called || i.what == Shape::Block);
            let format = match snippet {
                Some(_) => lsp::InsertTextFormat::SNIPPET,
                None => lsp::InsertTextFormat::PLAIN_TEXT,
            };
            let text = snippet.unwrap_or_else(|| i.label.clone());
            Some(lsp::CompletionItem {
                kind: Some(shape(i.what)),
                detail: Some(i.detail).filter(|d| !d.is_empty()),
                documentation: i
                    .note
                    .or(i.doc)
                    .map(|t| lsp::Documentation::MarkupContent(markdown(t))),
                sort_text: Some(format!("{n:05}")),
                filter_text: Some(typed.to_owned()).filter(|t| !t.is_empty()),
                insert_text_format: Some(format),
                insert_text_mode: Some(lsp::InsertTextMode::ADJUST_INDENTATION),
                text_edit: Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit::new(
                    range, text,
                ))),
                label: i.label,
                ..Default::default()
            })
        });
        send(lsp::CompletionList {
            // المطابقة عندنا، فنريد أن نُسأل مع كل حرف.
            is_incomplete: true,
            items: items.collect(),
        })
    }

    fn rename(&mut self, p: &lsp::RenameParams) -> Answer {
        let Some((id, _)) = self.occ(&p.text_document_position)? else {
            return Err(refuse("لا يوجد اسم هنا".into()));
        };
        if !self.whole_project(id) {
            return Err(refuse(
                "مجلد المشروع كبير جداً لنبحث فيه كله. افتح مجلد المشروع وحده".into(),
            ));
        }
        // تحميل الملفات الأخرى قد يغير ما نعرفه عن الاسم.
        let Some((_, o)) = self.occ(&p.text_document_position)? else {
            return Err(refuse("لا يوجد اسم هنا".into()));
        };
        let done = rename::rename(&mut self.db, &o, &p.new_name).map_err(refuse)?;
        let mut changes = serde_json::Map::new();
        for spans in done.edits.values() {
            let Some(places) = spans
                .iter()
                .map(|s| self.location(*s))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let Some(first) = places.first() else {
                continue;
            };
            let uri = first.uri.as_str().to_owned();
            let edits = places
                .iter()
                .map(|l| lsp::TextEdit::new(l.range, p.new_name.clone()));
            changes.insert(uri, send(edits.collect::<Vec<_>>())?);
        }
        if let Some(first) = done.skipped.first() {
            let file = self.db.sm.file(first.file);
            let line = file.line_col(first.start as usize).line;
            let message = format!(
                "بقي الاسم القديم بعد نقطة في {} مواضع لم أعرف نوع ما قبلها. أولها في {}، السطر {}",
                dad_span::eastern(done.skipped.len()),
                file.name,
                dad_span::eastern(line),
            );
            self.tell(
                "window/showMessage",
                json!({ "type": 2, "message": message }),
            );
        }
        Ok(json!({ "changes": changes }))
    }

    fn actions(&mut self, p: &lsp::CodeActionParams) -> Answer {
        let id = self.doc(&p.text_document.uri)?;
        let file = self.db.module(id).file;
        let all = self.db.diagnostics(id);
        let lines = Lines::new(self.db.text(id), self.enc);
        let place = |s: Span| self.location(s);
        let mut out = vec![];
        for d in all.iter().filter(|d| !d.fixes.is_empty()) {
            let Some(file) = file else { continue };
            let shown = view::diagnostic(d, file, &lines, &place, self.related);
            if shown.range.start > p.range.end || shown.range.end < p.range.start {
                continue;
            }
            for f in &d.fixes {
                let mut changes: BTreeMap<String, Vec<lsp::TextEdit>> = BTreeMap::new();
                for (at, text) in &f.edits {
                    if let Some(l) = self.location(*at) {
                        let edit = lsp::TextEdit::new(l.range, text.clone());
                        changes
                            .entry(l.uri.as_str().to_owned())
                            .or_default()
                            .push(edit);
                    }
                }
                out.push(json!({
                    "title": f.title,
                    "kind": "quickfix",
                    "isPreferred": d.fixes.len() == 1,
                    "diagnostics": [shown],
                    "edit": { "changes": changes },
                }));
            }
        }
        Ok(Value::Array(out))
    }

    fn hints(&mut self, id: ModuleId, range: lsp::Range) -> Answer {
        let Some(file) = self.db.module(id).file else {
            return Ok(Value::Null);
        };
        let lines = Lines::new(self.db.text(id), self.enc);
        let within = Span::new(file, lines.offset(range.start), lines.offset(range.end));
        let all = view::hints(&mut self.db, id, within);
        let lines = Lines::new(self.db.text(id), self.enc);
        let all = all.into_iter().map(|(at, label, ty)| lsp::InlayHint {
            position: lines.position(at),
            label: lsp::InlayHintLabel::String(label),
            kind: Some(match ty {
                true => lsp::InlayHintKind::TYPE,
                false => lsp::InlayHintKind::PARAMETER,
            }),
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: Some(!ty),
            data: None,
        });
        send(all.collect::<Vec<_>>())
    }
}

fn markdown(value: String) -> lsp::MarkupContent {
    lsp::MarkupContent {
        kind: lsp::MarkupKind::Markdown,
        value,
    }
}

fn help(h: hover::Help) -> lsp::SignatureHelp {
    let params = h.sig.params.iter().map(|p| lsp::ParameterInformation {
        label: lsp::ParameterLabel::Simple(p.0.clone()),
        documentation: None,
    });
    let active = h.active.map(|i| i as u32);
    lsp::SignatureHelp {
        signatures: vec![lsp::SignatureInformation {
            label: h.sig.label(),
            documentation: Some(h.text)
                .filter(|t| !t.is_empty())
                .map(|t| lsp::Documentation::MarkupContent(markdown(t))),
            parameters: Some(params.collect()),
            active_parameter: active,
        }],
        active_signature: Some(0),
        active_parameter: active,
    }
}

fn shape(s: Shape) -> lsp::CompletionItemKind {
    use lsp::CompletionItemKind as K;
    match s {
        Shape::Keyword => K::KEYWORD,
        Shape::Block => K::SNIPPET,
        Shape::Is(w) => match w {
            What::Var | What::Param => K::VARIABLE,
            What::Const => K::CONSTANT,
            What::Func => K::FUNCTION,
            What::Class => K::CLASS,
            What::Method => K::METHOD,
            What::Field => K::FIELD,
            What::Module => K::MODULE,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_inside_does_not_stop_the_server() {
        let mut s = Server::new(Box::new(drop), &json!({}));
        let uri = "file:///dad/a.dad";
        let doc = json!({ "uri": uri, "languageId": "dad", "version": 1, "text": "اطبع(١)\n" });
        s.notice("textDocument/didOpen", json!({ "textDocument": doc }));
        assert!(s.guard(|_| panic!("عطل مقصود في الاختبار")).is_none());
        // القاعدة جديدة، وفيها النص الذي في المحرر.
        let at = json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 1 },
        });
        let answer = s.guard(|s| s.request("textDocument/hover", at));
        let answer = answer.expect("بلا انهيار").expect("رد");
        assert!(answer["contents"]["value"]
            .to_string()
            .contains("تطبع القيم"));
    }

    #[test]
    fn talks_without_threads() {
        let mut t = Talk::default();
        let mut tell = |method: &str, id: i32, params: Value| {
            let m = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            t.message(&m.to_string())
        };
        assert!(tell("textDocument/hover", 1, json!({})).is_empty());
        let hello = tell("initialize", 2, json!({}));
        assert!(hello[0].contains("hoverProvider"));
        assert!(t.message("ليس JSON").is_empty());
        let doc =
            json!({ "uri": "file:///a.dad", "languageId": "dad", "version": 1, "text": "اطبع(س)" });
        let open = json!({ "jsonrpc": "2.0", "method": "textDocument/didOpen", "params": { "textDocument": doc } });
        assert!(t.message(&open.to_string()).is_empty());
        let problems = t.settle();
        assert!(problems[0].contains("publishDiagnostics") && problems[0].contains("ض٠٣٠١"));
        assert!(t.settle().is_empty());
    }
}
