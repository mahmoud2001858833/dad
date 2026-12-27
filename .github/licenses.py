"""يكتب نصوص رخص كل ما يدخل في الأمر dad، ليُرفق بالملف التنفيذي.

    python3 .github/licenses.py aarch64-apple-darwin > THIRD-PARTY.txt

يقرأ النصوص من مصادر الحزم التي نزّلها cargo، ولا يحتاج أداة أخرى. ويفشل إن لم يجد نص رخصة حزمة.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# رخص نصها واحد لكل المؤلفين، وأول ما يُعرف به.
SHARED = {
    "Apache-2.0": "Apache License Version 2.0",
    "MPL-2.0": "Mozilla Public License Version 2.0",
    "BSL-1.0": "Boost Software License - Version 1.0",
}
FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def fallback(package, everything):
    """نص رخصة حزمة نسيت أن ترفقه، أو None."""
    allowed = re.split(r" OR |/", package["license"] or "")
    for name, title in SHARED.items():
        if name in allowed:
            return next((b for b in everything if " ".join(b.split()).startswith(title)), None)
    if "MIT" in allowed:
        # نص MIT واحد، والمتغير فيه أصحاب الحقوق.
        ours = (ROOT / "LICENSE-MIT").read_text("utf-8")
        owners = "، ".join(package["authors"]) or f"أصحاب {package['name']}"
        return re.sub(r"(?m)^Copyright .*$", f"Copyright (c) {owners}", ours, count=1).strip()
    return None


def main():
    target = sys.argv[1]
    # ما يُربط في البرنامج. أدوات البناء والاختبار لا تصل إليه.
    tree = cargo("tree", "--locked", "-p", "dad_cli", "-e", "normal", "--target", target, "--prefix", "none", "-f", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    packages = json.loads(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", target))["packages"]
    everything = [(ROOT / "LICENSE-APACHE").read_text("utf-8").strip()]
    texts, missing, bare = {}, [], []
    for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
        if p["source"] is None or (p["name"], "v" + p["version"]) not in used:
            continue
        folder = Path(p["manifest_path"]).parent
        found = [f for f in sorted(folder.rglob("*")) if f.is_file() and FILE.match(f.name) and f.suffix not in {".rs", ".html", ".py"}]
        named = p.get("license_file") and folder / p["license_file"]
        if named and named.exists() and named not in found:
            found.append(named)
        about = f"{p['name']} {p['version']}، {p['license'] or 'ملف خاص'}، {p['repository'] or 'https://crates.io/crates/' + p['name']}"
        bodies = [f.read_text("utf-8", "replace").strip() for f in found]
        everything += bodies
        if not bodies:
            bare.append((p, about))
        for body in bodies:
            # النص نفسه مرة واحدة، ولو اختلفت أسطره.
            texts.setdefault(" ".join(body.split()), (body, []))[1].append(about)
    for p, about in bare:
        body = fallback(p, everything)
        if body:
            texts.setdefault(" ".join(body.split()), (body, []))[1].append(about)
        else:
            missing.append(about)
    if missing:
        sys.exit("بلا نص رخصة:\n" + "\n".join(missing))
    line = "=" * 80
    print("مكتبات داخل dad، ورخصة كل منها.\nLibraries inside dad, and their licenses.\n")
    for body, users in texts.values():
        print(line, *sorted(set(users)), line, "", body, "", sep="\n")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    main()
