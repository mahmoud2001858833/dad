def sieve(n):
    prime = [True] * (n + 1)
    prime[0] = False
    prime[1] = False
    s = 2
    while s * s <= n:
        if prime[s]:
            for m in range(s * s, n + 1, s):
                prime[m] = False
        s += 1
    count = 0
    for k in prime:
        if k:
            count += 1
    return count

print(sieve(1000000))
