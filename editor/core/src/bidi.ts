// الاتجاه: كل سطر من اليمين، مهما كان أول حرف فيه.
//
// خوارزمية Unicode وحدها لا تكفي للشيفرة: في «10+20» و«a + b» تلتصق الأرقام والحروف اللاتينية
// بما بينها، فتظهر من اليسار بينما «س + ص» من اليمين. لهذا نعزل كل عدد واسم ونص وتعليق
// (الخاصية isolate في dad.grammar)، فيبقى ترتيب العوامل والأقواس واحداً دائماً.
import { bidiIsolates } from "@codemirror/language";
import { cursorCharBackward, cursorCharForward, cursorCharLeft, cursorCharRight } from "@codemirror/commands";
import { cursorGroupBackward, cursorGroupForward, selectCharBackward, selectCharForward } from "@codemirror/commands";
import { Prec, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";

/**
 * «بصري»: السهم الأيمن يذهب يميناً على الشاشة دائماً.
 * «منطقي»: السهم الأيسر يذهب إلى الحرف التالي في الترتيب، حتى داخل كلمة إنجليزية.
 */
export type Movement = "visual" | "logical";

export function movement(kind: Movement): Extension {
  if (kind === "visual") {
    return Prec.high(keymap.of([
      { key: "ArrowLeft", run: cursorCharLeft },
      { key: "ArrowRight", run: cursorCharRight },
    ]));
  }
  return Prec.high(keymap.of([
    { key: "ArrowLeft", run: cursorCharForward, shift: selectCharForward },
    { key: "ArrowRight", run: cursorCharBackward, shift: selectCharBackward },
    { key: "Mod-ArrowLeft", mac: "Alt-ArrowLeft", run: cursorGroupForward },
    { key: "Mod-ArrowRight", mac: "Alt-ArrowRight", run: cursorGroupBackward },
  ]));
}

export function rightToLeft(): Extension {
  return [
    EditorView.contentAttributes.of({ dir: "rtl", lang: "ar" }),
    EditorView.editorAttributes.of({ dir: "rtl" }),
    // لا اتجاه لكل سطر حسب محتواه: الأساس من اليمين دائماً.
    EditorView.perLineTextDirection.of(false),
    bidiIsolates({ alwaysIsolate: true }),
  ];
}
