def total(n):
    t = 0
    for x in range(n):
        t += x * 2 - x // 3
    return t

print(total(1000000))
