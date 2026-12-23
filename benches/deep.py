import sys
sys.setrecursionlimit(20000)

def ackermann(m, n):
    if m == 0:
        return n + 1
    if n == 0:
        return ackermann(m - 1, 1)
    return ackermann(m - 1, ackermann(m, n - 1))

def hanoi(n, here, there, spare):
    if n == 0:
        return 0
    return hanoi(n - 1, here, spare, there) + 1 + hanoi(n - 1, spare, there, here)

print(ackermann(2, 300), hanoi(18, "أ", "ج", "ب"))
