# القواعد النحوية

هذه القواعد تصف ما يقبله المحلل النحوي اليوم. أي تغيير في `crates/dad_parser` يجب أن يظهر هنا.

الكلمات بين علامات التنصيص هي الكلمات المفتاحية بشكلها المطبَّع (`اذا` لا `إذا`). الرمز `,` يعني الفاصلة العربية أو الإنجليزية. `NEWLINE` نهاية السطر، ولا يُحسب داخل الأقواس ولا بعد عامل ينتظر قيمة.

## الجمل

```ebnf
program     = { NEWLINE } { statement ( NEWLINE { NEWLINE } | EOF ) } ;
block       = { NEWLINE } { statement NEWLINE { NEWLINE } } ;

statement   = var_decl | assign | expr | if | while | for
            | func_decl | class_decl | decorated | match | try | with | return | raise
            | import | scope | assert | del
            | "توقف" | "تابع" | "تجاوز" ;

var_decl    = ( "متغير" | "ثابت" ) ( IDENT [ ":" type ] "=" expr | pattern "=" exprs ) ;
assign      = target "=" exprs
            | target ( "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=" ) exprs
            | target "," target { "," target } "=" exprs ;
target      = IDENT | primary "." NAME | primary "[" subscript "]" ;
exprs       = expr { "," expr } [ "," ] ;      (* أكثر من قيمة تصبح صفاً *)

if          = "اذا" expr NEWLINE block
              { "والا" "اذا" expr NEWLINE block }
              [ "والا" NEWLINE block ]
              "انتهي" ;
while       = "طالما" expr NEWLINE block "انتهي" ;
for         = "لكل" [ "غير_متزامن" ] pattern "في" expr NEWLINE block "انتهي" ;
pattern     = names | "(" names ")" ;
names       = IDENT { "," IDENT } [ "," ] ;

func_decl   = [ "غير_متزامن" ] "دالة" IDENT "(" [ params ] ")" [ "->" type ] NEWLINE block "انتهي" ;
params      = param { "," param } [ "," ] ;
param       = IDENT [ ":" type ] [ "=" expr ]
            | "*" IDENT [ ":" type ]
            | "**" IDENT [ ":" type ] ;
return      = "أرجع" [ exprs ] ;

class_decl  = "صنف" IDENT [ "يرث" expr ] NEWLINE
              { ( method | operator | var_decl | "تجاوز" ) NEWLINE { NEWLINE } }
              "انتهي" ;
method      = { "@" expr NEWLINE } func_decl ;
decorated   = "@" expr NEWLINE { "@" expr NEWLINE } ( func_decl | class_decl ) ;
operator    = "عامل" op_name "(" params ")" [ "->" type ] NEWLINE block "انتهي" ;
op_name     = "+" | "-" | "*" | "/" | "//" | "%" | "**"
            | "==" | "!=" | "<" | ">" | "<=" | ">=" | "[" "]" | "[" "]" "=" ;

try         = "حاول" NEWLINE block
              { "التقط" expr [ "باسم" IDENT ] NEWLINE block }
              [ "اخيرا" NEWLINE block ]
              "انتهي" ;            (* يلزم «التقط» أو «أخيراً» واحد على الأقل *)
with        = "مع" [ "غير_متزامن" ] expr [ "باسم" IDENT ] NEWLINE block "انتهي" ;
raise       = "ارفع" [ expr [ "بسبب" expr ] ] ;   (* «ارفع» وحدها داخل «التقط» فقط *)

import      = "استورد" dotted [ "باسم" IDENT ]
            | "من" ( dotted | "." { "." } [ dotted ] ) "استورد" alias { "," alias } ;
alias       = IDENT [ "باسم" IDENT ] ;
dotted      = IDENT { "." IDENT } ;

scope       = ( "خارجي" | "عام" ) IDENT { "," IDENT } ;
assert      = "اكد" expr [ "," expr ] ;
del         = "احذف" expr { "," expr } ;
type        = one_type { "|" one_type } ;
one_type    = ( IDENT | "عدم" ) [ "[" [ type { "," type } [ "," ] ] "]" ] ;
```

## التعابير

من الأقل أولوية إلى الأعلى:

```ebnf
expr        = yield | lambda | pour [ "اذا" or "والا" expr ] ;
pour        = or { "|>" pour_step } ;          (* يجوز أن يسبقه NEWLINE *)
pour_step   = lambda | [ "انتظر" ] primary ;   (* القيمة أول معطيات آخر استدعاء *)
yield       = "انتج" [ "من" expr | exprs ] ;
lambda      = "دالة" "(" [ params ] ")" "=>" expr ;
or          = and { "او" and } ;
and         = not { "و" not } ;
not         = "ليس" not | comparison ;
comparison  = union { compare_op union } ;
compare_op  = "==" | "!=" | "<" | ">" | "<=" | ">="
            | "في" | "ليس" "في" | "هو" | "هو" "ليس" ;
union       = inter { "|" inter } [ ( "؟؟" | "??" ) union ] ;  (* اتحاد مجموعتين، والبديل عند عدم *)
inter       = sum { "&" sum } ;                (* تقاطعهما *)
sum         = term { ( "+" | "-" ) term } ;
term        = unary { ( "*" | "/" | "//" | "%" ) unary } ;
unary       = ( "-" | "+" ) unary | power ;
power       = await [ "**" unary ] ;
await       = [ "انتظر" ] primary ;
primary     = atom { ( "." | "؟." | "?." ) NAME | "(" [ args ] ")" | "[" subscript "]" } ;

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

## المطابقة

```ebnf
match       = "طابق" exprs NEWLINE case { case } "انتهي" ;
case        = "حالة" cases [ "اذا" expr ] NEWLINE block ;
cases       = item { "," item } [ "," ] ;      (* بفاصلة أو نجمة: صف بلا أقواس *)
item        = case_pattern | "*" IDENT ;
case_pattern = one_case { "|" one_case } ;
one_case    = [ "-" ] ( INT | FLOAT ) | STRING | "صح" | "خطا" | "عدم"
            | IDENT
            | dotted_name [ "(" [ field { "," field } [ "," ] ] ")" ]
            | "[" [ cases ] "]" | "(" [ cases ] ")"
            | "{" [ key ":" case_pattern { "," key ":" case_pattern } ] [ "**" IDENT ] "}" ;
field       = case_pattern | NAME "=" case_pattern ;
dotted_name = IDENT { "." NAME } ;             (* بلا نقطة ولا قوسين: اسم يلتقط *)
```

النص في النمط بلا استيفاء. و`خطأ(...)` بقوسين صنف الأخطاء.

## الكلمات في غير مكانها

`عامل` و`بسبب` ليستا محجوزتين: لهما معنى في مكانهما وحده، وتصلحان اسمين في غيره. و`NAME` اسم بعد النقطة، ويجوز أن يكون كلمة مفتاحية.

في `التقط` و`يرث` و`ارفع` و`هو_من` الكلمة `خطأ` تعني صنف الأخطاء، لا القيمة المنطقية.

ليست في القواعد: كتابة المجموعة بين قوسين `{١، ٢}` (استخدم `مجموعة([١، ٢])`).
