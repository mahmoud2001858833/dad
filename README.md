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

يعمل اليوم: المتغيرات والأعداد بلا حد للحجم والنصوص، والشروط والحلقات، والدوال والإغلاقات، والقوائم والقواميس والصفوف والمجموعات، والاستثناءات، والأصناف والوراثة، والوحدات والحزم. لا توجد بعد وحدة للملفات أو الشبكة.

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
cargo install --path crates/dad_cli
dad examples/٠٢_جدول_الضرب.dad
```

| الأمر | العمل |
|---|---|
| `dad` | طرفية تفاعلية: تكتب سطراً فترى ناتجه |
| `dad ملف.dad` | تشغيل البرنامج |
| `dad check مسار` | عرض الأخطاء دون تشغيل |
| `dad fmt مسار` | إعادة كتابة الشيفرة بالشكل القياسي، و`--check` للفحص فقط |
| `dad lint مسار` | نصائح لتحسين الشيفرة |
| `dad test مسار` | تشغيل دوال `اختبار_*` في ملفات `اختبار_*.dad` |
| `dad explain ض٠٣٠١` | شرح خطأ |
| `dad tokens` و`dad ast` | ما يراه المحلل اللفظي والنحوي |
| `dad dis` | تعليمات الآلة الافتراضية، وبجانبها سطور البرنامج |

في [examples](examples) خمسة عشر برنامجاً قصيراً، ومشروعان من عدة ملفات: [الدرجات](examples/درجات) و[المكتبة](examples/مكتبة) ومعها اختباراتها.

إن كانت طرفيتك لا ترتب العربية جيداً، فاستخدم `--error-format=simple`.

## الوثائق

[المواصفة](docs/SPEC.md) · [القواعد النحوية](docs/GRAMMAR.md) · [الأخطاء](docs/ERRORS.md) · [التسمية](docs/NAMING.md) · [بنية المشروع](docs/ARCHITECTURE.md) · [الأداء](docs/PERFORMANCE.md) · [القرارات](docs/DECISIONS)

## English

Dad (ضاد) is a programming language with Arabic keywords and Arabic error messages, written in Rust. It accepts both Arabic-Indic and Western digits, and treats spelling variants of the same Arabic word (diacritics, hamza forms, tatweel) as one name. Version 0.1 is experimental and the syntax may change. It has functions and closures, lists, dictionaries, sets and tuples, exceptions, classes, modules and packages, an interactive prompt, a formatter, a linter and a test runner. Programs are compiled to bytecode and run on a virtual machine with a tracing garbage collector. There is no file or network library yet.

## الترخيص

[MIT](LICENSE-MIT) أو [Apache 2.0](LICENSE-APACHE)، حسب اختيارك.
