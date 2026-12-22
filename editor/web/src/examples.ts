// الأمثلة هي ملفات /examples نفسها، فما يختبره CI هو ما يفتحه المتعلم.
const files = import.meta.glob<string>(["../../../examples/*.dad", "../../../examples/stdlib/*.dad"], {
  query: "?raw",
  import: "default",
});

/** لا تعمل في المتصفح: تفتح منفذاً، أو تشغّل برنامجاً آخر، أو تحتاج أكثر من نواة. */
export const DEVICE_ONLY = ["مثال_http", "مثال_شبكة", "مثال_نظام", "مثال_توازي"];

export interface Example {
  name: string;
  library: boolean;
  load(): Promise<string>;
}

export const examples: Example[] = Object.entries(files)
  .map(([path, load]) => {
    const name = path.split("/").pop()!.replace(/\.dad$/, "").normalize("NFC");
    return { file: name, name: name.replace(/^مثال_/, "").replaceAll("_", " "), library: path.includes("/stdlib/"), load };
  })
  .filter((e) => !DEVICE_ONLY.includes(e.file));
