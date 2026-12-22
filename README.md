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
خطأ تشغيل[ض٠٣٠١]: المتغير «المجوع» غير معرّف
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

نسخة مبكرة. يعمل اليوم: المتغيرات والثوابت، الأعداد بلا حد للحجم، النصوص والاستيفاء، `إذا`، `طالما`، `لكل`، والدوال المدمجة. الدوال التي تعرّفها بنفسك والقوائم والأصناف قادمة.

## التشغيل

يلزم [Rust](https://www.rust-lang.org/tools/install) بالإصدار ١٫١٠٠ أو أحدث.

```bash
cargo build --release
./target/release/dad run examples/٠٢_جدول_الضرب.dad
./target/release/dad run -c 'اطبع(٢ ** ١٠٠)'
```

| الأمر | العمل |
|---|---|
| `dad run ملف.dad` | تشغيل البرنامج |
| `dad check ملف.dad` | فحصه دون تشغيله |
| `dad explain ض٠٣٠١` | شرح خطأ |
| `dad tokens` و`dad ast` | ما يراه المحلل اللفظي والنحوي |

إن كانت طرفيتك لا ترتب العربية جيداً، فاستخدم `--error-format=simple`.

## الوثائق

[المواصفة](docs/SPEC.md) · [القواعد النحوية](docs/GRAMMAR.md) · [الأخطاء](docs/ERRORS.md) · [بنية المشروع](docs/ARCHITECTURE.md) · [القرارات](docs/DECISIONS)

## English

Dad (ضاد) is a programming language with Arabic keywords and Arabic error messages, written in Rust. It accepts both Arabic-Indic and Western digits, and treats spelling variants of the same Arabic word (diacritics, hamza forms, tatweel) as one name. This is an early version: a lexer, an error-recovering parser and a tree-walking interpreter that runs variables, conditions, loops and built-in functions. User functions, lists and classes parse but do not run yet.

## الترخيص

[MIT](LICENSE-MIT) أو [Apache 2.0](LICENSE-APACHE)، حسب اختيارك.
