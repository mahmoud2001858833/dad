# Helix

في `~/.config/helix/languages.toml`:

```toml
[language-server.dad]
command = "dad"
args = ["lsp"]

[[language]]
name = "dad"
scope = "source.dad"
file-types = ["dad"]
roots = ["ضاد.toml"]
comment-token = "#"
indent = { tab-width = 4, unit = "    " }
language-servers = ["dad"]
auto-format = true
```

ثم تأكد:

```bash
hx --health dad
```

تلوين Helix يعتمد على قواعد Tree-sitter، ولا توجد لضاد بعد. بقية الميزات لا تحتاجها.
