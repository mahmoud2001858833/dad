//! قراءة WebSocket (RFC 6455): إطارات الزائر تصبح رسائل كاملة.

use crate::live::{Message, Socket, BINARY, CLOSE, PING, PONG, TEXT};
use crate::server::Pace;
use std::io::{ErrorKind, Read};
use std::time::Duration;

const NORMAL: u16 = 1000;
const PROTOCOL: u16 = 1002;
const NOT_TEXT: u16 = 1007;
const TOO_BIG: u16 = 1009;
/// انقطع بلا وداع. لا يُرسل هذا الرقم.
const LOST: u16 = 1006;

/// ما يضاف إلى مفتاح الزائر ليعرف أننا فهمنا طلبه. من المواصفة.
const MAGIC: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// جواب المصافحة، أو None إن لم يكن المفتاح صالحاً.
pub fn accept(key: &str) -> Option<String> {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    use sha1::Digest;
    let known = STANDARD.decode(key).is_ok_and(|k| k.len() == 16);
    known.then(|| STANDARD.encode(sha1::Sha1::digest(format!("{key}{MAGIC}"))))
}

pub struct Frames<S> {
    pub stream: S,
    /// ما وصل ولم نستعمله.
    pub rest: Vec<u8>,
    /// أكبر رسالة.
    pub most: u64,
    pub wait: Duration,
}

struct Head {
    end: bool,
    op: u8,
    len: usize,
    mask: [u8; 4],
}

impl<S: Read> Frames<S> {
    /// يقرأ حتى ينتهي المقبس، ثم يغلقه من جهتنا.
    pub fn run(&mut self, socket: &Socket) {
        let code = self.all(socket).err().unwrap_or(NORMAL);
        match code {
            LOST => {
                socket.out.end();
                socket.finish();
            }
            code => socket.close(code, ""),
        }
    }

    fn all(&mut self, socket: &Socket) -> Result<(), u16> {
        // رسالة وصل أولها: نوعها، وما وصل منها.
        let mut open: Option<u8> = None;
        let mut whole = vec![];
        loop {
            let h = self.head(socket, whole.len())?;
            let mut pace = Pace::new(self.wait);
            self.fill(h.len, &mut pace)?;
            let after = self.rest.split_off(h.len);
            let mut body = std::mem::replace(&mut self.rest, after);
            for (b, m) in body.iter_mut().zip(h.mask.iter().cycle()) {
                *b ^= m;
            }
            match h.op {
                CLOSE => return Err(goodbye(&body)),
                PING => {
                    socket.send(PONG, &body);
                    continue;
                }
                PONG => continue,
                0 if open.is_none() => return Err(PROTOCOL),
                0 => {}
                _ if open.is_some() => return Err(PROTOCOL),
                op => open = Some(op),
            }
            match whole.is_empty() {
                true => whole = body,
                false => whole.extend_from_slice(&body),
            }
            if !h.end {
                continue;
            }
            let whole = std::mem::take(&mut whole);
            let message = match open.take() {
                Some(TEXT) => Message::Text(String::from_utf8(whole).map_err(|_| NOT_TEXT)?),
                _ => Message::Bytes(whole),
            };
            if !socket.deliver(message) {
                return Err(NORMAL);
            }
        }
    }

    /// `before` ما وصل من الرسالة نفسها في إطارات سابقة.
    fn head(&mut self, socket: &Socket, before: usize) -> Result<Head, u16> {
        // بين الإطارات قد يسكت الزائر ساعات. نسأله إن كان موجوداً.
        let mut asked = false;
        while self.rest.is_empty() {
            match self.more() {
                Ok(0) => return Err(LOST),
                Ok(_) => {}
                Err(ErrorKind::WouldBlock | ErrorKind::TimedOut) if !asked => {
                    asked = true;
                    if !socket.send(PING, b"") {
                        return Err(LOST);
                    }
                }
                Err(_) => return Err(LOST),
            }
        }
        let mut pace = Pace::new(self.wait);
        self.fill(2, &mut pace)?;
        let (a, b) = (self.rest[0], self.rest[1]);
        let (end, op) = (a & 0x80 != 0, a & 0x0f);
        let known = matches!(op, 0 | TEXT | BINARY | CLOSE | PING | PONG);
        let control = op >= 8;
        let short = b & 0x7f;
        // الزائر يقنّع كل إطار، ولا إضافات اتفقنا عليها.
        if a & 0x70 != 0 || b & 0x80 == 0 || !known || (control && (!end || short > 125)) {
            return Err(PROTOCOL);
        }
        let wide = match short {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        self.fill(2 + wide + 4, &mut pace)?;
        let len = match wide {
            0 => u64::from(short),
            _ => self.rest[2..2 + wide]
                .iter()
                .fold(0, |n, b| n << 8 | u64::from(*b)),
        };
        if len > self.most.saturating_sub(before as u64) && !control {
            return Err(TOO_BIG);
        }
        let mut mask = [0; 4];
        mask.copy_from_slice(&self.rest[2 + wide..6 + wide]);
        self.rest.drain(..6 + wide);
        Ok(Head {
            end,
            op,
            len: len as usize,
            mask,
        })
    }

    fn more(&mut self) -> Result<usize, ErrorKind> {
        let mut chunk = [0; 8 << 10];
        loop {
            match self.stream.read(&mut chunk) {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.kind()),
                Ok(n) => {
                    self.rest.extend_from_slice(&chunk[..n]);
                    return Ok(n);
                }
            }
        }
    }

