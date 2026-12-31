// يشغّل البرنامج المترجم على اللوحة الوهمية، ويطبع ما فعله بكلمات متحكم.ما_حدث نفسها.
// المشهد من معاملات سطر الأوامر: نوع كل حدث ثم قيمه.
#include SKETCH

#include <stdlib.h>

#include <map>

FakeSerial Serial;

namespace {

struct Press {
  int pin;
  unsigned long long from, to;
};
struct Reading {
  int pin;
  int value;
  unsigned long long from;
};
struct Command {
  std::string text;
  unsigned long long at;
};
struct Motor {
  long long forward = 0, back = 0;
  unsigned long long last = 0;
};

unsigned long long now = 0, limit = 0;
std::vector<Press> presses;
std::vector<Reading> readings;
std::vector<Command> commands;
size_t next_command = 0, next_byte = 0;
std::vector<int> closed;
std::map<int, int> levels, modes;
std::map<int, Motor> motors;
std::vector<std::string> events;
bool begun = false;

void say(const std::string& s) { fwrite(s.data(), 1, s.size(), stdout); }

[[noreturn]] void end(const char* how) {
  say(std::string("── ") + how + "\n");
  for (const std::string& e : events) say(e + "\n");
  for (dad::Stepper* s : dad::board().steppers) {
    Motor& m = motors[s->step_pin];
    say("المحرك " + dad::text((dad::Int)s->step_pin) + ": " + dad::text((dad::Int)m.forward) +
        " نبضة إلى الأمام، و" + dad::text((dad::Int)m.back) + " إلى الخلف، وآخرها عند " +
        dad::text((dad::Int)m.last) + " ميكروثانية\n");
  }
  fflush(stdout);
  exit(0);
}

[[noreturn]] void wrong(const char* why) {
  fprintf(stderr, "خلل في البرنامج المترجم: %s\n", why);
  exit(3);
}

void pass(unsigned long long us) {
  now += us;
  if (now > limit) end("انتهى المشهد");
}

void change(int pin, int level) {
  if (modes[pin] != OUTPUT) wrong("كتابة على رجل ليست مخرجاً");
  const int before = levels[pin];
  if (before == level) return;
  levels[pin] = level;
  bool enable = false;
  for (dad::Stepper* s : dad::board().steppers) {
    if (pin == s->dir_pin) return;
    if (pin == s->enable_pin) enable = true;
    if (pin != s->step_pin) continue;
    if (level == 0) return;
    Motor& m = motors[pin];
    (levels[s->dir_pin] > 0 ? m.forward : m.back)++;
    m.last = now;
    return;
  }
  const std::string p = dad::text((dad::Int)pin);
  std::string what = "الرجل " + p;
  if (enable) {
    what = "المحركات على رجل التفعيل " + p + (level == 0 ? " تعمل" : " حرة");
  } else if (level == 0) {
    what += " مطفأة";
  } else if (level == 255) {
    what += " تعمل";
  } else {
    what += " شدتها " + dad::text((dad::Int)level) + " من " + dad::text((dad::Int)255);
  }
  events.push_back(dad::text((dad::Int)(now / 1000)) + " مللي ثانية: " + what);
}

}  // namespace

unsigned long micros() { return (unsigned long)now; }
unsigned long millis() { return (unsigned long)(now / 1000); }
void delay(uint32_t ms) { pass(ms * 1000ULL); }
void delayMicroseconds(uint32_t us) { pass(us); }
void pinMode(uint8_t pin, uint8_t mode) { modes[pin] = mode; }
void digitalWrite(uint8_t pin, uint8_t level) { change(pin, level == HIGH ? 255 : 0); }
void analogWrite(uint8_t pin, int value) { change(pin, value); }
int digitalRead(uint8_t pin) {
  if (modes[pin] != INPUT_PULLUP) wrong("مفتاح بلا مقاومة رفع");
  bool pressed = false;
  for (const Press& p : presses) pressed |= p.pin == pin && p.from <= now / 1000 && now / 1000 < p.to;
  bool cut = pressed;
  for (int c : closed)
    if (c == pin) cut = !pressed;
  // المفتاح يصل الرجل بالأرضي: المفتوح عادة حين يُضغط، والمغلق عادة حين لا يُضغط.
  return cut ? LOW : HIGH;
}
uint16_t analogRead(uint8_t pin) {
  if (modes[pin] != INPUT) wrong("حساس ليس مدخلاً");
  int value = 0;
  for (const Reading& r : readings)
    if (r.pin == pin && r.from * 1000 <= now) value = r.value;
  return (uint16_t)value;
}
uint32_t analogReadMilliVolts(uint8_t pin) { return (uint32_t)analogRead(pin) * 3300 / 4095; }

void FakeSerial::begin(unsigned long) { begun = true; }
size_t FakeSerial::write(const uint8_t* bytes, size_t size) {
  if (!begun) wrong("طباعة قبل Serial.begin");
  return fwrite(bytes, 1, size, stdout);
}
int FakeSerial::available() {
  if (next_command >= commands.size() || commands[next_command].at * 1000 > now) return 0;
  return (int)(commands[next_command].text.size() - next_byte);
}
int FakeSerial::read() {
  const std::string& text = commands[next_command].text;
  const int c = (unsigned char)text[next_byte++];
  if (next_byte == text.size()) {
    next_command++;
    next_byte = 0;
  }
  return c;
}
void FakeSerial::flush() { end("توقف"); }

int main(int count, char** args) {
  std::vector<std::string> all(args + 1, args + count);
  for (size_t i = 0; i < all.size();) {
    const std::string kind = all[i++];
    auto number = [&] { return atoi(all[i++].c_str()); };
    if (kind == "limit") {
      limit = 1000ULL * number();
    } else if (kind == "closed") {
      closed.push_back(number());
    } else if (kind == "press") {
      const int pin = number(), from = number();
      presses.push_back({pin, (unsigned long long)from, (unsigned long long)number()});
    } else if (kind == "reading") {
      const int pin = number(), value = number();
      readings.push_back({pin, value, (unsigned long long)number()});
    } else if (kind == "command") {
      const int at = number();
      // ويندوز يرسل \r قبل نهاية السطر.
      commands.push_back({all[i++] + "\r\n", (unsigned long long)at});
    } else {
      wrong("مشهد لا نفهمه");
    }
  }
  setup();
  end("انتهى البرنامج");
}
