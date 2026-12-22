//! ماكرو الربط: يحوّل وحدة Rust إلى وحدة ضاد.
//!
//! ```ignore
//! #[dad_module("_ملفات")]
//! mod files {
//!     /// يقرأ الملف كله.
//!     #[dad_function("اقرأ_نص")]
//!     fn read_text(
//!         cx: &mut Cx,
//!         #[ar("المسار")] path: PathArg,
//!         #[ar("الترميز")] #[default("utf-8")] encoding: String,
//!     ) -> Eval<String> { ... }
//! }
//! ```
//!
//! يولّد لكل دالة: فحص عدد القيم، وتحويل كل قيمة من `Value` (عبر `Take`) والناتج إليها (عبر
//! `Give`)، والرأس والشرح لـ `مساعدة()` وموقع التوثيق. المعامل الذي له `#[default(...)]` اختياري،
//! ويُعطى باسمه أو بترتيبه. و`#[rest]` على آخر معامل يأخذ ما بقي. و`#[dad_value("الاسم")]` على دالة
//! تأخذ `&mut Runtime` يضيف قيمة ثابتة تُحسب عند استيراد الوحدة.

use dad_lexer::normalize_ident;
use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{
    parse_macro_input, Attribute, Error, Expr, FnArg, Item, ItemFn, ItemMod, Lit, LitStr, Meta, Pat,
};

