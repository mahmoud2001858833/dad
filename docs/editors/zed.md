# Zed

Zed لا يقبل لغة جديدة من الإعدادات وحدها، بل من إضافة صغيرة تعرّف اللغة وتخبره كيف يشغّل الخادم. الإضافة تحتاج قواعد Tree-sitter لضاد، ولم تُكتب بعد.

حين تُكتب، يكفي أن تشغّل الأمر `dad` بالمعامل `lsp`:

```rust
fn language_server_command(
    &mut self,
    _id: &LanguageServerId,
    worktree: &Worktree,
) -> Result<Command> {
    Ok(Command {
        command: worktree.which("dad").ok_or("dad ليس في PATH")?,
        args: vec!["lsp".into()],
        env: vec![],
    })
}
```
