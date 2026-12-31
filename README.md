# ضاد

لغة برمجة كلماتها عربية، ورسائل أخطائها عربية، مكتوبة بلغة Rust.

```
متغير الاسم = اقرأ("ما اسمك؟ ")

لكل رقم في مدى(١، ٤)
    اطبع("{رقم}. أهلاً يا {الاسم}")
انتهى
```

وعندما يحدث خطأ:

```
خطأ[ض٠٣٠١]: المتغير «المجوع» غير معرّف
  ┌─ حساب.dad، السطر ٢، العمود ٦
  │
١ │ متغير المجموع = ٥
  │       ------- عُرّف «المجموع» هنا
٢ │ اطبع(المجوع)
  │      ^^^^^^ هذا الاسم غير معروف
  │
  = مساعدة: هل تقصد «المجموع»؟
```

## الوضع الحالي

> **نسخة تجريبية (٠٫١)، الصياغة قد تتغير.**

يعمل اليوم: المتغيرات والأعداد بلا حد للحجم والنصوص، والشروط والحلقات، والدوال والإغلاقات، والقوائم والقواميس والصفوف والمجموعات، والاستثناءات، والأصناف والوراثة، والوحدات والحزم، والمولدات والمزخرفات والمطابقة، والبرمجة غير المتزامنة والتوازي. وفي المكتبة القياسية أكثر من ١٢٠ وحدة، منها الملفات والتاريخ (الميلادي والهجري) وjson وhttp وقاعدة البيانات، ومجسمات تُطبع على الطابعة ثلاثية الأبعاد.

```
صنف طالب
    دالة بناء(ذات، الاسم، الدرجات)
        ذات.الاسم = الاسم
        ذات.الدرجات = الدرجات
    انتهى

    دالة المعدل(ذات)
        أرجع مجموع(ذات.الدرجات) / طول(ذات.الدرجات)
    انتهى
انتهى

ثابت الطلاب = [طالب("سلمى"، [٩٥، ٨٨])، طالب("خالد"، [٧٠، ٦٥])]
لكل ط في مرتبة(الطلاب، المفتاح = دالة(ط) => ط.المعدل())
    اطبع("{ط.الاسم}: {ط.المعدل()}")
انتهى
```

## التثبيت

