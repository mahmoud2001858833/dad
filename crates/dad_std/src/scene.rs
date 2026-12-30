use dad_macros::dad_module;

/// الصفحة والراسم الذي فيها. ملفان حقيقيان، فيُقرآن ويُفحصان كأي صفحة.
const PAGE: &str = include_str!("scene.html");
const DRAW: &str = include_str!("scene.js");

#[dad_module("_مشهد")]
mod module {
    use dad_runtime::bridge::Cx;
    use dad_runtime::Eval;

    /// صفحة واحدة فيها المشهد وما يرسمه، تعمل بلا شبكة.
    #[dad_function("صفحة")]
    fn page(
        _cx: &mut Cx,
        #[ar("العنوان")] title: String,
        #[ar("البيانات")] scene: String,
    ) -> Eval<String> {
        Ok(super::fill(&title, &scene))
    }
}

/// العنوان والبيانات من المستخدم: لا يخرج نص منهما من مكانه إلى شيفرة الصفحة.
fn fill(title: &str, scene: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;");
    let scene = scene.replace('<', "\\u003c");
    // نملأ من الآخر إلى الأول، فلا يُفهم ما كتبه المستخدم علامةً من علامات القالب.
    let (head, rest) = PAGE.split_once("%SCENE%").unwrap_or((PAGE, ""));
    let head = head.replace("%TITLE%", &title);
    let rest = rest.replace("%DRAW%", DRAW);
    format!("{head}{scene}{rest}")
}

pub use module::MODULE;

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn user_text_stays_in_its_place() {
        let page = fill("<b>\"أ\" %DRAW%", r#"{"label":"</script><script>x"}"#);
        assert!(page.contains("<title>&lt;b>&quot;أ&quot; %DRAW%</title>"));
        assert!(page.contains(r#"{"label":"\u003c/script>\u003cscript>x"}"#));
        assert_eq!(page.matches("<script").count(), 2);
        assert_eq!(page.matches("</script>").count(), 2);
    }
}
