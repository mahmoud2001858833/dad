// حين يقف المؤشر على كلمة من كلمات الكتلة، نميّز أخواتها: «إذا» و«وإلا» و«انتهى».
import { syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap } from "@codemirror/view";
import { blockWords } from "./lang";

const mark = Decoration.mark({ class: "cm-dad-pair" });

/** كلمات الكتلة التي يلمس المؤشر واحدة منها. */
export function pairAt(state: EditorState, pos: number): { from: number; to: number }[] {
  for (const side of [-1, 1] as const) {
    const node = syntaxTree(state).resolveInner(pos, side);
    if (node.parent?.name === "Block" && ["Open", "DefOpen", "Middle", "End"].includes(node.name)) {
      return blockWords(node.parent).map((n) => ({ from: n.from, to: n.to }));
    }
  }
  return [];
}

const field = StateField.define<DecorationSet>({
  create: decorate,
  update: (old, tr) => (tr.docChanged || tr.selection || syntaxTree(tr.state) !== syntaxTree(tr.startState) ? decorate(tr.state) : old),
  provide: (f) => EditorView.decorations.from(f),
});

function decorate(state: EditorState): DecorationSet {
  const { empty, head } = state.selection.main;
  const pair = empty ? pairAt(state, head) : [];
  return pair.length > 1 ? Decoration.set(pair.map((r) => mark.range(r.from, r.to))) : Decoration.none;
}

/** يقفز بين أول الكتلة وآخرها. */
function jump(view: EditorView): boolean {
  const at = view.state.selection.main.head;
  const pair = pairAt(view.state, at);
  if (pair.length < 2) return false;
  const last = pair[pair.length - 1];
  const to = at >= last.from ? pair[0].from : last.from;
  view.dispatch({ selection: { anchor: to }, scrollIntoView: true });
  return true;
}

export function blockMatching(): Extension {
  return [field, keymap.of([{ key: "Mod-Shift-\\", run: jump }])];
}
