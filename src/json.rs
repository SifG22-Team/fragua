//! JSON, lo justo para hablar con los editores.
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Json>),
    Obj(Vec<(String, Json)>),
}
pub const NULL: Json = Json::Null;

impl Json {
    pub fn parse(s: &str) -> Option<Json> {
        let mut p = Reader { s: s.as_bytes(), i: 0, deep: 0 };
        let v = p.value()?;
        p.space();
        (p.i == p.s.len()).then_some(v)
    }
    /// Campo de un objeto; null si no está.
    pub fn get(&self, k: &str) -> &Json {
        match self {
            Json::Obj(v) => v.iter().find(|f| f.0 == k).map_or(&NULL, |f| &f.1),
            _ => &NULL,
        }
    }
    pub fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }
    pub fn int(&self) -> Option<usize> {
        if let Json::Num(n) = self { Some(*n as usize) } else { None }
    }
    pub fn list(&self) -> &[Json] {
        if let Json::List(v) = self { v } else { &[] }
    }
}
impl From<&str> for Json {
    fn from(s: &str) -> Json {
        Json::Str(s.into())
    }
}
impl From<String> for Json {
    fn from(s: String) -> Json {
        Json::Str(s)
    }
}
impl From<usize> for Json {
    fn from(n: usize) -> Json {
        Json::Num(n as f64)
    }
}
impl From<bool> for Json {
    fn from(b: bool) -> Json {
        Json::Bool(b)
    }
}
impl From<Vec<Json>> for Json {
    fn from(v: Vec<Json>) -> Json {
        Json::List(v)
    }
}
/// `obj! { "clave": valor, ... }`
#[macro_export]
macro_rules! obj {
    ($($k:literal: $v:expr),* $(,)?) => { $crate::json::Json::Obj(vec![$(($k.to_string(), $crate::json::Json::from($v))),*]) };
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fn text(f: &mut fmt::Formatter, s: &str) -> fmt::Result {
            f.write_str("\"")?;
            for c in s.chars() {
                match c {
                    '"' => f.write_str("\\\"")?,
                    '\\' => f.write_str("\\\\")?,
                    '\n' => f.write_str("\\n")?,
                    c if (c as u32) < 32 => write!(f, "\\u{:04x}", c as u32)?,
                    c => write!(f, "{c}")?,
                }
            }
            f.write_str("\"")
        }
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Num(n) => write!(f, "{n}"),
            Json::Str(s) => text(f, s),
            Json::List(v) => {
                f.write_str("[")?;
                for (i, x) in v.iter().enumerate() {
                    write!(f, "{}{x}", if i > 0 { "," } else { "" })?;
                }
                f.write_str("]")
            }
            Json::Obj(v) => {
                f.write_str("{")?;
                for (i, (k, x)) in v.iter().enumerate() {
                    f.write_str(if i > 0 { "," } else { "" })?;
                    text(f, k)?;
                    write!(f, ":{x}")?;
                }
                f.write_str("}")
            }
        }
    }
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
    deep: u32,
}
impl Reader<'_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let ok = self.s.get(self.i) == Some(&c);
        self.i += ok as usize;
        ok
    }
    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.s[self.i..].starts_with(w.as_bytes()).then(|| {
            self.i += w.len();
            v
        })
    }
    fn value(&mut self) -> Option<Json> {
        self.space();
        self.deep += 1;
        if self.deep > 200 {
            return None;
        }
        let v = match *self.s.get(self.i)? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => self.text().map(Json::Str),
            b'[' => {
                self.i += 1;
                let mut v = vec![];
                if !self.eat(b']') {
                    loop {
                        v.push(self.value()?);
                        if !self.eat(b',') {
                            break;
                        }
                    }
                    if !self.eat(b']') {
                        return None;
                    }
                }
                Some(Json::List(v))
            }
            b'{' => {
                self.i += 1;
                let mut v = vec![];
                if !self.eat(b'}') {
                    loop {
                        self.space();
                        let k = self.text()?;
                        if !self.eat(b':') {
                            return None;
                        }
                        v.push((k, self.value()?));
                        if !self.eat(b',') {
                            break;
                        }
                    }
                    if !self.eat(b'}') {
                        return None;
                    }
                }
                Some(Json::Obj(v))
            }
            _ => {
                let from = self.i;
                while self.s.get(self.i).is_some_and(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok().map(Json::Num)
            }
        };
        self.deep -= 1;
        v
    }
    fn hex(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
    fn text(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = vec![];
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.s.get(self.i)?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut n = self.hex()?;
                            // Los emojis llegan partidos en dos.
                            if (0xD800..0xDC00).contains(&n) && self.s[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                n = 0x10000 + ((n - 0xD800) << 10) + self.hex()?.wrapping_sub(0xDC00) % 0x400;
                            }
                            char::from_u32(n).unwrap_or('\u{fffd}')
                        }
                        e => e as char,
                    };
                    out.extend(ch.encode_utf8(&mut [0; 4]).bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let s = r#" {"a": [1, -2.5, true, null, {}], "b\n": "ñ \"x\" \\ \ud83d\ude00 \u0001", "c": []} "#;
        let v = Json::parse(s).unwrap();
        assert_eq!(v.get("a").list()[1], Json::Num(-2.5));
        assert_eq!(v.get("b\n").str(), Some("ñ \"x\" \\ 😀 \u{1}"));
        assert_eq!(Json::parse(&v.to_string()), Some(v));
        for bad in ["", "{", "[1,]", "{\"a\"}", "\"x", "[1] 2", "{\"a\":1,}", "tru", "\"\\u12\"", "\\"] {
            assert_eq!(Json::parse(bad), None, "{bad}");
        }
        assert_eq!(Json::parse(&"[".repeat(100_000)), None);
    }
}