لم يُنشر ملف جاهز بعد، فابنِ البرنامج من المصدر. يلزم [Rust](https://www.rust-lang.org/tools/install) بالإصدار ١٫١٠٠ أو أحدث.

```bash
git clone https://github.com/mahmoud2001858833/dad
cd dad
cargo install --path crates/dad_cli
dad examples/٠٢_جدول_الضرب.dad
```

| الأمر | العمل |
|---|---|
| `dad` | طرفية تفاعلية: تكتب سطراً فترى ناتجه |
| `dad ملف.dad` | تشغيل البرنامج |
| `dad check مسار` | عرض الأخطاء دون تشغيل، ومنها أخطاء الأنواع |
| `dad fmt مسار` | إعادة كتابة الشيفرة بالشكل القياسي، و`--check` للفحص فقط |
| `dad lint مسار` | نصائح لتحسين الشيفرة |
| `dad typecheck مسار` | فحص الأنواع وحدها |
| `dad lsp` | خادم اللغة للمحررات. الإعداد في `docs/editors/` |
| `dad debug` | المنقّح للمحررات: تنفيذ البرنامج خطوة خطوة. [كيف تستعمله](docs/guides/debugger.md) |
| `dad doc` | صفحات HTML تشرح المكتبة القياسية، أو ملفك |
| `dad board ملف.dad` | ترجمته إلى برنامج أردوينو يعمل على لوحة ESP32. [الدليل](docs/guides/board.md) |
| `dad test مسار` | تشغيل دوال `اختبار_*` في ملفات `اختبار_*.dad` |
| `dad grade حل اختبارات` | تصحيح حل طالب باختبارات المعلم، في وضع معزول |
| `dad run --sandbox ملف.dad` | تشغيل برنامج لا تثق به، بلا ملفات ولا شبكة إلا ما تسمح به. [الشرح](docs/SANDBOX.md) |
| `dad run --profile ملف.dad` | أي الدوال والأسطر تأخذ الوقت |
| `dad new اسم` | مشروع جديد |
| `dad add` و`dad install` و`dad update` | حزم المشروع، من مجلد أو git. الشرح في [الدليل](docs/guides/packages.md) |
| `dad explain ض٠٣٠١` | شرح خطأ |
| `dad find جذر` | البحث في دوال المكتبة القياسية |
| `dad tokens` و`dad ast` | ما يراه المحلل اللفظي والنحوي |
| `dad dis` | تعليمات الآلة الافتراضية، وبجانبها سطور البرنامج |

في [examples](examples) خمسة عشر برنامجاً قصيراً، ومشروعان من عدة ملفات: [الدرجات](examples/درجات) و[المكتبة](examples/مكتبة) ومعها اختباراتها. و[وصفات](examples/وصفات) موقع ويب كامل، وفيه ما يلزم لنشره. و[معلم](examples/معلم) موقع يعلّم البرمجة: دروس، وتصحيح، ومرشد يشرح الخطأ، وصفوف للمعلمين. و[موقع](examples/موقع) موقع اللغة نفسها: المحرك، والدورة، والكتاب، والمكتبة، والبحث، ومجسم لحرف الضاد. وفي [examples/stdlib](examples/stdlib) أمثلة على وحدات المكتبة، ومثال `اختبار` هو اختبارات المشروعين.

ولتكتب ضاد بمساعدة نموذج ذكاء اصطناعي، أعطه [هذه الصفحة](docs/ai/reference.md) أولاً.

إن كانت طرفيتك لا ترتب العربية جيداً، فاستخدم `--error-format=simple`.

## المحرر

في [editor](editor) ملعب يعمل في المتصفح: محرر من اليمين إلى اليسار، وتشغيل وإيقاف، وأخطاء وإكمال أثناء الكتابة، وأمثلة ودروس، ورابط يحمل البرنامج. لم يُنشر بعد. لتجربته على جهازك:

```bash
cargo build && cd editor && npm ci && npm run dev
```

## تعلّم

- [تعلّم البرمجة بضاد](docs/book/README.md): كتاب لمن لم يكتب برنامجاً من قبل. تسعة عشر فصلاً، من أول سطر حتى موقع ويب، ثم Python وJavaScript، ومعها تمارين وحلولها.
- [أدلة قصيرة](docs/guides/README.md): أربعة وعشرون سؤالاً من نوع «كيف أقرأ ملفاً؟»، ومقارنة مع Python.
- خمسة عشر درساً تفاعلياً داخل الملعب.

كل مثال فيها يُشغَّل مع اختبارات المشروع، ويُقارن بالناتج المكتوب تحته.

## موقع التوثيق

في [site](site) موقع فيه الكتاب والأدلة وصفحات الأخطاء ومرجع المكتبة، وبحث. يُبنى من `docs/` ومن `dad doc`، فالتعديل هناك. لم يُنشر بعد. لتشغيله على جهازك، ثم افتح `http://localhost:4330`:

```bash
cargo build && cd site && npm ci && npm run local
```

بعد البناء، يفحص `npm run test:links` كل الروابط، ويسأل `npm run test:search` البحث عشرة أسئلة.

## الوثائق

[المواصفة](docs/SPEC.md) · [القواعد النحوية](docs/GRAMMAR.md) · [الأخطاء](docs/ERRORS.md) · [التسمية](docs/NAMING.md) · [بنية المشروع](docs/ARCHITECTURE.md) · [الأداء](docs/PERFORMANCE.md) · [الوضع المعزول](docs/SANDBOX.md) · [الأمان](SECURITY.md) · [دليل المكتبة](docs/STDLIB_GUIDE.md) · [القرارات](docs/DECISIONS)

## English

Dad (ضاد) is a programming language with Arabic keywords and Arabic error messages, written in Rust. It accepts both Arabic-Indic and Western digits, and treats spelling variants of the same Arabic word (diacritics, hamza forms, tatweel) as one name. Version 0.1 is experimental and the syntax may change. It has functions and closures, lists, dictionaries, sets and tuples, exceptions, classes, modules and packages, an interactive prompt, a formatter, a linter and a test runner. Programs are compiled to bytecode and run on a virtual machine with a tracing garbage collector. The standard library covers files, dates (Gregorian and Hijri), JSON, CSV and HTTP.

## الترخيص

[MIT](LICENSE-MIT) أو [Apache 2.0](LICENSE-APACHE)، حسب اختيارك.
