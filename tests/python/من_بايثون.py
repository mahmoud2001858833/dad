"""يشغّله اختبار dad_from_python: كل فحص هنا assert."""
import gc
import os

import dad

here = os.path.dirname(os.path.abspath(__file__))
h = dad.import_module(os.path.join(here, "وحدات", "حساب.dad"))

assert h.جمع(1, 2) == 3
assert h.جمع(4) == 5
assert h.جمع(أ=2, ب=3) == 5
assert h.جمع("أ", "ب") == "أب"
assert h.جمع(2**100, 1) == 2**100 + 1
assert dad.eval("١ + ٢") == 3
assert h.طبق(lambda x: x * 2, 21) == 42
h.قل([1, {"أ": 2}])

s = h.طالب("سعاد")
s.الاسم = "لينا"
assert s.تحية() == "أنا لينا" and not hasattr(s, "العمر")

# خطأ ضاد يُلتقط بصنفه في بايثون، ومعه مكانه.
try:
    h.اقسم(1, 0)
except ZeroDivisionError as e:
    assert isinstance(e, dad.Error) and e.line == 7 and e.file.endswith("حساب.dad"), e
else:
    raise AssertionError("لم يُرفع خطأ")


# وخطأ بايثون يمر من ضاد هو نفسه.
class Mine(Exception):
    pass


original = Mine("x")


def fail(_):
    raise original


try:
    h.طبق(fail, 1)
except Mine as e:
    assert e is original
else:
    raise AssertionError("لم يُرفع خطأ")

for wrong in ("١ +", "لا_يوجد"):
    try:
        dad.eval(wrong)
    except dad.Error:
        pass
    else:
        raise AssertionError(wrong)

dad.run("متغير س = ٥")
assert dad.eval("س * ٢") == 10
gc.collect()
print("تم")
