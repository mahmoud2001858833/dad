//! المجسمات المصمتة: جمع وطرح وتقاطع، وبناء من رسوم، وفحص، وملفات للطابعة.
//! الواجهة التي يراها المستخدم في `std/مجسمات.dad` وما يبنى عليها.

mod boolean;
mod build;
mod check;
mod files;
mod mesh;
mod polygon;
mod simplify;
#[cfg(test)]
mod tests;

use dad_macros::dad_module;

#[dad_module("_مجسم")]
mod module {
    use super::boolean::{combine, sum, Op};
    use super::mesh::{Broken, Solid, MOST, P2, P3};
    use super::{build, check, files};
    use dad_runtime::bridge::{Cx, Raw};
    use dad_runtime::{Eval, Gc, Handle, Value};
    use dad_span::eastern;
    use std::rc::Rc;

    type H = Gc<Handle>;

    fn get(cx: &Cx, h: H) -> Eval<Rc<Solid>> {
        cx.handle(h, "هذا ليس مجسماً", |s: &mut Rc<Solid>| {
            s.clone()
        })
    }

    fn give(cx: &mut Cx, s: Solid) -> Eval<Value> {
        if s.faces() > MOST {
            let m = format!(
                "في المجسم {} وجه، والأقصى {}. قلل التفصيل",
                eastern(s.faces()),
                eastern(MOST)
            );
            return Err(cx.invalid(0, m, "أكبر من المسموح").into());
        }
        // المقبض صغير وما يحمله كبير، فنخبر الجامع بحجمه.
        cx.rt.heap.charge(s.points.len() * 24 + s.from.len() * 8);
        Ok(Handle::holding("مجسم", Rc::new(s)))
    }

    fn sound(cx: &mut Cx, made: Result<Solid, Broken>) -> Eval<Value> {
        match made {
            Ok(s) => give(cx, s),
            Err(b) => {
                let m = match b {
                    Broken::Open(n) => {
                        format!(
                            "السطح ليس مغلقاً. عدد الأضلاع التي ينقصها وجه من الجهة الأخرى: {}",
                            eastern(n)
                        )
                    }
                    Broken::Missing(v) => format!("لا رأس رقمه {}", eastern(v)),
                };
                Err(cx.invalid(0, m, "هنا").into())
            }
        }
    }

    fn triples(all: &[f64]) -> Vec<P3> {
        all.as_chunks::<3>().0.to_vec()
    }

    fn rings(all: Vec<Vec<f64>>) -> Vec<Vec<P2>> {
        let pairs = |r: Vec<f64>| r.as_chunks::<2>().0.to_vec();
        build::oriented(all.into_iter().map(pairs).collect())
    }

    fn flat(rings: Vec<Vec<P2>>) -> Vec<Vec<f64>> {
        rings.into_iter().map(|r| r.concat()).collect()
    }

    /// مجسم من رؤوس متتابعة ومثلثات بأرقامها.
    #[dad_function("_من_أوجه")]
    fn of(
        cx: &mut Cx,
        #[ar("الرؤوس")] points: Vec<f64>,
        #[ar("الأوجه")] faces: Vec<i64>,
    ) -> Eval<Value> {
        let mut all = vec![];
        for f in faces.as_chunks::<3>().0 {
            all.push([f[0], f[1], f[2]].map(|v| u32::try_from(v).unwrap_or(u32::MAX)));
        }
        let made = Solid::of(triples(&points), &all);
        sound(cx, made)
    }

    /// (الرؤوس متتابعة، والأوجه بأرقامها)
    #[dad_function("_أعداد")]
    fn numbers(cx: &mut Cx, #[ar("المجسم")] s: H) -> Eval<(Vec<f64>, Vec<i64>)> {
        let s = get(cx, s)?;
        Ok((
            s.points.concat(),
            s.from.iter().map(|v| *v as i64).collect(),
        ))
    }

    /// الرؤوس والأوجه للعرض: الرأس عند حافة حادة مكرر، فلا يمتد التظليل الأملس من وجه إلى وجه.
    #[dad_function("_للعرض")]
    fn shown(cx: &mut Cx, #[ar("المجسم")] s: H) -> Eval<(Vec<f64>, Vec<i64>)> {
        let (points, faces) = get(cx, s)?.creased(30.0);
        Ok((points.concat(), faces.into_iter().map(i64::from).collect()))
    }

