TEXT = "وكان في بيت الحكمة كتب كثيرة في الطب والفلك والحساب" * 40

def count(text):
    counts = {}
    for c in text:
        counts[c] = counts.get(c, 0) + 1
    return counts

def squeeze(text):
    out = ""
    for c in text:
        if c != " ":
            out += c
    return out

total = 0
for _ in range(100):
    total += count(TEXT)["ك"] + len(squeeze(TEXT))
print(total)
