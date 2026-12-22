use dad_macros::dad_module;

#[dad_module("_تاريخ")]
mod module {
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Raise};
    use icu_calendar::cal::hijri::{
        TabularAlgorithm, TabularAlgorithmEpoch, TabularAlgorithmLeapYears,
    };
    use icu_calendar::cal::{Hijri, Iso};
    use icu_calendar::Date;
    use jiff::tz::TimeZone;
    use jiff::{civil, Timestamp};

    fn bad(cx: &Cx, why: String, help: &str) -> Box<Raise> {
        let d = cx.error(ErrorCode::BAD_ARGUMENT, why, "قيمة لا تصلح");
        if help.is_empty() { d } else { d.help(help) }.into()
    }

    fn date(cx: &Cx, y: i64, m: i64, d: i64) -> Eval<civil::Date> {
        let small = |n: i64| i8::try_from(n).unwrap_or(0);
        let year = i16::try_from(y).unwrap_or(-10_000);
        civil::Date::new(year, small(m), small(d)).map_err(|_| {
            let e = |n: i64| dad_span::to_eastern(&n.to_string());
            let help = match (1..=9999).contains(&y) && (1..=12).contains(&m) {
                false => "السنة من ١ إلى ٩٩٩٩، والشهر من ١ إلى ١٢",
                true => "هذا الشهر أيامه أقل",
            };
            bad(cx, format!("لا يوجد تاريخ {}-{}-{}", e(y), e(m), e(d)), help)
        })
    }

    /// يتأكد أن التاريخ موجود، ويرجع رقم اليوم من بداية ١٩٧٠.
    #[dad_function("_أيام")]
    fn days(
        cx: &mut Cx,
        #[ar("السنة")] y: i64,
        #[ar("الشهر")] m: i64,
        #[ar("اليوم")] d: i64,
    ) -> Eval<i64> {
        if !(1..=9999).contains(&y) {
            return Err(date(cx, i64::MAX, m, d)
                .err()
                .unwrap_or_else(|| bad(cx, String::new(), "")));
        }
        let start = civil::date(1970, 1, 1);
        let d = date(cx, y, m, d)?;
        Ok(i64::from(d.duration_since(start).as_hours() as i32 / 24))
    }

    /// السنة والشهر واليوم من رقم اليوم.
    #[dad_function("_من_أيام")]
    fn from_days(cx: &mut Cx, #[ar("الأيام")] n: i64) -> Eval<(i64, i64, i64)> {
        let start = civil::date(1970, 1, 1);
        let span = jiff::SignedDuration::try_from_hours(n.saturating_mul(24));
        let made = span
            .and_then(|s| start.checked_add(s).ok())
            .filter(|d| d.year() > 0);
        match made {
            Some(d) => Ok((d.year().into(), d.month().into(), d.day().into())),
            None => Err(cx
                .error(
                    ErrorCode::NUMBER_RANGE,
                    "الناتج خارج السنوات من ١ إلى ٩٩٩٩",
                    "هنا",
                )
                .into()),
        }
    }

    fn zone(cx: &Cx, name: &Option<String>) -> Eval<TimeZone> {
        let Some(name) = name else {
            return Ok(TimeZone::system());
        };
        TimeZone::get(name).map_err(|_| {
            bad(
                cx,
                format!("المنطقة الزمنية «{name}» غير معروفة"),
                "اكتب اسم بلد عربي مثل \"الأردن\"، أو اسماً عالمياً مثل \"Asia/Amman\" أو \"UTC\"",
            )
        })
    }

    /// يتأكد من المنطقة، ويرجع اسمها. بلا اسم: منطقة الجهاز.
    #[dad_function("_منطقة")]
    fn check_zone(cx: &mut Cx, #[ar("الاسم")] name: Option<String>) -> Eval<String> {
        let z = zone(cx, &name)?;
        Ok(z.iana_name().unwrap_or("UTC").to_owned())
    }

    /// ساعة الجدار في هذه المنطقة: السنة والشهر واليوم والساعة والدقيقة والثانية، وفرقها عن غرينتش بالثواني.
    #[dad_function("_من_لحظة")]
    fn from_instant(
        cx: &mut Cx,
        #[ar("الثواني")] s: f64,
        #[ar("المنطقة")] name: Option<String>,
    ) -> Eval<(i64, i64, i64, i64, i64, i64, i64)> {
        let z = zone(cx, &name)?;
        let at = Timestamp::from_second(s.floor() as i64)
            .map_err(|_| bad(cx, "لحظة خارج السنوات من ١ إلى ٩٩٩٩".into(), ""))?;
        let t = at.to_zoned_datetime(z);
        Ok((
            t.year().into(),
            t.month().into(),
            t.day().into(),
            t.hour().into(),
            t.minute().into(),
            t.second().into(),
            t.offset().seconds().into(),
        ))
    }

    /// الثواني منذ بداية ١٩٧٠ بتوقيت غرينتش. ساعة غير موجودة عند تقديم الساعة تُدفع إلى ما بعدها.
    #[dad_function("_إلى_لحظة")]
    #[allow(clippy::too_many_arguments)]
    fn to_instant(
        cx: &mut Cx,
        #[ar("السنة")] y: i64,
        #[ar("الشهر")] m: i64,
        #[ar("اليوم")] d: i64,
        #[ar("الساعة")] h: i64,
        #[ar("الدقيقة")] min: i64,
        #[ar("الثانية")] s: i64,
        #[ar("المنطقة")] name: Option<String>,
    ) -> Eval<i64> {
        let z = zone(cx, &name)?;
        let small = |n: i64| i8::try_from(n).unwrap_or(-1);
        let time = civil::Time::new(small(h), small(min), small(s), 0).map_err(|_| {
            bad(
                cx,
                "وقت غير موجود".into(),
                "الساعة من ٠ إلى ٢٣، والدقيقة والثانية من ٠ إلى ٥٩",
            )
        })?;
        let at = date(cx, y, m, d)?.to_datetime(time);
        let at = z
            .to_timestamp(at)
            .map_err(|_| bad(cx, "لحظة خارج المدى".into(), ""))?;
        Ok(at.as_second())
    }

    const UMM_AL_QURA: Hijri<icu_calendar::cal::hijri::UmmAlQura> = Hijri::new_umm_al_qura();
    const TABULAR: Hijri<TabularAlgorithm> = Hijri::new_tabular(
        TabularAlgorithmLeapYears::TypeII,
        TabularAlgorithmEpoch::Friday,
    );

    /// التاريخ الهجري لتاريخ ميلادي.
    #[dad_function("_هجري")]
    fn hijri(
        cx: &mut Cx,
        #[ar("السنة")] y: i64,
        #[ar("الشهر")] m: i64,
        #[ar("اليوم")] d: i64,
        #[ar("حسابي")] tabular: bool,
    ) -> Eval<(i64, i64, i64)> {
        let g = date(cx, y, m, d)?;
        let iso = Date::try_new_iso(g.year().into(), g.month() as u8, g.day() as u8)
            .map_err(|_| bad(cx, "تاريخ خارج المدى".into(), ""))?;
        fn parts<A: icu_calendar::AsCalendar>(d: &Date<A>) -> (i64, i64, i64) {
            (
                d.year().extended_year().into(),
                d.month().ordinal.into(),
                d.day_of_month().0.into(),
            )
        }
        Ok(match tabular {
            true => parts(&iso.to_calendar(TABULAR)),
            false => parts(&iso.to_calendar(UMM_AL_QURA)),
        })
    }

    /// التاريخ الميلادي لتاريخ هجري.
    #[dad_function("_من_هجري")]
    fn from_hijri(
        cx: &mut Cx,
        #[ar("السنة")] y: i64,
        #[ar("الشهر")] m: i64,
        #[ar("اليوم")] d: i64,
        #[ar("حسابي")] tabular: bool,
    ) -> Eval<(i64, i64, i64)> {
        let (year, month, day) = (
            i32::try_from(y).unwrap_or(0),
            u8::try_from(m).unwrap_or(0),
            u8::try_from(d).unwrap_or(0),
        );
        let made: Option<Date<Iso>> = if !(1..=9666).contains(&year) {
            None
        } else if tabular {
            let d = Date::try_new_hijri_with_calendar(year, month, day, TABULAR);
            d.ok().map(|d| d.to_calendar(Iso))
        } else {
            let d = Date::try_new_hijri_with_calendar(year, month, day, UMM_AL_QURA);
            d.ok().map(|d| d.to_calendar(Iso))
        };
        let Some(d) = made else {
            let e = |n: i64| dad_span::to_eastern(&n.to_string());
            let message = format!("لا يوجد تاريخ هجري {}-{}-{}", e(y), e(m), e(d));
            return Err(bad(
                cx,
                message,
                "الشهر من ١ إلى ١٢، وأيامه ٢٩ أو ٣٠ حسب السنة",
            ));
        };
        Ok((
            d.year().extended_year().into(),
            d.month().ordinal.into(),
            d.day_of_month().0.into(),
        ))
    }
}

pub use module::MODULE;
