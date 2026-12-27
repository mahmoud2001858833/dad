"""يمتحن نموذجاً على الجهاز (Ollama) بمسائل ai/مسائل، ويصحح حلوله بـ dad grade.

    python3 ai/evaluate.py qwen3.5:4b --tries 3
    python3 ai/evaluate.py --solutions        يفحص المسائل نفسها بحلولها
    python3 ai/evaluate.py النموذج --openai --url http://127.0.0.1:8080    خادم MLX بدل Ollama

لا يرسل شيئاً خارج الجهاز، ولا يحتاج مكتبة. ما يكتبه النموذج يعمل في وضع dad grade المعزول.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASK = "اكتب بلغة البرمجة ضاد. أجب بملف واحد كامل بين ```dad و```، فيه المطلوب فقط، بلا أمثلة استعمال ولا شرح.\n\n"


def tasks():
    """الاسم، والسؤال، والحل، والاختبارات."""
    for path in sorted((ROOT / "ai/مسائل").glob("*.md")):
        text = path.read_text("utf-8")
        solution, tests = re.findall(r"^```dad [^\n]*\n(.*?)^```$", text, re.S | re.M)
        question = text.split("```dad ", 1)[0].split("\n", 1)[1].strip()
        yield path.stem, question, solution, tests


def grade(dad, code, tests):
    """(الدرجة، والقصوى، وما يقال للنموذج إن نقصت)."""
    with tempfile.TemporaryDirectory() as folder:
        files = [Path(folder, "الحل.dad"), Path(folder, "اختبارات.dad")]
        for file, text in zip(files, (code, tests)):
            file.write_text(text, "utf-8")
        check = subprocess.run([dad, "check", files[0]], capture_output=True, encoding="utf-8")
        run = subprocess.run([dad, "grade", "--json", "--time", "5", *files], capture_output=True, encoding="utf-8")
        if run.returncode:
            sys.exit(f"تعذر التصحيح:\n{run.stderr}")
        report = json.loads(run.stdout)
        said = (check.stdout + check.stderr).replace(folder + os.sep, "") if check.returncode else ""
        wrong = [f"{t['title']}: {t['message']}" for t in report["tests"] if t["status"] != "passed"]
        return report["score"], report["max"], (said or "\n".join(wrong))[:2500]


def ask(url, model, messages, limit, openai=False):
    """جواب واحد من خادم على الجهاز: Ollama، أو واجهة OpenAI مثل mlx_lm.server."""
    if openai:
        body = {"model": model, "messages": messages, "stream": False, "temperature": 0, "max_tokens": limit}
        path, read = "/v1/chat/completions", lambda d: d["choices"][0]["message"]["content"]
    else:
        body = {
            "model": model,
            "messages": messages,
            "stream": False,
            "think": False,
            # الناتج نفسه كل مرة، ومكان يسع المرجع.
            "options": {"temperature": 0, "seed": 1, "num_ctx": 16384, "num_predict": limit},
        }
        path, read = "/api/chat", lambda d: d["message"]["content"]
    request = urllib.request.Request(url + path, json.dumps(body).encode(), {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=900) as answer:
        return read(json.load(answer))


def code_in(answer):
    blocks = re.findall(r"```[^\n]*\n(.*?)(?:```|\Z)", answer, re.S)
    return max(blocks, key=len) if blocks else answer


def main():
    p = argparse.ArgumentParser()
    p.add_argument("model", nargs="?")
    p.add_argument("--solutions", action="store_true", help="صحح الحلول المكتوبة بدل نموذج")
    p.add_argument("--no-reference", action="store_true", help="لا تعطه docs/ai/reference.md")
    p.add_argument("--tries", type=int, default=1, help="كم مرة يرى رسالة الخطأ ويعيد")
    p.add_argument("--every", type=int, default=1, help="مسألة من كل كذا، لتجربة سريعة")
    p.add_argument("--limit", type=int, default=1200, help="أطول جواب")
    p.add_argument("--dad", default=str(ROOT / "target/release/dad"))
    p.add_argument("--url", default="http://127.0.0.1:11434")
    p.add_argument("--openai", action="store_true", help="خادم بواجهة OpenAI (mlx_lm.server) بدل Ollama")
    p.add_argument("--out", help="ملف JSON فيه كل جواب")
    o = p.parse_args()
    if not o.solutions and not o.model:
        p.error("اذكر النموذج، أو --solutions")
    reference = "" if o.no_reference else (ROOT / "docs/ai/reference.md").read_text("utf-8")
    done, passed = [], [0] * o.tries
    for name, question, solution, tests in list(tasks())[:: o.every]:
        start = time.time()
        messages = [{"role": "system", "content": reference}] if reference else []
        messages.append({"role": "user", "content": ASK + question})
        answers = []
        for n in range(1 if o.solutions else o.tries):
            answer = solution if o.solutions else ask(o.url, o.model, messages, o.limit, o.openai)
            code = solution if o.solutions else code_in(answer)
            score, full, wrong = grade(o.dad, code, tests)
            answers.append({"code": code, "score": score, "max": full, "said": wrong})
            if score == full:
                for later in range(n, o.tries):
                    passed[later] += 1
                break
            messages += [
                {"role": "assistant", "content": answer},
                {"role": "user", "content": f"فيه خطأ:\n\n{wrong}\n\nأصلحه واكتب الملف كاملاً."},
            ]
        done.append({"task": name, "answers": answers})
        print(f"{'✓' if score == full else '✗'} {name} {score}/{full} ({len(answers)} محاولة، {time.time() - start:.0f} ث)", flush=True)
    count = len(done)
    for n, k in enumerate(passed, 1):
        print(f"نجح حتى المحاولة {n}: {k} من {count} ({100 * k // count}٪)")
    if o.out:
        Path(o.out).write_text(json.dumps(done, ensure_ascii=False, indent=1), "utf-8")
    if o.solutions and passed[0] != count:
        sys.exit(1)


if __name__ == "__main__":
    main()