    fn several(cx: &Cx, all: Vec<H>) -> Eval<Vec<Solid>> {
        all.into_iter()
            .map(|h| Ok((*get(cx, h)?).clone()))
            .collect()
    }

    /// مجموع المجسمات كلها.
    #[dad_function("_اجمع")]
    fn add(cx: &mut Cx, #[ar("المجسمات")] all: Vec<H>) -> Eval<Value> {
        let all = several(cx, all)?;
        give(cx, sum(all))
    }

    /// الأول بلا ما في الباقي.
    #[dad_function("_اطرح")]
    fn cut(
        cx: &mut Cx, #[ar("المجسم")] s: H, #[ar("المحذوف")] all: Vec<H>
    ) -> Eval<Value> {
        let (s, all) = (get(cx, s)?, several(cx, all)?);
        give(cx, combine(&s, &sum(all), Op::Cut))
    }

    /// ما يشترك فيه الاثنان.
    #[dad_function("_تقاطع")]
    fn both(cx: &mut Cx, #[ar("الأول")] a: H, #[ar("الثاني")] b: H) -> Eval<Value> {
        let (a, b) = (get(cx, a)?, get(cx, b)?);
        give(cx, combine(&a, &b, Op::Both))
    }

    /// مجسمات متجاورة في مجسم واحد، بلا دمج. لما لا يتلامس.
    #[dad_function("_جاور")]
    fn beside(cx: &mut Cx, #[ar("المجسمات")] all: Vec<H>) -> Eval<Value> {
        let all = several(cx, all)?;
        give(cx, Solid::beside(&all.iter().collect::<Vec<_>>()))
    }

    /// كل قطعة منفصلة وحدها.
    #[dad_function("_افصل")]
    fn split(cx: &mut Cx, #[ar("المجسم")] s: H) -> Eval<Vec<Value>> {
        let all = get(cx, s)?.split();
        all.into_iter().map(|s| give(cx, s)).collect()
    }

    /// يحرّك الرؤوس بمصفوفة من ثلاثة صفوف في كل منها أربعة أعداد.
    #[dad_function("_حول")]
    fn moved(
        cx: &mut Cx, #[ar("المجسم")] s: H, #[ar("المصفوفة")] m: Vec<f64>
    ) -> Eval<Value> {
        let Ok(m) = <[f64; 12]>::try_from(m) else {
            return Err(cx.invalid(1, "المصفوفة اثنا عشر عدداً", "هنا").into());
        };
        let s = get(cx, s)?.moved(&m);
        give(cx, s)
    }

    /// يرفع رسماً مسطحاً. كل حلقة أعداد متتابعة: س، ص، س، ص.
    #[dad_function("_ابثق")]
    fn extrude(
        cx: &mut Cx,
        #[ar("الحلقات")] all: Vec<Vec<f64>>,
        #[ar("الارتفاع")] height: f64,
        #[ar("اللف")] turn: f64,
        #[ar("تحجيم_س")] x: f64,
        #[ar("تحجيم_ص")] y: f64,
        #[ar("الطبقات")] steps: i64,
    ) -> Eval<Value> {
        let steps = steps.clamp(1, 10_000) as usize;
        let s = build::extrude(&rings(all), height, turn, [x, y], steps);
        give(cx, s)
    }

    /// يدير رسماً حول المحور ع.
    #[dad_function("_اخرط")]
    fn revolve(
        cx: &mut Cx,
        #[ar("الحلقات")] all: Vec<Vec<f64>>,
        #[ar("الزاوية")] angle: f64,
        #[ar("التفصيل")] steps: i64,
    ) -> Eval<Value> {
        let made = build::revolve(&rings(all), angle, steps.clamp(3, 10_000) as usize);
        sound(cx, made)
    }

    /// سطح يمر على مقاطع، كل مقطع أعداد متتابعة: س، ص، ع.
    #[dad_function("_اجلد")]
    fn skin(
        cx: &mut Cx,
        #[ar("المقاطع")] all: Vec<Vec<f64>>,
        #[ar("مغلق")] closed: bool,
    ) -> Eval<Value> {
        let all: Vec<_> = all.iter().map(|r| triples(r)).collect();
        let made = build::skin(&all, closed);
        sound(cx, made)
    }

