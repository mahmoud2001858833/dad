def times(n):
    return lambda x: x * n + 1

NUMBERS = [i * 7919 % 10003 for i in range(30000)]
total = 0
for k in range(5):
    f = times(k)
    total += sum(map(f, NUMBERS))
    total += sorted(NUMBERS, key=lambda x: -x)[k]
    total += len(list(filter(lambda x: x % 3 == 0, NUMBERS)))
print(total)
