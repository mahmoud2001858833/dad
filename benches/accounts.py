class Account:
    def __init__(self, name, balance):
        self.name = name
        self.balance = balance
        self.moves = 0

    def deposit(self, amount):
        self.balance += amount
        self.moves += 1

    def withdraw(self, amount):
        if amount > self.balance:
            return False
        self.balance -= amount
        self.moves += 1
        return True

    def fees(self):
        return 0

class Savings(Account):
    def __init__(self, name, balance, rate):
        super().__init__(name, balance)
        self.rate = rate

    def fees(self):
        return self.balance // 100 * self.rate

accounts = []
for i in range(100):
    if i % 2 == 0:
        accounts.append(Account(f"ح{i}", 1000))
    else:
        accounts.append(Savings(f"ح{i}", 1000, 2))

refused = 0
fees = 0
for turn in range(2000):
    for a in accounts:
        a.deposit(turn % 50)
        if not a.withdraw(turn % 70):
            refused += 1
        fees += a.fees()
print(refused, fees, sum([a.moves for a in accounts]))