    /// أصغر محدب يحوي النقاط، أو عدم إن كانت كلها في مستوى واحد.
    #[dad_function("_غلف")]
    fn hull(cx: &mut Cx, #[ar("النقاط")] points: Vec<f64>) -> Eval<Option<Value>> {
        match build::hull(&triples(&points)) {
            Some(s) => give(cx, s).map(Some),
            None => Ok(None),
        }
    }

    /// حلقات المقطع الأفقي عند ارتفاع.
    #[dad_function("_مقطع")]
    fn section(cx: &mut Cx, #[ar("المجسم")] s: H, #[ar("ع")] z: f64) -> Eval<Vec<Vec<f64>>> {
        Ok(flat(build::section(&*get(cx, s)?, z)))
    }

    /// حلقات الرسم بعد توحيد اتجاهها وحذف ما لا مساحة له.
    #[dad_function("_رتب")]
    fn oriented(_cx: &mut Cx, #[ar("الحلقات")] all: Vec<Vec<f64>>) -> Eval<Vec<Vec<f64>>> {
        Ok(flat(rings(all)))
    }

    /// (الحجم، المساحة، عدد الأوجه، عدد القطع، أدنى س ص ع وأعلاها)
    #[dad_function("_قياس")]
    fn measure(
        cx: &mut Cx, #[ar("المجسم")] s: H
    ) -> Eval<(f64, f64, usize, usize, Vec<f64>)> {
        let s = get(cx, s)?;
        let span = s.span();
        let edges = if s.is_empty() {
            vec![]
        } else {
            [span.low, span.high].concat()
        };
        Ok((s.volume(), s.area(), s.faces(), s.pieces().1, edges))
    }

    /// مساحة ما يحتاج دعامة، ومساحة ما على اللوح، وأرفع جدار، ومكانه، وأماكن تبدأ في الهواء.
    type Checked = (f64, f64, Option<f64>, Vec<f64>, Vec<Vec<f64>>);

    /// ما تسأل عنه الطابعة، بترتيب `Checked`.
    #[dad_function("_افحص")]
    fn inspect(
        cx: &mut Cx, #[ar("المجسم")] s: H, #[ar("الزاوية")] angle: f64
    ) -> Eval<Checked> {
        let s = get(cx, s)?;
        let (hanging, resting) = check::overhang(&s, angle);
        let thin = check::thinnest(&s);
        Ok((
            hanging,
            resting,
            thin.map(|t| t.0),
            thin.map_or(vec![], |t| t.1.to_vec()),
            check::floating(&s).iter().map(|p| p.to_vec()).collect(),
        ))
    }

    /// ملف STL ثنائي.
    #[dad_function("_إلى_stl")]
    fn to_stl(cx: &mut Cx, #[ar("المجسم")] s: H) -> Eval<Raw> {
        Ok(Raw(files::stl(&*get(cx, s)?)))
    }

    /// مجسم من ملف STL.
    #[dad_function("_من_stl")]
    fn from_stl(cx: &mut Cx, #[ar("البيانات")] bytes: Raw) -> Eval<Value> {
        let Some((points, faces)) = files::read_stl(&bytes.0) else {
            return Err(cx
                .invalid(0, "هذا ليس ملف STL سليماً، ولا تُقرأ إلا ملفات ‎.stl", "هنا")
                .into());
        };
        let made = Solid::of(points, &faces);
        sound(cx, made)
    }

    /// ملف 3MF فيه قطعة أو أكثر، ولكل منها اسم ولون.
    #[dad_function("_إلى_3mf")]
    fn to_3mf(
        cx: &mut Cx,
        #[ar("العنوان")] title: String,
        #[ar("المجسمات")] all: Vec<H>,
        #[ar("الأسماء")] names: Vec<String>,
        #[ar("الألوان")] colors: Vec<String>,
    ) -> Eval<Raw> {
        let solids = several(cx, all)?;
        let parts: Vec<_> = solids
            .iter()
            .zip(names.iter().zip(&colors))
            .map(|(solid, (name, color))| files::Part { name, color, solid })
            .collect();
        match files::threemf(&title, &parts) {
            Ok(b) => Ok(Raw(b)),
            Err(_) => Err(cx.invalid(1, "لم أستطع كتابة ملف 3MF", "هنا").into()),
        }
    }
}

pub use module::MODULE;
