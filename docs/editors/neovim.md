# Neovim

يحتاج 0.11 أو أحدث. ضع هذا في `init.lua`:

```lua
vim.filetype.add({ extension = { dad = 'dad' } })

vim.lsp.config('dad', {
  cmd = { 'dad', 'lsp' },
  filetypes = { 'dad' },
  root_markers = { 'ضاد.toml', '.git' },
})
vim.lsp.enable('dad')

vim.api.nvim_create_autocmd('LspAttach', {
  callback = function(args)
    local client = vim.lsp.get_client_by_id(args.data.client_id)
    if client and client.name == 'dad' then
      vim.lsp.completion.enable(true, client.id, args.buf, { autotrigger = true })
      vim.lsp.inlay_hint.enable(true, { bufnr = args.buf })
    end
  end,
})
```

`K` للشرح، و`grn` لإعادة التسمية، و`gra` للإصلاح السريع، و`grr` للاستخدامات.

العربية من اليمين: `:set termbidi` إن كانت طرفيتك ترتب النص بنفسها، وإلا `:set arabic`.
