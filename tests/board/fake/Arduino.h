// لوحة وهمية: ما يستعمله dad_board.h من أردوينو، بساعة لا تنتظر. انظر crates/dad_cli/tests/board.rs.
#pragma once

#include <stddef.h>
#include <stdint.h>

#define HIGH 0x1
#define LOW 0x0
#define INPUT 0x01
#define OUTPUT 0x03
#define INPUT_PULLUP 0x05

// ما تعرّفه أردوينو بـ #define، فلا يصلح اسماً في برنامجنا.
#define F(text) text
#define B1 1
#define sq(x) ((x) * (x))
#define radians(deg) ((deg) * 0.017453292519943295)
#define degrees(rad) ((rad) * 57.29577951308232)
#define bit(b) (1UL << (b))
#define constrain(x, low, high) ((x) < (low) ? (low) : ((x) > (high) ? (high) : (x)))
#define interrupts()
#define word(...) makeWord(__VA_ARGS__)

unsigned long micros();
unsigned long millis();
void delay(uint32_t ms);
void delayMicroseconds(uint32_t us);
void pinMode(uint8_t pin, uint8_t mode);
void digitalWrite(uint8_t pin, uint8_t level);
int digitalRead(uint8_t pin);
uint16_t analogRead(uint8_t pin);
uint32_t analogReadMilliVolts(uint8_t pin);
void analogWrite(uint8_t pin, int value);

struct FakeSerial {
  void begin(unsigned long baud);
  size_t write(const uint8_t* bytes, size_t size);
  int available();
  int read();
  void flush();
};
extern FakeSerial Serial;
