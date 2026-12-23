def matrix(n, start):
    return [[(i * n + k + start) % 10 for k in range(n)] for i in range(n)]

def multiply(a, b):
    n = len(a)
    out = []
    for i in range(n):
        row = a[i]
        line = []
        for k in range(n):
            m = 0
            for l in range(n):
                m += row[l] * b[l][k]
            line.append(m)
        out.append(line)
    return out

c = multiply(matrix(130, 1), matrix(130, 3))
print(c[0][0], c[129][129], sum([sum(r) for r in c]))
