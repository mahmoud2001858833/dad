# القواعد النحوية

هذه القواعد تصف ما يقبله المحلل النحوي اليوم. أي تغيير في `crates/dad_parser` يجب أن يظهر هنا.

الكلمات بين علامات التنصيص هي الكلمات المفتاحية بشكلها المطبَّع (`اذا` لا `إذا`). الرمز `,` يعني الفاصلة العربية أو الإنجليزية. `NEWLINE` نهاية السطر، ولا يُحسب داخل الأقواس ولا بعد عامل ينتظر قيمة.

## الجمل

```ebnf
program     = { NEWLINE } { statement ( NEWLINE { NEWLINE } | EOF ) } ;
block       = { NEWLINE } { statement NEWLINE { NEWLINE } } ;

statement   = var_decl | assign | expr | if | while | for
            | func_decl | class_decl | try | return | raise
            | import | scope | assert | del
            | "توقف" | "تابع" | "تجاوز" ;

var_decl    = ( "متغير" | "ثابت" ) IDENT [ ":" type ] "=" expr ;
assign      = target ( "=" | "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=" ) expr ;
target      = IDENT | primary "." IDENT | primary "[" expr "]" ;

if          = "اذا" expr NEWLINE block
              { "والا" "اذا" expr NEWLINE block }
              [ "والا" NEWLINE block ]
              "انتهي" ;
while       = "طالما" expr NEWLINE block "انتهي" ;
for         = "لكل" pattern "في" expr NEWLINE block "انتهي" ;
pattern     = names | "(" names ")" ;
names       = IDENT { "," IDENT } [ "," ] ;

func_decl   = "دالة" IDENT "(" [ params ] ")" [ "->" type ] NEWLINE block "انتهي" ;
params      = param { "," param } [ "," ] ;
param       = IDENT [ ":" type ] [ "=" expr ]
            | "*" IDENT [ ":" type ]
            | "**" IDENT [ ":" type ] ;
return      = "ارجع" [ expr ] ;

class_decl  = "صنف" IDENT [ "يرث" expr ] NEWLINE
              { ( func_decl | var_decl | "تجاوز" ) NEWLINE { NEWLINE } }
              "انتهي" ;

try         = "حاول" NEWLINE block
              { "التقط" [ expr ] [ "باسم" IDENT ] NEWLINE block }
              [ "اخيرا" NEWLINE block ]
              "انتهي" ;            (* يلزم «التقط» أو «أخيراً» واحد على الأقل *)
raise       = "ارفع" [ expr ] ;

import      = "استورد" dotted [ "باسم" IDENT ]
            | "من" ( dotted | "." { "." } [ dotted ] ) "استورد" alias { "," alias } ;
alias       = IDENT [ "باسم" IDENT ] ;
dotted      = IDENT { "." IDENT } ;

scope       = ( "خارجي" | "عام" ) IDENT { "," IDENT } ;
assert      = "اكد" expr [ "," expr ] ;
del         = "احذف" expr { "," expr } ;
type        = ( IDENT | "عدم" ) [ "[" [ type { "," type } [ "," ] ] "]" ] ;
```

## التعابير

من الأقل أولوية إلى الأعلى:

```ebnf
expr        = lambda | or [ "اذا" or "والا" expr ] ;
lambda      = "دالة" "(" [ params ] ")" "=>" expr ;
or          = and { "او" and } ;
and         = not { "و" not } ;
not         = "ليس" not | comparison ;
comparison  = sum { compare_op sum } ;
compare_op  = "==" | "!=" | "<" | ">" | "<=" | ">="
            | "في" | "ليس" "في" | "هو" | "هو" "ليس" ;
sum         = term { ( "+" | "-" ) term } ;
term        = unary { ( "*" | "/" | "//" | "%" ) unary } ;
unary       = ( "-" | "+" ) unary | power ;
power       = primary [ "**" unary ] ;
primary     = atom { "." IDENT | "(" [ args ] ")" | "[" subscript "]" } ;

args        = arg { "," arg } [ "," ] | expr comp_clauses ;
arg         = expr | IDENT "=" expr | "*" expr | "**" expr ;
subscript   = expr | [ expr ] ":" [ expr ] [ ":" [ expr ] ] ;

atom        = INT | FLOAT | string | "صح" | "خطا" | "عدم" | "الاصل" | IDENT
            | "(" expr ")" | tuple | list | dict | comprehension | lambda ;
string      = STR_START { STR_PART | INTERP_START expr INTERP_END } STR_END ;
tuple       = "(" ")" | "(" expr "," [ expr { "," expr } [ "," ] ] ")" ;
list        = "[" [ expr { "," expr } [ "," ] ] "]" ;
dict        = "{" [ expr ":" expr { "," expr ":" expr } [ "," ] ] "}" ;
comprehension = "[" expr comp_clauses "]"
            | "(" expr comp_clauses ")"
            | "{" expr ":" expr comp_clauses "}" ;
comp_clauses = "لكل" pattern "في" or { "لكل" pattern "في" or | "اذا" or } ;
```

## محجوزة لإصدار لاحق

الكلمات `طابق` و`حالة` و`مع` و`غير_متزامن` و`انتظر` و`أنتج` محجوزة، واستخدامها يعطي الخطأ ض٠٢١٥.

ليست في القواعد بعد: الإسناد إلى أكثر من متغير، والإسناد إلى شريحة، والمجموعات `{١، ٢}`، والمزخرفات `@`، ودوال العوامل، و`ارفع ... بسبب ...`، واتحاد الأنواع بـ `|`.

## ما يقبله المحلل ولا ينفّذه المفسّر بعد

الدوال التي يعرّفها المستخدم، والأصناف، والقوائم والقواميس والصفوف، و`حاول`، والاستيراد. الأمر `dad ast` يعرض شجرتها، والأمران `dad run` و`dad check` يرفضانها قبل بدء التنفيذ بالخطأ ض٠٤١٠.
