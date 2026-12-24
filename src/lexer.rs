//! Convierte el texto en fichas (tokens).
use std::cell::RefCell;
use std::collections::HashSet;

/// Nombres internados: viven todo el programa y se copian gratis.
pub type Name = &'static str;

thread_local!(static NAMES: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new()));

pub fn intern(s: &str) -> Name {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(x) = n.get(s) {
            return *x;
        }
        let l: &'static str = Box::leak(s.to_string().into_boxed_str());
        n.insert(l);
        l
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, PartialOrd, Ord)]
pub struct Pos {
    pub file: u16,
    pub col: u16,
    pub line: u32,
}

impl Pos {
    /// La columna siguiente: el nombre que va justo tras un punto.
    pub fn after(self) -> Pos {
        Pos { col: self.col.saturating_add(1), ..self }
    }
}
/// Un error con su mensaje en los dos idiomas.
#[derive(Clone, Debug)]
pub struct Error {
    pub pos: Pos,
    pub es: String,
    pub en: String,
}
pub type R<T> = Result<T, Error>;

#[macro_export]
macro_rules! bail {
    ($pos:expr, $es:literal, $en:literal) => {
        return Err($crate::lexer::Error { pos: $pos, es: format!($es), en: format!($en) })
    };
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Lit(String),
    Expr(Vec<Token>, String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(Name),
    Kw(Name),
    Int(u64),
    Float(f64),
    Char(u32),
    Str(Vec<Part>),
    Sym(&'static str),
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub t: Tok,
    pub pos: Pos,
    /// Hay un salto de línea justo antes: sirve para no necesitar «;».
    pub nl: bool,
}

const KEYWORDS: &[&str] = &[
    "fn", "let", "var", "mut", "move", "if", "else", "match", "while", "loop", "for", "in", "return", "break",
    "continue", "struct", "enum", "impl", "use", "const", "extern", "test", "true", "false", "as", "requires",
    "ensures",
];

// De más largo a más corto, para que gane siempre el más largo.
const SYMS: &[&str] = &[
    "..=", "<<=", ">>=", "+%=", "-%=", "*%=", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=",
    "%=", "&=", "|=", "^=", "..", "<<", ">>", "+%", "-%", "*%", "(", ")", "{", "}", "[", "]", "<", ">", "=", "+", "-",
    "*", "/", "%", "!", "&", "|", "^", ",", ":", ";", ".", "?", "_",
];

pub struct Lexer<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    line: u32,
    line_start: usize,
    file: u16,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str, file: u16) -> Self {
        Lexer { s: src.as_bytes(), src, i: 0, line: 1, line_start: 0, file }
    }

    fn pos(&self) -> Pos {
        let col = self.src.get(self.line_start..self.i).map_or(0, |s| s.chars().count()) + 1;
        Pos { file: self.file, col: col.min(65535) as u16, line: self.line }
    }

    fn at(&self, k: usize) -> u8 {
        *self.s.get(self.i + k).unwrap_or(&0)
    }

    pub fn all(mut self) -> R<Vec<Token>> {
        let mut out = Vec::with_capacity(self.s.len() / 4 + 1);
        loop {
            let t = self.next()?;
            let end = t.t == Tok::Eof;
            out.push(t);
            if end {
                return Ok(out);
            }
        }
    }

    fn next(&mut self) -> R<Token> {
        let mut nl = self.i == 0;
        loop {
            match self.at(0) {
                b'\n' => {
                    nl = true;
                    self.i += 1;
                    self.line += 1;
                    self.line_start = self.i;
                }
                b' ' | b'\t' | b'\r' => self.i += 1,
                b'/' if self.at(1) == b'/' => {
                    while self.i < self.s.len() && self.at(0) != b'\n' {
                        self.i += 1
                    }
                }
                _ => break,
            }
        }
        let pos = self.pos();
        let mk = |t| Ok(Token { t, pos, nl });
        if self.i >= self.s.len() {
            return Ok(Token { t: Tok::Eof, pos, nl: true });
        }
        let c = self.at(0);
        if c.is_ascii_digit() {
            return mk(self.number(pos)?);
        }
        if self.s[self.i..].starts_with(b"\"\"\"") {
            self.i += 3;
            return mk(self.block(pos)?);
        }
        if c == b'"' {
            self.i += 1;
            return mk(self.string(pos)?);
        }
        if c == b'\'' {
            self.i += 1;
            let v = if self.at(0) == b'\\' { self.escape(pos)? } else { self.utf8() };
            if self.at(0) != b'\'' {
                bail!(pos, "falta la comilla de cierre del carácter", "missing closing quote in character literal");
            }
            self.i += 1;
            return mk(Tok::Char(v));
        }
        if c == b'_' && !(self.at(1) == b'_' || self.at(1).is_ascii_alphanumeric()) {
            self.i += 1;
            return mk(Tok::Sym("_"));
        }
        if c == b'_' || c.is_ascii_alphabetic() || c >= 0x80 {
            let start = self.i;
            while self.i < self.s.len() {
                let c = self.at(0);
                if c == b'_' || c.is_ascii_alphanumeric() {
                    self.i += 1
                } else if c >= 0x80 {
                    let ch = self.src[self.i..].chars().next().unwrap();
                    if !ch.is_alphanumeric() {
                        break;
                    }
                    self.i += ch.len_utf8()
                } else {
                    break;
                }
            }
            if self.i == start {
                let ch = self.src[self.i..].chars().next().unwrap();
                bail!(pos, "carácter inesperado «{ch}»", "unexpected character `{ch}`");
            }
            let w = &self.src[start..self.i];
            return mk(match KEYWORDS.iter().find(|k| **k == w) {
                Some(k) => Tok::Kw(k),
                None => Tok::Ident(intern(w)),
            });
        }
        for s in SYMS {
            if self.s[self.i..].starts_with(s.as_bytes()) {
                self.i += s.len();
                return mk(Tok::Sym(s));
            }
        }
        let ch = self.src[self.i..].chars().next().unwrap();
        bail!(pos, "carácter inesperado «{ch}»", "unexpected character `{ch}`")
    }

    fn utf8(&mut self) -> u32 {
        let ch = self.src[self.i..].chars().next().unwrap_or('\0');
        self.i += ch.len_utf8();
        ch as u32
    }

    fn number(&mut self, pos: Pos) -> R<Tok> {
        let radix = match (self.at(0), self.at(1)) {
            (b'0', b'x') => 16,
            (b'0', b'b') => 2,
            _ => 10,
        };
        if radix != 10 {
            self.i += 2;
        }
        let start = self.i;
        while self.at(0) == b'_' || (self.at(0) as char).is_digit(radix) {
            self.i += 1
        }
        let mut float = false;
        if radix == 10 {
            if self.at(0) == b'.' && self.at(1).is_ascii_digit() {
                float = true;
                self.i += 1;
                while self.at(0) == b'_' || self.at(0).is_ascii_digit() {
                    self.i += 1
                }
            }
            let sign = matches!(self.at(1), b'+' | b'-') as usize;
            if matches!(self.at(0), b'e' | b'E') && self.at(1 + sign).is_ascii_digit() {
                float = true;
                self.i += 1 + sign;
                while self.at(0).is_ascii_digit() {
                    self.i += 1
                }
            }
        }
        let txt: String = self.src[start..self.i].chars().filter(|c| *c != '_').collect();
        if float {
            return Ok(Tok::Float(txt.parse().unwrap()));
        }
        match u64::from_str_radix(&txt, radix) {
            Ok(v) => Ok(Tok::Int(v)),
            Err(_) => bail!(pos, "el número no cabe en 64 bits", "number does not fit in 64 bits"),
        }
    }

    fn escape(&mut self, pos: Pos) -> R<u32> {
        self.i += 1;
        let c = self.at(0);
        self.i += 1;
        Ok(match c {
            b'n' => 10,
            b't' => 9,
            b'r' => 13,
            b'0' => 0,
            b'\\' | b'"' | b'\'' | b'{' | b'}' => c as u32,
            b'u' if self.at(0) == b'{' => {
                self.i += 1;
                let st = self.i;
                while self.at(0).is_ascii_hexdigit() {
                    self.i += 1
                }
                let v = u32::from_str_radix(&self.src[st..self.i], 16).ok().filter(|v| char::from_u32(*v).is_some());
                if self.at(0) != b'}' || v.is_none() {
                    bail!(pos, "código \\u{{...}} no válido", "invalid \\u{{...}} escape");
                }
                self.i += 1;
                v.unwrap()
            }
            _ => bail!(pos, "secuencia de escape desconocida", "unknown escape sequence"),
        })
    }

    /// Lo que va entre llaves dentro de un texto, hasta la que lo cierra.
    fn hole(&mut self, pos: Pos) -> R<Part> {
        let (mut toks, mut depth, mut spec) = (vec![], 0, String::new());
        loop {
            let t = self.next()?;
            match t.t {
                Tok::Eof => bail!(pos, "falta «}}» en el texto", "missing `}}` in string"),
                Tok::Sym("(") | Tok::Sym("[") | Tok::Sym("{") => depth += 1,
                Tok::Sym("}") if depth == 0 => break,
                Tok::Sym(")") | Tok::Sym("]") | Tok::Sym("}") => depth -= 1,
                Tok::Sym(":") if depth == 0 => {
                    while self.i < self.s.len() && self.at(0) != b'}' && self.at(0) != b'"' {
                        spec.push(self.at(0) as char);
                        self.i += 1
                    }
                    continue;
                }
                _ => {}
            }
            toks.push(t);
        }
        toks.push(Token { t: Tok::Eof, pos: self.pos(), nl: true });
        Ok(Part::Expr(toks, spec))
    }

    /// Un texto de varias líneas, entre `"""`. Todo vale tal cual menos `{{valor}}`. Se quita el
    /// sangrado común y los saltos de línea de los extremos.
    fn block(&mut self, pos: Pos) -> R<Tok> {
        let Some(len) = self.src[self.i..].find("\"\"\"") else {
            bail!(pos, "falta \"\"\" para cerrar el texto", "missing \"\"\" to close the text");
        };
        let (mut end, text) = (self.i + len, &self.src[self.i..self.i + len]);
        let blank = |l: &str| l.trim_matches([' ', '\t', '\r']).is_empty();
        let indent = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
        let whole = text.split_once('\n').is_some_and(|(first, _)| blank(first));
        let mut strip = 0;
        if whole {
            let n = text.matches('\n').count();
            strip = text.split('\n').enumerate().skip(1).filter(|(k, l)| *k == n || !blank(l)).map(|(_, l)| indent(l)).min().unwrap_or(0);
            self.i += text.find('\n').unwrap();
        }
        let close = end + 3;
        // La última línea, si solo lleva las comillas, no cuenta.
        if let Some(k) = text.rfind('\n').filter(|k| blank(&text[*k..].replace('\n', ""))) {
            end -= text.len() - k;
        }
        let (mut parts, mut lit) = (vec![], String::new());
        let mut first = whole;
        while self.i < end {
            match self.at(0) {
                b'\n' => {
                    self.i += 1;
                    self.line += 1;
                    self.line_start = self.i;
                    if !std::mem::take(&mut first) {
                        lit.push('\n');
                    }
                    let mut k = 0;
                    while k < strip && self.i < end && matches!(self.at(0), b' ' | b'\t') {
                        self.i += 1;
                        k += 1;
                    }
                }
                b'\r' if self.at(1) == b'\n' => self.i += 1,
                b'{' if self.at(1) == b'{' => {
                    self.i += 2;
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    let at = self.pos();
                    parts.push(self.hole(at)?);
                    if self.at(0) != b'}' || self.i >= end {
                        bail!(at, "en un texto de varias líneas los valores van así: {{{{valor}}}}", "in a multi-line text values go like this: {{{{value}}}}");
                    }
                    self.i += 1;
                }
                _ => {
                    let v = self.utf8();
                    lit.push(char::from_u32(v).unwrap())
                }
            }
        }
        while self.i < close {
            if self.at(0) == b'\n' {
                self.line += 1;
                self.line_start = self.i + 1;
            }
            self.i += 1;
        }
        if !lit.is_empty() || parts.is_empty() {
            parts.push(Part::Lit(lit));
        }
        Ok(Tok::Str(parts))
    }

    fn string(&mut self, pos: Pos) -> R<Tok> {
        let mut parts = vec![];
        let mut lit = String::new();
        loop {
            if self.i >= self.s.len() || self.at(0) == b'\n' {
                bail!(pos, "falta la comilla que cierra el texto (si ocupa varias líneas, va entre \"\"\")", "unterminated string (use \"\"\" for several lines)");
            }
            match self.at(0) {
                b'"' => {
                    self.i += 1;
                    break;
                }
                b'\\' => {
                    let v = self.escape(pos)?;
                    lit.push(char::from_u32(v).unwrap())
                }
                b'{' if self.at(1) == b'{' => {
                    self.i += 2;
                    lit.push('{')
                }
                b'}' if self.at(1) == b'}' => {
                    self.i += 2;
                    lit.push('}')
                }
                b'}' => bail!(self.pos(), "«}}» suelto: escribe «}}}}»", "stray `}}`: write `}}}}`"),
                b'{' => {
                    self.i += 1;
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(self.hole(pos)?);
                }
                _ => {
                    let v = self.utf8();
                    lit.push(char::from_u32(v).unwrap())
                }
            }
        }
        if !lit.is_empty() || parts.is_empty() {
            parts.push(Part::Lit(lit));
        }
        Ok(Tok::Str(parts))
    }
}
