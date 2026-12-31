// وقت تشغيل ضاد على لوحة ESP32. يكتبه الأمر dad board بجانب البرنامج، فلا تعدّله.
// ما يخص المحركات والساعة هو نفسه، بالترتيب نفسه، في std/متحكم.dad. وتقارنهما tests/board.
#pragma once

#include <Arduino.h>
#include <float.h>
#include <limits.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <initializer_list>
#include <memory>
#include <string>
#include <vector>

namespace dad {

typedef long long Int;
typedef double Float;
typedef std::string Str;

// ───── التوقف ─────

struct Stepper;
struct Output;

struct Board {
  bool western = false;
  std::vector<Stepper*> steppers;
  std::vector<Output*> outputs;
  signed char used[40] = {0};
  bool guarded = false;
  bool stopping = false;
};

inline Board& board() {
  static Board it;
  return it;
}

inline void send(const Str& s) { Serial.write((const uint8_t*)s.data(), s.size()); }

// يطفئ المخارج ويترك المحركات حرة.
inline void make_safe();

[[noreturn]] inline void halt() {
  Serial.flush();
  for (;;) delay(1000);
}

inline Str digits(const Str& ascii) {
  if (board().western) return ascii;
  Str out;
  for (size_t i = 0; i < ascii.size(); i++) {
    char c = ascii[i];
    if (c >= '0' && c <= '9') {
      out += (char)0xD9;
      out += (char)(0xA0 + (c - '0'));
    } else if (c == '.') {
      out += "\xD9\xAB";
    } else {
      out += c;
    }
  }
  return out;
}

inline Str plain(Int n) {
  char buf[24];
  size_t at = sizeof buf;
  unsigned long long left = n < 0 ? 0ULL - (unsigned long long)n : (unsigned long long)n;
  do {
    buf[--at] = (char)('0' + left % 10);
    left /= 10;
  } while (left != 0);
  if (n < 0) buf[--at] = '-';
  return Str(buf + at, sizeof buf - at);
}

[[noreturn]] inline void fail(int line, const Str& why) {
  if (!board().stopping) {
    board().stopping = true;
    make_safe();
  }
  send("[توقف] السطر " + digits(plain(line)) + ": " + why + "\n");
  halt();
}

// ───── القوائم ─────

// std::vector<bool> لا يعطي مراجع عادية.
template <class T>
struct Stored {
  typedef T type;
};
template <>
struct Stored<bool> {
  typedef unsigned char type;
};

template <class T>
struct ListData {
  std::vector<typename Stored<T>::type> items;
  int walking = 0;
};

// اسمان لقائمة واحدة يريان التغيير نفسه، كما في ضاد.
template <class T>
struct List {
  std::shared_ptr<ListData<T> > data;
  List() : data(std::make_shared<ListData<T> >()) {}
  List(std::initializer_list<T> all) : data(std::make_shared<ListData<T> >()) {
    for (const T& x : all) data->items.push_back(x);
  }
  size_t size() const { return data->items.size(); }
  T get(size_t i) const { return (T)data->items[i]; }
};

// ───── النصوص ─────

inline bool starts_char(char c) { return ((unsigned char)c & 0xC0) != 0x80; }

inline Int length(const Str& s) {
  Int n = 0;
  for (size_t i = 0; i < s.size(); i++) n += starts_char(s[i]);
  return n;
}
template <class T>
inline Int length(const List<T>& l) {
  return (Int)l.size();
}

// بايت المحرف رقم n، أو نهاية النص.
inline size_t byte_of(const Str& s, Int n) {
  size_t i = 0;
  while (i < s.size() && n > 0) {
    i++;
    while (i < s.size() && !starts_char(s[i])) i++;
    n--;
  }
  return i;
}

inline unsigned long char_at(const Str& s, size_t i, size_t& next) {
  unsigned char c = (unsigned char)s[i];
  int more = c < 0x80 ? 0 : c < 0xE0 ? 1 : c < 0xF0 ? 2 : 3;
  unsigned long out = more == 0 ? c : c & (0x3F >> more);
  next = i + 1;
  while (more-- > 0 && next < s.size()) out = (out << 6) | ((unsigned char)s[next++] & 0x3F);
  return out;
}

inline bool is_space(unsigned long c) {
  return (c >= 9 && c <= 13) || c == 32 || c == 0x85 || c == 0xA0 || c == 0x1680 ||
         (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F ||
         c == 0x3000;
}

// قيمة الرقم، أو -١. و system يصير ١ للغربي و٢ للمشرقي والفارسي.
inline int digit_of(unsigned long c, int& system) {
  if (c >= '0' && c <= '9') return system = 1, (int)(c - '0');
  if (c >= 0x660 && c <= 0x669) return system = 2, (int)(c - 0x660);
  if (c >= 0x6F0 && c <= 0x6F9) return system = 2, (int)(c - 0x6F0);
  return -1;
}

inline List<Str> split(const Str& s) {
  List<Str> out;
  Str word;
  for (size_t i = 0, next = 0; i < s.size(); i = next) {
    if (is_space(char_at(s, i, next))) {
      if (!word.empty()) out.data->items.push_back(word);
      word.clear();
    } else {
      word.append(s, i, next - i);
    }
  }
  if (!word.empty()) out.data->items.push_back(word);
  return out;
}

inline List<Str> split(const Str& s, const Str& by, int line) {
  if (by.empty()) fail(line, "الفاصل نص فارغ");
  List<Str> out;
  size_t from = 0;
  for (size_t at; (at = s.find(by, from)) != Str::npos; from = at + by.size())
    out.data->items.push_back(s.substr(from, at - from));
  out.data->items.push_back(s.substr(from));
  return out;
}

inline Str link(const Str& by, const List<Str>& all) {
  Str out;
  for (size_t i = 0; i < all.size(); i++) {
    if (i > 0) out += by;
    out += all.data->items[i];
  }
  return out;
}

inline Str trim(const Str& s) {
  size_t from = 0, to = 0;
  bool seen = false;
  for (size_t i = 0, next = 0; i < s.size(); i = next) {
    if (is_space(char_at(s, i, next))) continue;
    if (!seen) from = i;
    seen = true;
    to = next;
  }
  return seen ? s.substr(from, to - from) : Str();
}

inline bool starts_with(const Str& s, const Str& x) { return s.compare(0, x.size(), x) == 0; }
inline bool ends_with(const Str& s, const Str& x) {
  return s.size() >= x.size() && s.compare(s.size() - x.size(), x.size(), x) == 0;
}

inline bool is_number(const Str& s) {
  int system = 0;
  for (size_t i = 0, next = 0; i < s.size(); i = next)
    if (digit_of(char_at(s, i, next), system) < 0) return false;
  return !s.empty();
}

// ───── ما يُطبع ─────

inline Str text(const Str& s) { return s; }
inline Str text(bool b) { return b ? "صح" : "خطأ"; }
inline Str text(Int n) { return digits(plain(n)); }

// أقصر كتابة تعطي القيمة نفسها.
inline Str text(Float v) {
  char buf[40];
  int places = 0;
  do {
    snprintf(buf, sizeof buf, "%.*e", places, v);
  } while (strtod(buf, nullptr) != v && ++places < 17);
  Str sign = buf[0] == '-' ? "-" : "";
  Str all;
  const char* p = buf + sign.size();
  for (; *p && *p != 'e'; p++)
    if (*p != '.') all += *p;
  int power = atoi(p + 1);
  while (all.size() > 1 && all[all.size() - 1] == '0') all.erase(all.size() - 1);
  Float a = fabs(v);
  if (a != 0 && !(a >= 1e-4 && a < 1e16)) {
    Str out = sign + all[0];
    if (all.size() > 1) out += "." + all.substr(1);
    return digits(out + "e" + plain(power));
  }
  int size = (int)all.size();
  if (power < 0) return digits(sign + "0." + Str((size_t)(-power - 1), '0') + all);
  if (size <= power + 1) return digits(sign + all + Str((size_t)(power + 1 - size), '0') + ".0");
  return digits(sign + all.substr(0, (size_t)power + 1) + "." + all.substr((size_t)power + 1));
}

template <class T>
inline Str written(const T& v) {
  return text(v);
}
inline Str written(const Str& s) {
  Str out = "\"";
  for (size_t i = 0, next = 0; i < s.size(); i = next) {
    unsigned long c = char_at(s, i, next);
    if (c == '"' || c == '\\') {
      out += '\\';
      out += (char)c;
    } else if (c == '\n') {
      out += "\\n";
    } else if (c == '\t') {
      out += "\\t";
    } else if (c == '{' || c == '}') {
      out += Str(2, (char)c);
    } else if (c < 32 || (c >= 127 && c < 160)) {
      char buf[16];
      snprintf(buf, sizeof buf, "\\u{%04lX}", c);
      out += buf;
    } else {
      out.append(s, i, next - i);
    }
  }
  return out + "\"";
}
template <class T>
inline Str text(const List<T>& l) {
  Str out = "[";
  for (size_t i = 0; i < l.size(); i++) {
    if (i > 0) out += "، ";
    out += written(l.get(i));
  }
  return out + "]";
}
template <class T>
inline Str written(const List<T>& l) {
  return text(l);
}

inline Str join(std::initializer_list<Str> parts) {
  Str out;
  for (const Str& p : parts) out += p;
  return out;
}

inline void print(std::initializer_list<Str> parts, const Str& between = " ", const Str& end = "\n") {
  Str out;
  bool first = true;
  for (const Str& p : parts) {
    if (!first) out += between;
    first = false;
    out += p;
  }
  send(out + end);
}

inline void set_digits(const Str& name, int line) {
  if (name == "غربية") {
    board().western = true;
  } else if (name == "مشرقية") {
    board().western = false;
  } else {
    fail(line, "نظام الأرقام «غربية» أو «مشرقية»");
  }
}

// ───── الحساب ─────

// الصحيح في ضاد بلا حد، وعلى اللوحة ٦٤ بتاً. فما زاد يوقف البرنامج، ولا يعطي ناتجاً خاطئاً.
[[noreturn]] inline void too_big(int line) { fail(line, "الناتج أكبر من العدد الصحيح على اللوحة (٦٤ بتاً)"); }
[[noreturn]] inline void by_zero(int line) { fail(line, "القسمة على صفر"); }

inline Float finite(Float v, int line) {
  if (isnan(v) || isinf(v)) fail(line, "الناتج أكبر مما يمكن حسابه");
  return v;
}

inline Int add(Int a, Int b, int line) {
  Int out;
  if (__builtin_add_overflow(a, b, &out)) too_big(line);
  return out;
}
inline Int sub(Int a, Int b, int line) {
  Int out;
  if (__builtin_sub_overflow(a, b, &out)) too_big(line);
  return out;
}
inline Int mul(Int a, Int b, int line) {
  Int out;
  if (__builtin_mul_overflow(a, b, &out)) too_big(line);
  return out;
}
inline Int negate(Int a, int line) { return sub(0, a, line); }
inline Int floor_div(Int a, Int b, int line) {
  if (b == 0) by_zero(line);
  if (b == -1) return negate(a, line);
  Int q = a / b;
  return a % b != 0 && (a < 0) != (b < 0) ? q - 1 : q;
}
inline Int rem(Int a, Int b, int line) {
  if (b == 0) by_zero(line);
  if (b == -1) return 0;
  Int r = a % b;
  return r != 0 && (r < 0) != (b < 0) ? r + b : r;
}
inline Float div(Int a, Int b, int line) {
  if (b == 0) by_zero(line);
  const Int exact = 1LL << 53;
  if (a > exact || a < -exact || b > exact || b < -exact)
    fail(line, "عددان أكبر من أن يُقسما بدقة على اللوحة");
  return (Float)a / (Float)b;
}
inline Int power(Int a, Int b, int line) {
  Int out = 1;
  while (b > 0) {
    if (b & 1) out = mul(out, a, line);
    b >>= 1;
    if (b > 0) a = mul(a, a, line);
  }
  return out;
}

inline Float add(Float a, Float b, int line) { return finite(a + b, line); }
inline Float sub(Float a, Float b, int line) { return finite(a - b, line); }
inline Float mul(Float a, Float b, int line) { return finite(a * b, line); }
inline Float div(Float a, Float b, int line) {
  if (b == 0) by_zero(line);
  return finite(a / b, line);
}
inline Float rem(Float a, Float b, int line) {
  if (b == 0) by_zero(line);
  Float r = fmod(a, b);
  return finite(r != 0 && (r < 0) != (b < 0) ? r + b : r, line);
}
inline Float floor_div(Float a, Float b, int line) {
  Float r = rem(a, b, line);
  return finite(round((a - r) / b), line);
}
inline Float power(Float a, Float b, int line) {
  if (a == 0 && b < 0) by_zero(line);
  return finite(pow(a, b), line);
}
inline Float negate(Float a, int) { return -a; }

inline Str add(const Str& a, const Str& b, int) { return a + b; }
template <class T>
inline List<T> add(const List<T>& a, const List<T>& b, int) {
  List<T> out;
  out.data->items = a.data->items;
  out.data->items.insert(out.data->items.end(), b.data->items.begin(), b.data->items.end());
  return out;
}
template <class T>
inline List<T> times(const List<T>& a, Int n, int) {
  List<T> out;
  for (; n > 0; n--)
    for (size_t i = 0; i < a.size(); i++) out.data->items.push_back(a.data->items[i]);
  return out;
}

// -١ أو ٠ أو ١. الصحيح والعشري يُقارنان بلا تقريب.
inline int order(Int a, Int b) { return a < b ? -1 : a > b; }
inline int order(Float a, Float b) { return a < b ? -1 : a > b; }
inline int order(Int a, Float b) {
  if (b >= 9223372036854775808.0) return -1;
  if (b < -9223372036854775808.0) return 1;
  Int whole = (Int)b;
  return a != whole ? order(a, whole) : order(0.0, b - (Float)whole);
}
inline int order(Float a, Int b) { return -order(b, a); }
inline int order(const Str& a, const Str& b) {
  int c = a.compare(b);
  return c < 0 ? -1 : c > 0;
}

inline bool same(bool a, bool b) { return a == b; }
inline bool same(Int a, Int b) { return a == b; }
inline bool same(Float a, Float b) { return a == b; }
inline bool same(Int a, Float b) { return order(a, b) == 0; }
inline bool same(Float a, Int b) { return order(a, b) == 0; }
inline bool same(const Str& a, const Str& b) { return a == b; }
template <class T>
inline bool same(const List<T>& a, const List<T>& b) {
  if (a.size() != b.size()) return false;
  for (size_t i = 0; i < a.size(); i++)
    if (!same(a.get(i), b.get(i))) return false;
  return true;
}

inline bool contains(const Str& all, const Str& x) { return all.find(x) != Str::npos; }
template <class T, class X>
inline bool contains(const List<T>& all, const X& x) {
  for (size_t i = 0; i < all.size(); i++)
    if (same(all.get(i), x)) return true;
  return false;
}

// ───── التحويل ─────

// النص بأرقام غربية ونقطة، أو فارغ إن خلط نظامين أو كان فيه غير ذلك.
inline Str clean(const Str& raw) {
  Str s = trim(raw), out;
  int system = 0;
  bool last = false;
  for (size_t i = 0, next = 0; i < s.size(); i = next) {
    unsigned long c = char_at(s, i, next);
    int its = 0, d = digit_of(c, its);
    if (d >= 0) {
      if (system != 0 && system != its) return Str();
      system = its;
      out += (char)('0' + d);
      last = true;
      continue;
    }
    if (c == '+' || c == '-' || c == 'e' || c == 'E') {
      out += (char)c;
    } else if (c == 0x66B || c == '.') {
      out += '.';
    } else {
      size_t after = 0;
      bool between = c == '_' && last && next < s.size() && digit_of(char_at(s, next, after), its) >= 0;
      if (!between) return Str();
    }
    last = false;
  }
  return out;
}

inline Int to_int(const Str& raw, int line) {
  Str s = clean(raw);
  size_t i = !s.empty() && (s[0] == '-' || s[0] == '+') ? 1 : 0;
  if (i == s.size() || s.find_first_not_of("0123456789", i) != Str::npos)
    fail(line, "«" + raw + "» ليس عدداً صحيحاً");
  Int out = 0;
  for (; i < s.size(); i++) {
    Int d = s[i] - '0';
    out = add(mul(out, 10, line), s[0] == '-' ? -d : d, line);
  }
  return out;
}
inline Int to_int(Float v, int line) {
  if (!(v > -9223372036854775809.0 && v < 9223372036854775808.0)) too_big(line);
  return (Int)v;
}
inline Int to_int(Int v, int) { return v; }

inline Float to_float(const Str& raw, int line) {
  Str s = clean(raw);
  char* end = nullptr;
  Float v = strtod(s.c_str(), &end);
  if (s.find_first_of("0123456789") == Str::npos || *end != 0) fail(line, "«" + raw + "» ليس عدداً");
  return finite(v, line);
}
inline Float to_float(Int v, int) { return (Float)v; }
inline Float to_float(Float v, int) { return v; }

// ───── الرياضيات ─────

inline Float root(Float v, int line) {
  if (v < 0) fail(line, "لا يوجد جذر حقيقي لعدد سالب");
  return sqrt(v);
}
inline Int magnitude(Int v, int line) { return v < 0 ? negate(v, line) : v; }
inline Float magnitude(Float v, int) { return v < 0 ? -v : v; }
inline Int nearest(Float v, int line) {
  Float up = floor(fabs(v) + 0.5);
  return to_int(v < 0 ? -up : up, line);
}
template <class T>
inline T larger(const T& a, const T& b) {
  return order(b, a) > 0 ? b : a;
}
template <class T>
inline T smaller(const T& a, const T& b) {
  return order(b, a) < 0 ? b : a;
}

// ───── الفهرسة ─────

inline size_t place(Int i, Int size, int line) {
  Int at = i < 0 ? i + size : i;
  if (at < 0 || at >= size)
    fail(line, "لا عنصر برقم " + text(i) + "، والطول " + text(size));
  return (size_t)at;
}
inline Str at(const Str& s, Int i, int line) {
  size_t from = byte_of(s, (Int)place(i, length(s), line));
  size_t to = from + 1;
  while (to < s.size() && !starts_char(s[to])) to++;
  return s.substr(from, to - from);
}
template <class T>
inline T at(const List<T>& l, Int i, int line) {
  return l.get(place(i, length(l), line));
}
template <class T>
inline void put(const List<T>& l, Int i, const T& v, int line) {
  l.data->items[place(i, length(l), line)] = v;
}

inline void bounds(Int& from, Int& to, Int size) {
  if (from < 0) from = from + size < 0 ? 0 : from + size;
  if (to < 0) to = to + size < 0 ? 0 : to + size;
  if (to > size) to = size;
  if (from > to) from = to;
}
inline Str slice(const Str& s, Int from, Int to) {
  bounds(from, to, length(s));
  size_t a = byte_of(s, from);
  return s.substr(a, byte_of(s, to) - a);
}
template <class T>
inline List<T> slice(const List<T>& l, Int from, Int to) {
  bounds(from, to, length(l));
  List<T> out;
  out.data->items.assign(l.data->items.begin() + (long)from, l.data->items.begin() + (long)to);
  return out;
}

template <class T>
inline void may_resize(const List<T>& l, int line) {
  if (l.data->walking > 0) fail(line, "لا يمكن إضافة عناصر أو حذفها من القائمة أثناء المرور عليها");
}
template <class T>
inline void append(const List<T>& l, const T& v, int line) {
  may_resize(l, line);
  l.data->items.push_back(v);
}
template <class T>
inline void extend(const List<T>& l, const List<T>& more, int line) {
  may_resize(l, line);
  // نسخة أولاً، فقد تكون القائمتان واحدة.
  const std::vector<typename Stored<T>::type> all = more.data->items;
  l.data->items.insert(l.data->items.end(), all.begin(), all.end());
}
template <class T>
inline T pull(const List<T>& l, Int i, int line) {
  may_resize(l, line);
  size_t p = place(i, length(l), line);
  T out = l.get(p);
  l.data->items.erase(l.data->items.begin() + (long)p);
  return out;
}
template <class T>
inline void empty(const List<T>& l, int line) {
  may_resize(l, line);
  l.data->items.clear();
}
template <class T>
inline List<T> copy(const List<T>& l) {
  return slice(l, 0, length(l));
}
template <class T>
inline T total(const List<T>& l, int line) {
  T out = 0;
  for (size_t i = 0; i < l.size(); i++) out = add(out, l.get(i), line);
  return out;
}

// ───── الحلقات ─────

struct Range {
  Int at, end, step;
  bool more;
  Range(Int from, Int to, Int by, int line) : at(from), end(to), step(by), more(true) {
    if (by == 0) fail(line, "خطوة المدى لا تكون صفراً");
  }
  bool next(Int& out) {
    if (!more || (step > 0 ? at >= end : at <= end)) return false;
    out = at;
    more = !__builtin_add_overflow(at, step, &at);
    return true;
  }
};

template <class T>
struct Walk {
  List<T> list;
  size_t i;
  explicit Walk(const List<T>& l) : list(l), i(0) { list.data->walking++; }
  ~Walk() { list.data->walking--; }
  Walk(const Walk&) = delete;
  Walk& operator=(const Walk&) = delete;
  bool next(T& out) {
    if (i >= list.size()) return false;
    out = list.get(i++);
    return true;
  }
};

struct Letters {
  Str all;
  size_t i;
  explicit Letters(const Str& s) : all(s), i(0) {}
  bool next(Str& out) {
    if (i >= all.size()) return false;
    size_t to = 0;
    char_at(all, i, to);
    out = all.substr(i, to - i);
    i = to;
    return true;
  }
};

// ───── الأرجل ─────

inline bool good_output(Int pin) {
  return pin == 0 || pin == 2 || pin == 4 || pin == 5 || (pin >= 12 && pin <= 19) || (pin >= 21 && pin <= 23) ||
         (pin >= 25 && pin <= 27) || pin == 32 || pin == 33;
}
inline bool good_sensor(Int pin) {
  return pin == 0 || pin == 2 || pin == 4 || (pin >= 12 && pin <= 15) || (pin >= 25 && pin <= 27) ||
         (pin >= 32 && pin <= 36) || pin == 39;
}
// shared لرجل التفعيل، فقد تشترك فيها المحركات.
inline int claim(Int pin, bool good, bool shared, int line) {
  if (!good) fail(line, "الرجل " + text(pin) + " لا تصلح لهذه القطعة");
  signed char kind = shared ? 2 : 1;
  if (board().used[pin] != 0 && !(shared && board().used[pin] == kind))
    fail(line, "الرجل " + text(pin) + " مستعملة من قبل، ولكل قطعة رجل وحدها");
  board().used[pin] = kind;
  return (int)pin;
}

struct Output {
  int pin = -1;
  int level = 0;
  bool dimmed = false;
  Output& open(Int p, int line) {
    pin = claim(p, good_output(p), false, line);
    pinMode(pin, OUTPUT);
    digitalWrite(pin, LOW);
    board().outputs.push_back(this);
    return *this;
  }
  // بعد أول شدة تبقى الرجل بيد مولّد النبضات، فلا ينفع معها digitalWrite.
  void set(int to) {
    level = to;
    if (dimmed) {
      analogWrite(pin, to);
    } else {
      digitalWrite(pin, to > 0 ? HIGH : LOW);
    }
  }
  void on() { set(255); }
  void off() { set(0); }
  void toggle() { set(level == 0 ? 255 : 0); }
  void dim(Float part, int line) {
    if (part < 0 || part > 1) fail(line, "الشدة نسبة من ٠ إلى ١، لا " + text(part));
    dimmed = true;
    set((int)(part * 255 + 0.5));
  }
  bool works() const { return level > 0; }
};

struct Switch {
  int pin = -1;
  bool closed = false;
  Switch& open(Int p, bool normally_closed, int line) {
    pin = claim(p, good_output(p), false, line);
    closed = normally_closed;
    pinMode(pin, INPUT_PULLUP);
    return *this;
  }
  bool pressed() const { return (digitalRead(pin) == HIGH) == closed; }
};

struct Sensor {
  int pin = -1;
  Sensor& open(Int p, int line) {
    pin = claim(p, good_sensor(p), false, line);
    pinMode(pin, INPUT);
    return *this;
  }
  Int read() const { return analogRead(pin); }
  Float volts() const { return analogReadMilliVolts(pin) / 1000.0; }
};

struct Stepper {
  int step_pin = -1, dir_pin = -1, enable_pin = -1;
  Int place = 0, speed = 500, rate = 1000;
  Stepper& open(Int step, Int dir, Int enable, int line) {
    step_pin = claim(step, good_output(step), false, line);
    dir_pin = claim(dir, good_output(dir), false, line);
    if (enable >= 0) enable_pin = claim(enable, good_output(enable), true, line);
    pinMode(step_pin, OUTPUT);
    digitalWrite(step_pin, LOW);
    pinMode(dir_pin, OUTPUT);
    if (enable_pin >= 0) {
      pinMode(enable_pin, OUTPUT);
      digitalWrite(enable_pin, LOW);
    }
    board().steppers.push_back(this);
    return *this;
  }
  void set_speed(Int s, Int r, int line) {
    if (s < 1 || s > 20000) fail(line, "السرعة من ١ إلى ٢٠٠٠٠ خطوة في الثانية، لا " + text(s));
    if (r < 1 || r > 1000000) fail(line, "التسارع من ١ إلى ١٠٠٠٠٠٠، لا " + text(r));
    speed = s;
    rate = r;
  }
  void enable(bool on, int line) {
    if (enable_pin < 0) fail(line, "لم تذكر رجل التفعيل لهذا المحرك، وهي ثالث ما يأخذه محرك_خطوة");
    digitalWrite(enable_pin, on ? LOW : HIGH);
  }
};

inline void make_safe() {
  Board& b = board();
  for (size_t i = 0; i < b.steppers.size(); i++)
    if (b.steppers[i]->enable_pin >= 0) digitalWrite(b.steppers[i]->enable_pin, HIGH);
  for (size_t i = 0; i < b.outputs.size(); i++) b.outputs[i]->off();
}

// ───── زر الطوارئ والوقت ─────

inline Switch& guard() {
  static Switch it;
  return it;
}
inline void watch(const Switch& s) {
  guard() = s;
  board().guarded = true;
}
inline void check_guard(int line) {
  if (board().guarded && guard().pressed()) fail(line, "ضُغط زر الطوارئ");
}

inline void wait_ms(Int ms, int line) {
  if (ms < 0) fail(line, "مدة الانتظار لا تكون سالبة: " + text(ms));
  if (!board().guarded) {
    for (; ms > 1000000; ms -= 1000000) delay(1000000);
    delay((unsigned long)ms);
    return;
  }
  for (; ms > 0; ms--) {
    check_guard(line);
    delay(1);
  }
}

// عداد اللوحة يرجع إلى الصفر بعد ٤٩ يوماً، فنعدّ مرات رجوعه.
inline Int now_ms() {
  static unsigned long last = 0;
  static Int turns = 0;
  unsigned long now = millis();
  if (now < last) turns++;
  last = now;
  return turns * 4294967296LL + (Int)now;
}

// ───── الحركة ─────

inline bool travel(Stepper& a, Int by_a, Stepper* b, Int by_b, const Switch* until, int line) {
  const Int count_a = magnitude(by_a, line), count_b = magnitude(by_b, line);
  const Int all = larger(count_a, count_b);
  const Int speed = b ? smaller(a.speed, b->speed) : a.speed;
  const Int rate = b ? smaller(a.rate, b->rate) : a.rate;
  if (all == 0) return until && until->pressed();
  digitalWrite(a.dir_pin, by_a > 0 ? HIGH : LOW);
  if (b) digitalWrite(b->dir_pin, by_b > 0 ? HIGH : LOW);
  delayMicroseconds(5);
  Int left_a = all / 2, left_b = all / 2;
  // موعد كل خطوة من موعد التي قبلها، فلا يتراكم وقت الحساب.
  unsigned long due = micros();
  for (Int i = 0; i < all; i++) {
    check_guard(line);
    if (until && until->pressed()) return true;
    left_a -= count_a;
    left_b -= count_b;
    const bool step_a = left_a < 0, step_b = left_b < 0;
    if (step_a) {
      left_a += all;
      a.place += by_a > 0 ? 1 : -1;
      digitalWrite(a.step_pin, HIGH);
    }
    if (step_b) {
      left_b += all;
      b->place += by_b > 0 ? 1 : -1;
      digitalWrite(b->step_pin, HIGH);
    }
    const Int edge = smaller(i, all - 1 - i) + 1;
    // في وسط الطريق السرعة ثابتة، فلا نحسب جذراً: وقت الخطوة قد يكون ٥٠ ميكروثانية فقط.
    const bool cruising = edge >= speed * speed || 2 * rate * edge >= speed * speed;
    due += (unsigned long)(1000000 / (cruising ? (Float)speed : sqrt((Float)(2 * rate * edge))));
    delayMicroseconds(3);
    if (step_a) digitalWrite(a.step_pin, LOW);
    if (step_b) digitalWrite(b->step_pin, LOW);
    const long rest = (long)(due - micros());
    if (rest > 0) {
      if (rest > 2000) delay((unsigned long)rest / 1000 - 1);
      const long tail = (long)(due - micros());
      if (tail > 0) delayMicroseconds((unsigned int)tail);
    } else if (rest < -1000) {
      // تأخرنا: نبدأ العد من الآن، ولا نلحق ما فات بنبضات متلاصقة.
      due = micros();
    }
  }
  return until && until->pressed();
}

inline void move(Stepper& a, Int by, int line) { travel(a, by, nullptr, 0, nullptr, line); }
inline bool move_until(Stepper& a, const Switch& s, Int by, int line) {
  return travel(a, by, nullptr, 0, &s, line);
}
inline void go_to(Stepper& a, Int place, int line) { move(a, sub(place, a.place, line), line); }
inline void move_both(Stepper& a, Int by_a, Stepper& b, Int by_b, int line) {
  if (&a == &b) fail(line, "المحركان واحد. اكتب محركين مختلفين");
  travel(a, by_a, &b, by_b, nullptr, line);
}

// ───── الأوامر ─────

inline Str& typed() {
  static Str it;
  return it;
}
inline bool& typed_ready() {
  static bool it = false;
  return it;
}
inline bool has_command() {
  while (!typed_ready() && Serial.available() > 0) {
    char c = (char)Serial.read();
    if (c == '\n') {
      typed_ready() = true;
    } else if (typed().size() < 1000) {
      typed() += c;
    }
  }
  return typed_ready();
}
inline Str read_command(int line) {
  while (!has_command()) wait_ms(1, line);
  Str out = trim(typed());
  typed().clear();
  typed_ready() = false;
  return out;
}

inline void begin() { Serial.begin(115200); }

}  // namespace dad
