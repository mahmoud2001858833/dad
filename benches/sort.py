def numbers(n):
    seed = 42
    out = []
    for _ in range(n):
        seed = (seed * 1103515245 + 12345) % 2147483648
        out.append(seed)
    return out

a = numbers(1000000)
b = sorted(a)
print(b[0], b[500000], b[-1])