#[proc_macro_attribute]
pub fn dad_module(name: TokenStream, body: TokenStream) -> TokenStream {
    let name = parse_macro_input!(name as LitStr);
    let module = parse_macro_input!(body as ItemMod);
    expand(&name, module)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(name: &LitStr, mut module: ItemMod) -> syn::Result<Tokens> {
    let at = module.span();
    let Some((_, items)) = &mut module.content else {
        return Err(Error::new(at, "الوحدة تحتاج جسماً بين قوسين"));
    };
    let (mut names, mut functions, mut values) = (vec![], vec![], vec![]);
    let mut seen: Vec<String> = vec![];
    for item in items.iter_mut() {
        let Item::Fn(f) = item else { continue };
        let Some((i, is_value)) = f.attrs.iter().enumerate().find_map(|(i, a)| {
            let value = a.path().is_ident("dad_value");
            (value || a.path().is_ident("dad_function")).then_some((i, value))
        }) else {
            continue;
        };
        let arabic: LitStr = f.attrs.remove(i).parse_args()?;
        let key = normalize_ident(&arabic.value());
        if seen.contains(&key) {
            return Err(Error::new(arabic.span(), "اسم مكرر بعد التطبيع"));
        }
        seen.push(key);
        let doc = doc(&f.attrs);
        if doc.is_empty() && !name.value().is_empty() {
            return Err(Error::new(arabic.span(), "كل دالة تحتاج شرحاً بعد ///"));
        }
        let ident = &f.sig.ident;
        if is_value {
            values.push(quote!((#arabic, #doc, #ident as fn(&mut ::dad_runtime::Runtime) -> ::dad_runtime::Value)));
        } else {
            functions.push(function(f, &arabic, &doc)?);
        }
        names.push(arabic);
    }
    let about = doc(&module.attrs);
    let extra = quote! {
        pub static MODULE: ::dad_runtime::Native = ::dad_runtime::Native {
            name: #name,
            doc: #about,
            names: &[#(#names),*],
            functions: &[#(#functions),*],
            values: &[#(#values),*],
        };
    };
    items.push(Item::Verbatim(extra));
    Ok(quote!(#module))
}

/// نص تعليقات `///`، بلا المسافة الأولى من كل سطر.
fn doc(attrs: &[Attribute]) -> String {
    let lines = attrs.iter().filter_map(|a| match &a.meta {
        Meta::NameValue(m) if m.path.is_ident("doc") => match &m.value {
            Expr::Lit(l) => match &l.lit {
                Lit::Str(s) => Some(s.value()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    });
    let lines: Vec<String> = lines
        .map(|l| l.strip_prefix(' ').unwrap_or(&l).to_owned())
        .collect();
    lines.join("\n").trim().to_owned()
}

/// قيمة `NativeFn` لدالة واحدة. الدالة نفسها تبقى كما هي، بلا خصائص الماكرو.
fn function(f: &mut ItemFn, arabic: &LitStr, doc: &str) -> syn::Result<Tokens> {
    let ident = f.sig.ident.clone();
    let (mut takes, mut given, mut named, mut head) = (vec![], vec![], vec![], vec![]);
    let (mut min, mut max, mut rest) = (0usize, 0usize, false);
    for (i, p) in f.sig.inputs.iter_mut().skip(1).enumerate() {
        let FnArg::Typed(p) = p else {
            return Err(Error::new(p.span(), "دالة عادية بلا self"));
        };
        let (mut name, mut default, mut is_rest) = (None, None, false);
        for a in std::mem::take(&mut p.attrs) {
            if a.path().is_ident("ar") {
                name = Some(a.parse_args::<LitStr>()?);
            } else if a.path().is_ident("default") {
                default = Some(a.parse_args::<Expr>()?);
            } else if a.path().is_ident("rest") {
                is_rest = true;
            } else {
                p.attrs.push(a);
            }
        }
        let name = name.ok_or_else(|| Error::new(p.span(), "ينقص الاسم العربي: #[ar(\"...\")]"))?;
        if !matches!(&*p.pat, Pat::Ident(_)) {
            return Err(Error::new(p.pat.span(), "المعامل اسم واحد"));
        }
        if rest || (default.is_none() && !is_rest && max > min) {
            return Err(Error::new(
                p.span(),
                "الاختياري بعد الإلزامي، و#[rest] في الآخر",
            ));
        }
        let var = format_ident!("arg{i}");
        let ty = &p.ty;
        let shown = name.value();
        if is_rest {
            rest = true;
            head.push(format!("*{shown}"));
            takes.push(quote!(let #var: #ty = ::dad_runtime::bridge::rest(rt, a, #i, #arabic)?;));
        } else if let Some(d) = default {
            max += 1;
            head.push(format!("{shown} = {}", shown_default(&d)));
            let key = normalize_ident(&shown);
            takes.push(quote! {
                let #var: #ty = match ::dad_runtime::bridge::option(rt, a, #i, #key, #arabic)? {
                    Some(v) => v,
                    None => ::std::convert::Into::into(#d),
                };
            });
            named.push(key);
        } else {
            min += 1;
            max += 1;
            head.push(shown);
            takes.push(quote!(let #var: #ty = ::dad_runtime::bridge::take(rt, a, #i, #arabic)?;));
        }
        given.push(var);
    }
    let head = format!("{}({})", arabic.value(), head.join("، "));
    let example = example(doc).unwrap_or_else(|| head.clone());
    let max = if rest {
        quote!(None)
    } else {
        quote!(Some(#max))
    };
    Ok(quote! {
        ::dad_runtime::NativeFn {
            name: #arabic,
            min: #min,
            max: #max,
            named: &[#(#named),*],
            func: |rt, a| {
                #(#takes)*
                let made = #ident(&mut ::dad_runtime::bridge::Cx { rt, a, name: #arabic }, #(#given),*)?;
                Ok(::dad_runtime::bridge::Give::give(made))
            },
            example: #example,
            method: false,
            doc: #doc,
            head: #head,
        }
    })
}

/// القيمة الافتراضية كما يكتبها مستخدم ضاد.
fn shown_default(e: &Expr) -> String {
    match e {
        Expr::Lit(l) => match &l.lit {
            Lit::Str(s) => format!("\"{}\"", s.value()),
            Lit::Bool(b) if b.value => "صح".into(),
            Lit::Bool(_) => "خطأ".into(),
            Lit::Int(n) => eastern(n.base10_digits()),
            Lit::Float(n) => eastern(n.base10_digits()).replace('.', "٫"),
            _ => "...".into(),
        },
        // None تعني عدم.
        _ => "عدم".into(),
    }
}

fn eastern(s: &str) -> String {
    let digit = |c: char| {
        c.to_digit(10)
            .and_then(|d| char::from_u32(0x0660 + d))
            .unwrap_or(c)
    };
    s.chars().map(digit).collect()
}

/// أول سطر «مثال:» في الشرح، بلا ناتجه.
fn example(doc: &str) -> Option<String> {
    let line = doc.lines().find_map(|l| l.trim().strip_prefix("مثال:"))?;
    Some(line.split('←').next().unwrap_or(line).trim().to_owned())
}
