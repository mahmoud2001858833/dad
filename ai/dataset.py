"""يصنع مجموعة تدريب من شيفرة هذا المستودع وحدها: target/ai/train.jsonl و valid.jsonl.

    python3 ai/dataset.py

كل جواب فيه برنامج كامل يمر من dad check، وكل رسالة خطأ وكل ناتج من ضاد نفسها أو من صفحة مجرَّبة.
ما يشبه مسائل ai/مسائل يُحذف، وإلا امتحنّا النموذج بما حفظه.
"""

import argparse
import collections
import concurrent.futures
import hashlib
import json
import os
import random
import re
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BLOCK = re.compile(r"^```(\w+)([^\n]*)\n(.*?)^```$", re.S | re.M)
DEFINED = re.compile(r"^\s*(?:غير_متزامن )?(?:دالة|صنف) ([\w]+)", re.M)

# ما يخطئ فيه من يعرف لغة أخرى. الأولى تُستبدل مرة واحدة، فيبقى خطأ واحد يُصلح.
MISTAKES = [
    (r"^( *)انتهى\n", ""),
    (r"\bمتغير (\w+ = )", r"\1"),
    (r"^( *(?:إذا|لكل|طالما|دالة|صنف) [^\n]*)\n", r"\1:\n"),
    (r"\bوإلا إذا\b", "elif"),
    (r"\bاطبع\(", "print("),
    (r"\bطول\(", "len("),
    (r"\bمدى\(", "range("),
    (r"\bأرجع\b", "return"),
    (r"\bإذا\b", "لو"),
    (r"\bطالما\b", "بينما"),
    (r"\bصح\b", "True"),
    (r"\bعدم\b", "None"),
    (r" == ", " = "),
    (r" ليس في ", " not in "),
    (r'"([^"{}\n]*)"', r"'\1'"),
    (r"\)\n", "\n"),
    (r"\+= ", "++ "),
    (r"\bالتقط (\w+)", "التقط"),
]


def plain(name):
    return re.sub("[أإآ]", "ا", re.sub("[\u064b-\u065f\u0640]", "", name))


def names(code):
    return {plain(n) for n in DEFINED.findall(code)}


def documents():
    """(المصدر، والسؤال، والشيفرة، والناتج أو None)."""
    for page in sorted([*(ROOT / "docs/book").glob("*.md"), *(ROOT / "docs/guides").glob("*.md")]):
        text, heading, last, pending = page.read_text("utf-8"), "", 0, None
        for m in BLOCK.finditer(text):
            between = text[last : m.start()]
            last = m.end()
            if m[1] == "output" and pending and not between.strip():
                yield (*pending, m[3])
                pending = None
                continue
            if pending:
                yield (*pending, None)
                pending = None
            for h in re.findall(r"^#+ (.*)$", between, re.M):
                heading = re.sub(r"^[٠-٩]+\. ", "", h)
            if m[1] != "dad" or re.search("خطأ|نصيحة|أمر=|إدخال=|بايثون|ملف=", m[2]):
                continue
            said = re.split(r"^#+ .*$", between, flags=re.M)[-1].strip()
            said = re.sub(r"\]\([^)]*\)", "]", said).replace("[", "").replace("]", "")
            said = said.split("\n\n")[-1] if "|" not in said else ""
            pending = (str(page.relative_to(ROOT)), f"{heading}. {said}".strip(), m[3])
        if pending:
            yield (*pending, None)


def functions():
    """كل دالة مشروحة في المكتبة لا تحتاج غيرها."""
    for file in sorted((ROOT / "std").glob("[!_]*.dad")):
        text = file.read_text("utf-8")
        for m in re.finditer(r"((?:^## .*\n)+)^(دالة (\w+)\(.*\n(?:.*\n)*?^انتهى\n)", text, re.M):
            said = " ".join(line[3:] for line in m[1].splitlines())
            if m[2].count("\n") <= 40:
                yield str(file.relative_to(ROOT)), f"اكتب دالة `{m[2].splitlines()[0][5:]}`. {said}", m[2]


def programs():
    for file in sorted([*(ROOT / "examples").glob("*.dad"), *(ROOT / "examples/stdlib").glob("*.dad")]):
        text = file.read_text("utf-8")
        said = re.match(r"(?:#+ .*\n)+", text)
        what = " ".join(x.lstrip("# ") for x in said[0].splitlines()) if said else file.stem.replace("_", " ")
        yield str(file.relative_to(ROOT)), f"اكتب برنامجاً: {what}", text


def golden():
    """برامج الاختبارات، وناتج كل منها مكتوب بجانبها."""
    for file in sorted((ROOT / "tests").glob("**/run/*.dad")):
        out = file.with_suffix(".out")
        if out.exists() and not file.with_suffix(".in").exists():
            yield str(file.relative_to(ROOT)), file.read_text("utf-8"), out.read_text("utf-8")


def errors():
    for page in sorted((ROOT / "docs/errors").glob("*.md")):
        blocks = [m[3] for m in BLOCK.finditer(page.read_text("utf-8")) if m[1] == "dad"]
        if len(blocks) >= 2:
            yield str(page.relative_to(ROOT)), blocks[0], blocks[1]


