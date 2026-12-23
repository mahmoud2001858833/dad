#!/usr/bin/env python3
"""يقيس برامج benches بالمفسّر الشجري والآلة الافتراضية وPython، ويتحقق أن مخرجات ضاد واحدة.

    python3 benches/measure.py             يطبع الجدول
    python3 benches/measure.py --write     يكتبه أيضاً بين العلامتين في docs/PERFORMANCE.md
    python3 benches/measure.py --dad مسار  يقيس ملفاً تنفيذياً آخر
    python3 benches/measure.py --before مسار  يقارن نسخة قديمة من dad بالحالية

الرقم المعروض أقل زمن من عدة مرات، لأن كل ما يزيد عليه ضجيج من الجهاز. ومرات البرامج المقارنة
متداخلة (قديم، جديد، قديم، ...)، فما يبطئ الجهاز دقيقة يصيب الطرفين.
"""
import argparse, math, pathlib, statistics, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
PROGRAMS = [
    ("فيبوناتشي", "fib", "استدعاء الدوال"),
    ("حلقة", "loop", "الحلقات والحساب"),
    ("غربال", "sieve", "القوائم والفهرسة"),
    ("كلمات", "words", "النصوص والقواميس"),
    ("أشجار", "trees", "الكائنات والذاكرة"),
    ("أجرام", "nbody", "العشري والخصائص"),
    ("ترتيب", "sort", "الاستدعاءات المدمجة"),
    ("نصوص", "text", "نص عربي: تطبيع وفهرسة"),
    ("حروف", "letters", "المرور على الحروف وبناء نص"),
    ("تقرير", "report", "قواميس وتجميع وترتيب"),
    ("حسابات", "accounts", "أصناف ووراثة"),
    ("مفاتيح", "callbacks", "دوال تُمرَّر إلى دوال"),
    ("مصفوفات", "matrix", "قوائم داخل قوائم"),
    ("مولدات", "pipeline", "مولدات موصولة"),
    ("عميق", "deep", "تداخل عميق"),
    ("بيانات", "data", "JSON"),
    ("أخطاء", "errors", "رفع والتقاط"),
]
EASTERN = str.maketrans("0123456789.", "٠١٢٣٤٥٦٧٨٩٫")
WESTERN = str.maketrans("٠١٢٣٤٥٦٧٨٩٫", "0123456789.")


def once(command):
    start = time.perf_counter()
    done = subprocess.run(command, capture_output=True, text=True)
    spent = time.perf_counter() - start
    if done.returncode:
        sys.exit(f"فشل {command}:\n{done.stderr}")
    return spent * 1000, done.stdout


def together(commands, times):
    """لكل أمر أزمنته كلها، وناتجه."""
    spent, out = [[] for _ in commands], [""] * len(commands)
    for _ in range(times):
        for i, c in enumerate(commands):
            t, out[i] = once(c)
            spent[i].append(t)
    return spent, out


def shown(n, digits=0):
    return f"{n:.{digits}f}".translate(EASTERN)


def mean(values):
    """المتوسط الهندسي، وهو المناسب لمتوسط النِّسَب."""
    return math.exp(sum(map(math.log, values)) / len(values))


def compare(a):
    """قديم وجديد. والضجيج هو الفرق بين أقل زمن والوسيط."""
    table = ["| البرنامج | قبل (م.ث) | بعد (م.ث) | الفرق |", "|---|---|---|---|"]
    ratios = []
    for name, _, _ in PROGRAMS:
        source = str(HERE / f"{name}.dad")
        (old, new), out = together([[a.before, source], [a.dad, source]], a.times)
        if out[0] != out[1]:
            sys.exit(f"اختلفت مخرجات {name}")
        r = min(new) / min(old)
        ratios.append(r)
        noise = max(statistics.median(t) / min(t) - 1 for t in (old, new)) * 100
        table.append(f"| {name} | {shown(min(old), 1)} | {shown(min(new), 1)} | {change(r)} |")
        print(table[-1], f"  (ضجيج {noise:.0f}%)", flush=True)
    table.append(f"| **المتوسط الهندسي** | | | **{change(mean(ratios))}** |")
    print()
    print("\n".join(table))


def change(r):
    n = (r - 1) * 100
    return f"{'+' if n > 0 else '−'}{shown(abs(n), 1)}٪"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--dad", default=str(ROOT / "target/release/dad"))
    p.add_argument("--before")
    p.add_argument("--times", type=int, default=5)
    p.add_argument("--write", action="store_true")
    a = p.parse_args()
    if a.before:
        return compare(a)
    rows, faster, versus = [], [], []
    for name, py, what in PROGRAMS:
        source = str(HERE / f"{name}.dad")
        commands = [[a.dad, source], [sys.executable, str(HERE / f"{py}.py")]]
        # المولدات ليست من نواة اللغة التي ينفذها الشجري.
        core = name != "مولدات"
        if core:
            commands.append([a.dad, "run", "--interp=tree", source])
        spent, out = together(commands, a.times)
        plain = [t.translate(WESTERN).strip().replace("True", "صح") for t in out]
        if len(set(plain)) != 1:
            sys.exit(f"اختلفت مخرجات {name}: {plain}")
        vm, python = min(spent[0]), min(spent[1])
        tree = min(spent[2]) if core else None
        if core:
            faster.append(tree / vm)
        versus.append(vm / python)
        rows.append(
            f"| {name} | {what} | {shown(tree) if core else '—'} | {shown(vm)} | {shown(python)} "
            f"| {shown(tree / vm, 1) + '×' if core else '—'} | {shown(vm / python, 1)}× |"
        )
    table = "\n".join(
        [
            "| البرنامج | يقيس | الشجري (م.ث) | الآلة (م.ث) | Python (م.ث) | الآلة أسرع من الشجري | زمن الآلة إلى Python |",
            "|---|---|---|---|---|---|---|",
            *rows,
            f"| **المتوسط الهندسي** | | | | | **{shown(mean(faster), 1)}×** | **{shown(mean(versus), 1)}×** |",
        ]
    )
    print(table)
    if a.write:
        path = ROOT / "docs/PERFORMANCE.md"
        text = path.read_text()
        begin, end = "<!-- الجدول -->\n", "<!-- نهاية الجدول -->"
        head, rest = text.split(begin)
        path.write_text(head + begin + table + "\n" + end + rest.split(end)[1])


main()
