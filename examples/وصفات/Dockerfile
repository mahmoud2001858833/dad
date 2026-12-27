# syntax=docker/dockerfile:1

# الأمر dad من شيفرته. «source» مكتوب مكانها في compose.yml.
FROM rust:1-slim-trixie AS dad
WORKDIR /dad
COPY --from=source . .
RUN cargo build --release --locked -p dad_cli

# الموقع: الأمر dad وملفاتك، بلا Rust.
FROM debian:trixie-slim
COPY --from=dad /dad/target/release/dad /usr/local/bin/dad
RUN useradd --uid 1000 site && install -d -o site -g site /data
WORKDIR /site
COPY . .
# خطأ في الشيفرة يوقف البناء، ويبقى الموقع القديم يعمل.
RUN dad check موقع.dad
USER site

ENV HOST=0.0.0.0 PORT=8000 DATA_DIR=/data
VOLUME /data
EXPOSE 8000
# ضاد تنهي عملها بهدوء بإشارة Ctrl+C.
STOPSIGNAL SIGINT
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s \
  CMD ["dad", "run", "--code", "من http استورد احصل\nأكد احصل(\"http://127.0.0.1:8000/health\"، المهلة = ٣).ناجح"]
CMD ["dad", "موقع.dad"]