def library():
    """سطور «## مثال» في المكتبة: استعمال حقيقي لأسماء حقيقية، وهو ما يخطئ فيه النموذج."""
    for file in sorted((ROOT / "std").glob("[!_]*.dad")):
        module = file.stem
        for m in re.finditer(r"^## مثال: (.+?)(?: ← .+)?$", file.read_text("utf-8"), re.M):
            expression = m[1].strip()
            if expression.startswith(module + ".") and "\n" not in expression:
                yield str(file.relative_to(ROOT)), module, expression


def exports():
    """ما تصدّره كل وحدة، ليتعلّم سطر الاستيراد بأسماء لا يخترعها."""
    for file in sorted((ROOT / "std").glob("[!_]*.dad")):
        # الاسم كله حتى القوس أو المسافة: الشدة والهمزة جزء منه، ولا تلتقطها \w
        found = re.findall(r"^(?:دالة|صنف|ثابت) ([^\s_(][^\s(=]*)", file.read_text("utf-8"), re.M)
        if found:
            yield str(file.relative_to(ROOT)), file.stem, sorted(set(found))


# أنواع مضمّنة يحسبها النموذج وحدات، فيكتب «استورد قائمة». رآها المقياس حياً.
NOT_MODULES = ["قائمة", "نص", "صحيح", "عشري", "قاموس", "مجموعة", "منطقي", "مصفوفة"]


def catalogue():
    """أين يسكن كل اسم في المكتبة. منه تُصنع أخطاء الوحدات، وهي أكثر ما يخطئ فيه النموذج."""
    where = {}
    for _, module, found in exports():
        for name in found:
            where.setdefault(name, set()).add(module)
    return where


def confused(source, code, where, count):
    """نسخ في كل منها خطأ وحدة واحد: اسم من وحدة أخرى، أو استيراد ناقص، أو نوع كأنه وحدة.

    المقياس قال إن [ض٠٦٠٤] أكثر أخطاء النموذج المدرَّب، فهذه الأخطاء هي عين ما يقع فيه.
    """
    pick = random.Random("وحدات" + source + code)
    made = []
    for m in re.finditer(r"^من (\S+) استورد ([^\n#]+)$", code, re.M):
        module, line = m[1], m[2].strip()
        elsewhere = sorted(n for n, mods in where.items() if module not in mods)
        picked = [n.strip() for n in line.split("،") if n.strip()]
        if elsewhere and picked:
            # اسم حقيقي، لكنه ساكن في وحدة أخرى: [ض٠٦٠٤]
            stand_in = pick.choice(elsewhere)
            swapped = line.replace(pick.choice(picked), stand_in, 1)
            made.append(code[: m.start()] + f"من {module} استورد {swapped}" + code[m.end() :])
        # السطر كله محذوف، والجسم يستعمل الاسم: [ض٠٣٠١]، ورسالته تقول أين الاسم
        rest = code[: m.start()] + code[m.end() + 1 :]
        if rest.strip():
            made.append(rest)
    for m in re.finditer(r"^استورد \S+$", code, re.M):
        # نوع مضمّن في موضع الوحدة: [ض٠٦٠١]، وهو الخطأ الذي وقع فيه النموذج أمامنا
        made.append(code[: m.start()] + f"استورد {pick.choice(NOT_MODULES)}" + code[m.end() :])
    pick.shuffle(made)
    return made[:count]


class Dad:
    def __init__(self, program):
        self.program = program

    def run(self, command, code):
        """(نجح؟، وما قاله)، والملف اسمه «برنامج.dad»."""
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, "برنامج.dad").write_text(code, "utf-8")
            r = subprocess.run(
                [self.program, *command, "برنامج.dad"],
                cwd=folder, capture_output=True, encoding="utf-8", stdin=subprocess.DEVNULL,
                env={"PATH": os.environ["PATH"], "NO_COLOR": "1"},
            )
            return r.returncode == 0, r.stdout + r.stderr

    def check(self, code):
        return self.run(["check"], code)


def sample(source, kind, question, answer):
    return {
        "source": source,
        "kind": kind,
        "messages": [{"role": "user", "content": question}, {"role": "assistant", "content": answer}],
    }


def fenced(code):
    return f"```dad\n{code}```"


def repair(dad, source, wrong, right, runs=False):
    good, said = dad.check(wrong)
    if good and runs:
        good, said = dad.run(["run", "--sandbox", "--max-time", "5"], wrong)
    if good or len(said) > 3000:
        return None
    question = f"هذا البرنامج بلغة ضاد فيه خطأ:\n\n{fenced(wrong)}\n\n```text\n{said.strip()}\n```\n\nأصلحه."
    return sample(source, "إصلاح", question, fenced(right))


