import re
LINE = "ذهبَ الطُّلابُ إلى المدرسةِ صباحاً، وقرأوا القِصّةَ الأولى في المكتبةِ. ثمّ كتبَ أحمدُ رسالةً إلى صديقِهِ في إربد، وقال: ما أجملَ القراءة!"
MARKS = re.compile("[\u064b-\u065f\u0670]")

def index(text):
    places = {}
    for n, word in enumerate(MARKS.sub("", text).replace("،", "").replace(".", "").split(" ")):
        key = word.replace("أ", "ا").replace("ة", "ه")
        if key not in places:
            places[key] = []
        places[key].append(n)
    return places

total = 0
for _ in range(300):
    found = index(" ".join([LINE] * 10))
    total += len(found) + len(found["المدرسه"])
print(total)
