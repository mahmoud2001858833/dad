import json

STUDENTS = [{"الاسم": f"طالب {i}", "الصف": i % 12 + 1, "العلامات": [i % 101, i * 3 % 101, i * 7 % 101], "نشط": i % 3 == 0, "المعدل": i / 4} for i in range(20000)]
text = json.dumps(STUDENTS, ensure_ascii=False)
total = 0
for s in json.loads(text):
    if s["نشط"]:
        total += sum(s["العلامات"])
print(total)
