// ما يرسله خادم ضاد من Markdown: فقرات، وشيفرة، وقوائم. نبني عناصر ولا نكتب HTML، فلا يُحقن شيء.
export function markdown(text: string): HTMLElement {
  const out = document.createElement("div");
  out.className = "cm-dad-doc";
  const parts = text.split(/^```[a-z]*\n([\s\S]*?)^```$/m);
  parts.forEach((part, i) => {
    if (i % 2) {
      const pre = document.createElement("pre");
      pre.textContent = part.trimEnd();
      out.append(pre);
      return;
    }
    for (const block of part.split(/\n{2,}|^---$/m)) {
      if (!block.trim()) continue;
      const p = document.createElement("p");
      inline(p, block.trim());
      out.append(p);
    }
  });
  return out;
}

function inline(to: HTMLElement, text: string) {
  for (const piece of text.split(/(`[^`]+`|\*\*[^*]+\*\*)/)) {
    if (piece.startsWith("`") && piece.length > 2) {
      const code = document.createElement("code");
      code.textContent = piece.slice(1, -1);
      to.append(code);
    } else if (piece.startsWith("**") && piece.length > 4) {
      const strong = document.createElement("strong");
      strong.textContent = piece.slice(2, -2);
      to.append(strong);
    } else {
      to.append(piece);
    }
  }
}
