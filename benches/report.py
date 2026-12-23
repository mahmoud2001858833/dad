CITIES = ["عمّان", "إربد", "الزرقاء", "العقبة", "السلط"]
KINDS = ["كتب", "أقلام", "دفاتر"]
orders = []
for i in range(60000):
    orders.append({"المدينة": CITIES[i * 7 % 5], "الصنف": KINDS[i % 3], "السعر": i % 97 + 1, "الكمية": i % 4 + 1})

sales = {}
for o in orders:
    key = (o["المدينة"], o["الصنف"])
    sales[key] = sales.get(key, 0) + o["السعر"] * o["الكمية"]

top = sorted(sales.items(), key=lambda e: -e[1])
for (city, kind), amount in top[:3]:
    print(city, kind, amount)
print(len([o for o in orders if o["السعر"] > 50]))
