# Sublime Text

١. ثبّت حزمة **LSP** من Package Control.

٢. أنشئ `Packages/User/Dad.sublime-syntax`، حتى يعرف المحرر ملفات ضاد:

```yaml
%YAML 1.2
---
name: Dad
file_extensions: [dad]
scope: source.dad
contexts:
  main:
    - match: '#.*$'
      scope: comment.line.dad
    - match: '"'
      scope: punctuation.definition.string.begin.dad
      push:
        - meta_scope: string.quoted.double.dad
        - match: '\\.'
          scope: constant.character.escape.dad
        - match: '"'
          pop: true
```

٣. في إعدادات LSP (`Preferences: LSP Settings`):

```json
{
  "semantic_highlighting": true,
  "clients": {
    "dad": {
      "enabled": true,
      "command": ["dad", "lsp"],
      "selector": "source.dad"
    }
  }
}
```
