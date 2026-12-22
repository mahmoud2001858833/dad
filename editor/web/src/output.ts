// رسالة الخطأ مرسومة للطرفية: سطر الشيفرة وتحته ^^^^ في مكانه. الخط العربي هنا حروفه مختلفة العرض،
// فلا تقع العلامة في مكانها. لهذا نفهم الرسالة ونعرضها أجزاء، ومكانها زر يذهب إلى السطر.

export interface Part {
  kind: "title" | "place" | "code" | "label" | "help" | "text";
  text: string;
  line?: number;
  column?: number;
}

const western = (s: string) => Number(s.replace(/[٠-٩]/g, (d) => String("٠١٢٣٤٥٦٧٨٩".indexOf(d))));

export function parts(error: string): Part[] {
  const out: Part[] = [];
  for (const line of error.split("\n")) {
    let m: RegExpExecArray | null;
    if ((m = /^\s*┌─ (.*)، السطر ([٠-٩\d]+)، العمود ([٠-٩\d]+)/.exec(line))) {
      out.push({ kind: "place", text: `${m[1]}، السطر ${m[2]}`, line: western(m[2]), column: western(m[3]) });
    } else if ((m = /^\s*([٠-٩\d]*)\s*│\s?(.*)$/.exec(line))) {
      const label = /^\s*(?:│\s*)*[\^─\-╰└]+\s*(.*)$/.exec(m[2]);
      if (m[1]) out.push({ kind: "code", text: m[2] });
      else if (label?.[1]) out.push({ kind: "label", text: label[1] });
    } else if ((m = /^\s+= (.*)$/.exec(line))) {
      out.push({ kind: "help", text: m[1] });
    } else if (/^(خطأ|تحذير|نصيحة|عطل)[^\n]*\[[ضق][٠-٩]+\]/.test(line)) {
      out.push({ kind: "title", text: line });
    } else if (line.trim()) {
      out.push({ kind: "text", text: line });
    }
  }
  return out;
}

/** يضيف إلى اللوحة، ويبقيها عند آخرها إن كان المستخدم هناك. */
export class Output {
  private size = 0;
  /** المتصفح يتجمد مع نص هائل، فنحذف من أوله. */
  private static MOST = 400_000;

  constructor(
    readonly box: HTMLElement,
    private go: (line: number, column: number) => void,
  ) {}

  clear() {
    this.box.replaceChildren();
    this.size = 0;
  }

  add(text: string, kind: "out" | "typed" | "note" = "out") {
    this.put(() => {
      const last = this.box.lastElementChild;
      if (kind === "out" && last?.className === "out" && (last.textContent?.length ?? 0) < 8000) {
        last.append(text);
        return;
      }
      const el = document.createElement("span");
      el.className = kind;
      el.textContent = text;
      this.box.append(el);
    }, text.length);
  }

  error(text: string) {
    this.put(() => {
      const el = document.createElement("div");
      el.className = "error";
      for (const p of parts(text)) {
        const go = p.kind === "place";
        const part = document.createElement(go ? "button" : "div");
        part.className = p.kind;
        part.textContent = p.text;
        part.dir = "auto";
        if (go) part.addEventListener("click", () => this.go(p.line!, p.column!));
        el.append(part);
      }
      this.box.append(el);
    }, text.length);
  }

  private put(f: () => void, length: number) {
    const near = this.box.scrollHeight - this.box.scrollTop - this.box.clientHeight < 40;
    f();
    this.size += length;
    while (this.size > Output.MOST && this.box.childElementCount > 1) {
      this.size -= this.box.firstElementChild!.textContent?.length ?? 0;
      this.box.firstElementChild!.remove();
    }
    if (near) this.box.scrollTop = this.box.scrollHeight;
  }
}