    fn fill(&mut self, n: usize, pace: &mut Pace) -> Result<(), u16> {
        while self.rest.len() < n {
            match self.more() {
                Ok(got @ 1..) if !pace.late(got) => {}
                _ => return Err(LOST),
            }
        }
        Ok(())
    }
}

/// بماذا نرد على وداع الزائر.
fn goodbye(body: &[u8]) -> u16 {
    match body {
        [] => NORMAL,
        [a, b, why @ ..] if std::str::from_utf8(why).is_ok() => {
            match u16::from_be_bytes([*a, *b]) {
                code @ (1000..=1003 | 1007..=1014 | 3000..=4999) => code,
                _ => PROTOCOL,
            }
        }
        _ => PROTOCOL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::Next;

    fn frame(first: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![first];
        match payload.len() {
            n @ 0..=125 => out.push(0x80 | n as u8),
            n => {
                out.push(0x80 | 126);
                out.extend((n as u16).to_be_bytes());
            }
        }
        let mask = [1, 2, 3, 250];
        out.extend(mask);
        out.extend(payload.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        out
    }

    /// (ما وصل، ما أرسلناه).
    fn talk(bytes: &[u8]) -> (Vec<String>, Vec<Vec<u8>>) {
        let socket = Socket::default();
        let mut f = Frames {
            stream: bytes,
            rest: vec![],
            most: 300,
            wait: Duration::from_secs(5),
        };
        f.run(&socket);
        let mut got = vec![];
        while let Some(Some(m)) = socket.take() {
            got.push(match m {
                Message::Text(s) => s,
                Message::Bytes(b) => format!("{b:?}"),
            });
        }
        let mut sent = vec![];
        while let Next::Piece(p) = socket.out.next(Duration::ZERO) {
            sent.push(p.to_vec());
        }
        (got, sent)
    }

    #[test]
    fn the_handshake_of_the_standard() {
        let got = accept("dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(got.as_deref(), Some("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));
        assert_eq!(accept("قصير"), None);
        assert_eq!(accept("YWJj"), None);
    }

    #[test]
    fn whole_messages() {
        let long = "ط".repeat(100);
        let word = "مرحبا".as_bytes();
        let all = [
            frame(0x81, word),
            frame(0x82, &[1, 2]),
            // رسالة مقسومة في وسط حرف، وبينها سؤال.
            frame(0x01, &word[..3]),
            frame(0x89, b"hi"),
            frame(0x80, &word[3..]),
            frame(0x81, b""),
            frame(0x81, long.as_bytes()),
            frame(0x88, &1001u16.to_be_bytes()),
            frame(0x81, b"late"),
        ]
        .concat();
        let (got, sent) = talk(&all);
        assert_eq!(got, ["مرحبا", "[1, 2]", "مرحبا", "", &long]);
        assert_eq!(sent, [vec![0x8a, 2, b'h', b'i'], vec![0x88, 2, 3, 233]]);
    }

    #[test]
    fn bad_frames_end_it() {
        let closed = |code: u16| vec![[&[0x88, 2][..], &code.to_be_bytes()].concat()];
        let mut unmasked = frame(0x81, b"");
        unmasked[1] = 0;
        for (bytes, code) in [
            (unmasked, 1002),
            (frame(0xc1, b"a"), 1002),
            (frame(0x83, b"a"), 1002),
            (frame(0x80, b"a"), 1002),
            ([frame(0x01, b"a"), frame(0x81, b"b")].concat(), 1002),
            (frame(0x09, b"a"), 1002),
            (frame(0x89, &[0; 126]), 1002),
            (frame(0x88, &[3]), 1002),
            (frame(0x88, &1005u16.to_be_bytes()), 1002),
            (frame(0x81, &[0xff]), 1007),
            (frame(0x81, &[b'a'; 301]), 1009),
            (
                [frame(0x01, &[b'a'; 200]), frame(0x80, &[b'a'; 101])].concat(),
                1009,
            ),
            (
                vec![
                    0x81, 0xff, 0xff, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0,
                ],
                1009,
            ),
        ] {
            assert_eq!(talk(&bytes), (vec![], closed(code)), "{bytes:?}");
        }
        // انقطع: لا وداع.
        for bytes in [vec![], vec![0x81], frame(0x81, b"abc")[..7].to_vec()] {
            assert_eq!(talk(&bytes), (vec![], vec![]), "{bytes:?}");
        }
    }
}
