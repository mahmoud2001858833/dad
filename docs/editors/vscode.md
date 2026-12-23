# VS Code

الإضافة في `editor/vscode`، ولم تُنشر في متجر. لتجربتها تبني ملفها ثم تثبته بيدك:

```bash
cargo build
cd editor
npm ci --ignore-scripts
npm run package -w vscode
code --install-extension vscode/dist/dad-lang.vsix
```

ما تعطيه، وحدود الاتجاه من اليمين، والإعدادات في [صفحة الإضافة](../../editor/vscode/README.md).

## الاختبار

`npm test -w vscode` يفحص الإزاحة على كل الأمثلة، والمقتطفات، والترجمة. و`npm run test:vscode -w vscode` يفتح VS Code حقيقياً في مجلد مؤقت ويسأله ما يسأله المستخدم: خطأ وإصلاحه، وإكمال، وتعريف، وتنسيق، وكتابة، وتشغيل، وتنقيح. ينزّل نسخة للاختبار، أو يستعمل المثبتة إن حددتها:

```bash
VSCODE_BIN="/Applications/Visual Studio Code.app/Contents/MacOS/Code" npm run test:vscode -w vscode
```

لا يقرأ إعداداتك ولا إضافاتك ولا يغيّرها.
