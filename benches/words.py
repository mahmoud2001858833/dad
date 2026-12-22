def count_words(text, times):
    counts = {}
    for _ in range(times):
        for word in text.split(" "):
            if word in counts:
                counts[word] += 1
            else:
                counts[word] = 1
    return counts

TEXT = "العلم نور والجهل ظلام ومن طلب العلا سهر الليالي ومن جد وجد ومن زرع حصد العلم في الصغر كالنقش على الحجر"
result = count_words(TEXT, 20000)
print(len(result), result["ومن"], result["العلم"])
