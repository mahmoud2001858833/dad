def numbers(n):
    for x in range(n):
        yield x

def squares(source):
    for x in source:
        yield x * x

def evens(source):
    for x in source:
        if x % 2 == 0:
            yield x

print(sum(evens(squares(numbers(300000)))))
