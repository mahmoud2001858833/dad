def read_age(text):
    n = int(text)
    if n < 0:
        raise ValueError(f"عمر سالب: {n}")
    return n

INPUTS = ["١٢", "س", "٤٥", "-٣", "٧"]
good = 0
bad = 0
for _ in range(10000):
    for t in INPUTS:
        try:
            good += read_age(t)
        except ValueError:
            bad += 1
print(good, bad)
