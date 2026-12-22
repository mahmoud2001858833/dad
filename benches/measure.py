#!/usr/bin/env python3
"""يقيس برامج benches بالمفسّر الشجري والآلة الافتراضية وPython، ويتحقق أن مخرجات ضاد واحدة.

    python3 benches/measure.py             يطبع الجدول
    python3 benches/measure.py --write     يكتبه أيضاً بين العلامتين في docs/PERFORMANCE.md
    python3 benches/measure.py --dad مسار  يقيس ملفاً تنفيذياً آخر

الرقم المعروض أقل زمن من عدة مرات، لأن كل ما يزيد عليه ضجيج من الجهاز.
"""
import argparse, math, pathlib, subprocess, sys, time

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
]
EASTERN = str.maketrans("0123456789.", "٠١٢٣٤٥٦٧٨٩٫")


def best(command, times):
    fastest, out = math.inf, ""
    for _ in range(times):
        start = time.perf_counter()
        done = subprocess.run(command, capture_output=True, text=True)
        fastest = min(fastest, time.perf_counter() - start)
        if done.returncode:
            sys.exit(f"فشل {command}:\n{done.stderr}")
        out = done.stdout
    return fastest * 1000, out


def shown(n, digits=0):
    return f"{n:.{digits}f}".translate(EASTERN)


def mean(values):
    """المتوسط الهندسي، وهو المناسب لمتوسط النِّسَب."""
    return math.exp(sum(map(math.log, values)) / len(values))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--dad", default=str(ROOT / "target/release/dad"))
    p.add_argument("--times", type=int, default=5)
    p.add_argument("--write", action="store_true")
    a = p.parse_args()
    rows, faster, versus = [], [], []
    for name, py, what in PROGRAMS:
        source = str(HERE / f"{name}.dad")
        tree, one = best([a.dad, "run", "--interp=tree", source], a.times)
        vm, two = best([a.dad, "run", source], a.times)
        python, _ = best([sys.executable, str(HERE / f"{py}.py")], a.times)
        if one != two:
            sys.exit(f"اختلفت مخرجات {name} بين الطريقتين")
        faster.append(tree / vm)
        versus.append(vm / python)
        rows.append(
            f"| {name} | {what} | {shown(tree)} | {shown(vm)} | {shown(python)} "
            f"| {shown(tree / vm, 1)}× | {shown(vm / python, 1)}× |"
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