def broken(source, code, count):
    """نسخ من الشيفرة في كل منها خطأ واحد. الاختيار ثابت لا يتغير بين تشغيل وآخر."""
    pick = random.Random(source + code)
    options = [(p, r) for p, r in MISTAKES if re.search(p, code, re.M)]
    for pattern, new in pick.sample(options, min(count, len(options))):
        places = list(re.finditer(pattern, code, re.M))
        m = pick.choice(places)
        yield code[: m.start()] + m.expand(new) + code[m.end() :]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--dad", default=str(ROOT / "target/release/dad"))
    p.add_argument("--out", default=str(ROOT / "target/ai"))
    p.add_argument("--repairs", type=int, default=4, help="أخطاء مصنوعة لكل برنامج")
    p.add_argument("--modules", type=int, default=3, help="أخطاء وحدات مصنوعة لكل برنامج")
    o = p.parse_args()
    dad = Dad(o.dad)
    held = set()
    for task in (ROOT / "ai/مسائل").glob("*.md"):
        held |= {n for n in names(BLOCK.search(task.read_text("utf-8"))[3]) if not n.startswith("_")}
    held -= {"بناء", "نص", "طول"}

    sources, samples, jobs = [], [], []
    for source, question, code, output in documents():
        sources.append((source, code))
        samples.append((code, sample(source, "كتابة", f"اكتب مثالاً بلغة ضاد. {question}", fenced(code))))
        if output is not None and len(output) < 800:
            asked = f"ماذا يطبع هذا البرنامج بلغة ضاد؟\n\n{fenced(code)}"
            samples.append((code, sample(source, "ناتج", asked, f"```text\n{output}```")))
    for source, question, code in [*functions(), *programs()]:
        sources.append((source, code))
        asked = question if "ضاد" in question else question.replace("اكتب ", "اكتب بلغة ضاد ", 1)
        samples.append((code, sample(source, "كتابة", asked, fenced(code))))

    for source, module, expression in library():
        code = f"استورد {module}\nاطبع({expression})\n"
        sources.append((source, code))
        asked = f"اكتب برنامجاً بلغة ضاد يطبع نتيجة `{expression}`."
        samples.append((code, sample(source, "كتابة", asked, fenced(code))))

    for source, module, found in exports():
        line = "، ".join(found)
        code = f"من {module} استورد {line}\n"
        sources.append((source, code))
        asked = f"اكتب سطر استيراد بلغة ضاد يجلب من وحدة `{module}` الأسماء: {line}."
        samples.append((code, sample(source, "كتابة", asked, fenced(code))))
        for name in found:
            one = f"من {module} استورد {name}\n"
            sources.append((source, one))
            asked = f"من أي وحدة يُستورد `{name}` في ضاد؟ اكتب سطر الاستيراد."
            samples.append((one, sample(source, "كتابة", asked, fenced(one))))

    for source, code, output in golden():
        sources.append((source, code))
        if code.count("\n") <= 40 and len(output) < 800:
            asked = f"ماذا يطبع هذا البرنامج بلغة ضاد؟\n\n{fenced(code)}"
            samples.append((code, sample(source, "ناتج", asked, f"```text\n{output}```")))

    skipped = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        codes = sorted({c for c, _ in samples})
        good = {c for c, ok in zip(codes, pool.map(lambda c: dad.check(c)[0], codes)) if ok}
        clean = {c for c in good if not names(c) & held}
        skipped["لا يعمل وحده"] = len(codes) - len(good)
        skipped["يشبه مسألة امتحان"] = len(good) - len(clean)
        where = catalogue()
        for source, code in sources:
            if code in clean and code.count("\n") <= 60:
                jobs += [(source, wrong, code, False) for wrong in broken(source, code, o.repairs)]
                jobs += [(source, wrong, code, False) for wrong in confused(source, code, where, o.modules)]
        jobs += [(s, w, r, True) for s, w, r in errors() if not names(w + r) & held]
        fixed = [x for x in pool.map(lambda j: repair(dad, *j), jobs) if x]
        skipped["خطأ مصنوع لا يوقف البرنامج"] = len(jobs) - len(fixed)
        ends = {x["messages"][1]["content"][7:-3] for x in fixed}
        bad = {c for c in ends - clean if not dad.check(c)[0]}
    every = [x for c, x in samples if c in clean]
    every += [x for x in fixed if x["messages"][1]["content"][7:-3] not in bad]

    # الصفحة كلها في جهة واحدة، فلا يُقاس النموذج على إصلاح برنامج تدرب عليه.
    files, seen = {"train": [], "valid": []}, set()
    for x in every:
        key = json.dumps(x["messages"], ensure_ascii=False)
        if key not in seen:
            seen.add(key)
            side = "valid" if hashlib.sha256(x["source"].encode()).digest()[0] < 20 else "train"
            files[side].append(x)
    out = Path(o.out)
    out.mkdir(parents=True, exist_ok=True)
    for side, rows in files.items():
        random.Random(1).shuffle(rows)
        text = "".join(json.dumps(x, ensure_ascii=False) + "\n" for x in rows)
        (out / f"{side}.jsonl").write_text(text, "utf-8")
        kinds = collections.Counter(x["kind"] for x in rows)
        print(f"{side}: {len(rows)} {dict(kinds)}، {len(text.encode()) // 1024} كيلوبايت")
    print("تُرك:", dict(skipped))


if __name__ == "__main__":
    main()
