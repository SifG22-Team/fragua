//! Árbol sintáctico y analizador.
use crate::bail;
use crate::lexer::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Mode {
    Read,
    Mut,
    Move,
}

#[derive(Clone, Debug)]
pub enum TypeE {
    Name(Pos, Name, Vec<TypeE>),
    Slice(Box<TypeE>),
    Ref(Box<TypeE>),
    RefMut(Box<TypeE>),
    Tuple(Vec<TypeE>),
    Fn(Vec<(Mode, TypeE)>, Box<TypeE>, Par),
}

/// Cómo puede ejecutar una función la que recibe como argumento.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Par {
    /// De una en una.
    #[default]
    No,
    /// Una sola vez, pero a la vez que otras (solo en std).
    Once,
    /// Muchas veces a la vez, en varios hilos.
    Many,
}

#[derive(Clone, Debug)]
pub struct Pat {
    pub pos: Pos,
    pub k: P,
}
#[derive(Clone, Debug)]
pub enum P {
    Wild,
    Bind(Name),
    Int(i128),
    Char(u32),
    Bool(bool),
    Str(String),
    Range(i128, i128, bool),
    Variant(Option<Name>, Name, Vec<Pat>),
    Tuple(Vec<Pat>),
    Or(Vec<Pat>),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub mode: Mode,
    pub e: Expr,
}
#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}
#[derive(Clone, Debug)]
pub enum FPart {
    Lit(Rc<str>),
    Expr(Expr, String),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub pos: Pos,
    pub k: E,
}
pub type BE = Box<Expr>;
#[derive(Clone, Debug)]
pub enum E {
    Int(u64),
    Float(f64),
    Bool(bool),
    Char(u32),
    Str(Rc<str>),
    Fmt(Vec<FPart>),
    Name(Name, Vec<TypeE>),
    Field(BE, Name, Vec<TypeE>),
    Index(BE, BE),
    Range(Option<BE>, Option<BE>, bool),
    Call(BE, Vec<Arg>),
    Neg(BE),
    Not(BE),
    Bin(&'static str, BE, BE),
    Cast(BE, TypeE, bool),
    AddrOf(BE),
    Try(BE),
    Struct(Name, Vec<TypeE>, Vec<(Name, Expr)>),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    Fill(BE, BE),
    If(BE, BE, Option<BE>),
    Match(Mode, BE, Vec<Arm>),
    Block(Vec<Expr>),
    While(BE, BE),
    Loop(BE),
    For(bool, Pat, BE, BE),
    /// `all i in 0..n { … }` y, con `true`, `any i in 0..n { … }`.
    Quant(bool, Pat, BE, BE),
    Closure(Vec<Name>, Rc<Expr>),
    Return(Option<BE>),
    Break,
    Continue,
    Assign(BE, BE),
    OpAssign(&'static str, BE, BE),
    Let { pat: Pat, mutable: bool, ty: Option<TypeE>, init: BE, els: Option<BE> },
    /// Llama a una función de C con los parámetros de la función donde está.
    Foreign(Name),
}
/// Una función de C: de qué librería sale (ninguna: la estándar de C) y cómo se llama allí.
#[derive(Clone, Copy, Debug)]
pub struct Foreign {
    pub lib: Option<Name>,
    pub sym: Name,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    pub mode: Mode,
    pub ty: TypeE,
    pub pos: Pos,
}
#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: Name,
    pub pos: Pos,
    pub generics: Vec<Name>,
    pub params: Vec<Param>,
    pub ret: TypeE,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Option<Expr>,
    pub self_ty: Option<TypeE>,
    pub is_std: bool,
    pub is_test: bool,
    pub c: Option<Foreign>,
}
impl std::fmt::Display for TypeE {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let list = |v: &[TypeE]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", ");
        match self {
            TypeE::Name(_, n, a) if a.is_empty() => write!(f, "{n}"),
            TypeE::Name(_, n, a) => write!(f, "{n}<{}>", list(a)),
            TypeE::Slice(t) => write!(f, "[{t}]"),
            TypeE::Ref(t) => write!(f, "&{t}"),
            TypeE::RefMut(t) => write!(f, "&mut {t}"),
            TypeE::Tuple(v) => write!(f, "({})", list(v)),
            TypeE::Fn(ps, r, par) => {
                let ps: Vec<String> = ps.iter().map(|(m, t)| format!("{}{t}", m.word())).collect();
                let word = match par {
                    Par::No => "",
                    Par::Once => "once ",
                    Par::Many => "par ",
                };
                write!(f, "{word}fn({})", ps.join(", "))?;
                if matches!(&**r, TypeE::Tuple(v) if v.is_empty()) { Ok(()) } else { write!(f, " -> {r}") }
            }
        }
    }
}
impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Read => "",
            Mode::Mut => "mut ",
            Mode::Move => "move ",
        }
    }
}
impl FnDecl {
    /// La primera línea, como se escribiría a mano.
    pub fn signature(&self) -> String {
        let ps: Vec<String> = self
            .params
            .iter()
            .map(|p| if p.name == "self" { format!("{}self", p.mode.word()) } else { format!("{}{}: {}", p.mode.word(), p.name, p.ty) })
            .collect();
        // Los tipos del `impl` ya se ven en el valor sobre el que se llama.
        let own = self.self_ty.as_ref().map_or(String::new(), |t| t.to_string());
        let g: Vec<Name> = self.generics.iter().copied().filter(|g| !own.split(|c: char| !c.is_alphanumeric()).any(|w| w == *g)).collect();
        let g = if g.is_empty() { String::new() } else { format!("<{}>", g.join(", ")) };
        let ret = if matches!(&self.ret, TypeE::Tuple(v) if v.is_empty()) { String::new() } else { format!(" -> {}", self.ret) };
        format!("fn {}{g}({}){ret}", self.name, ps.join(", "))
    }
}

/// El método que dice si un struct cumple lo suyo. Es una palabra reservada: nadie puede llamarlo.
pub const LAW: Name = "requires";
#[derive(Clone, Debug)]
pub struct AdtDecl {
    pub name: Name,
    pub pos: Pos,
    pub generics: Vec<Name>,
    pub is_enum: bool,
    /// Un struct tiene una sola «variante».
    pub variants: Vec<(Name, Vec<(Name, TypeE)>)>,
    /// Los campos de los que habla su `requires`, que lo calcula el método del mismo nombre.
    pub law: Option<Vec<u32>>,
    /// No lo ha escrito nadie: es una suposición que se está comprobando (ver discover.rs).
    pub guessed: bool,
}
#[derive(Debug, Default)]
pub struct Module {
    pub fns: Vec<Rc<FnDecl>>,
    pub adts: Vec<Rc<AdtDecl>>,
    pub consts: Vec<(Name, Pos, Option<TypeE>, Rc<Expr>)>,
    pub uses: Vec<(Name, Pos)>,
}

pub struct Parser {
    t: Vec<Token>,
    i: usize,
    /// Dentro de paréntesis los saltos de línea no terminan la expresión.
    depth: u32,
    no_struct: bool,
    is_std: bool,
    /// Dentro de un `extern`: de qué librería.
    ext: Option<Option<Name>>,
    /// Cuántas cosas hay abiertas, unas dentro de otras.
    nest: u32,
}

fn unit() -> TypeE {
    TypeE::Tuple(vec![])
}

pub fn parse(src: &str, file: u16, is_std: bool) -> R<Module> {
    let t = Lexer::new(src, file).all()?;
    let mut p = Parser { t, i: 0, depth: 0, no_struct: false, is_std, ext: None, nest: 0 };
    let mut m = Module::default();
    while *p.peek() != Tok::Eof {
        p.item(&mut m)?;
    }
    Ok(m)
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Ident(n) | Tok::Kw(n) => format!("«{n}»"),
        Tok::Sym(s) => format!("«{s}»"),
        Tok::Int(v) => format!("«{v}»"),
        Tok::Float(v) => format!("«{v}»"),
        Tok::Char(_) => "'…'".into(),
        Tok::Str(_) => "\"…\"".into(),
        Tok::Eof => "EOF".into(),
    }
}

/// Supone que el struct `a` cumple siempre lo que dice `text`, como si lo llevara escrito.
pub fn suppose(m: &mut Module, a: usize, text: &str, file: u16) -> R<()> {
    let t = Lexer::new(text, file).all()?;
    let mut p = Parser { t, i: 0, depth: 0, no_struct: false, is_std: false, ext: None, nest: 0 };
    let d = &m.adts[a];
    if let Some((f, law)) = p.law(d.name, &d.generics, &d.variants[0].1)? {
        m.fns.push(Rc::new(f));
        if let Some(d) = Rc::get_mut(&mut m.adts[a]) {
            (d.law, d.guessed) = (Some(law), true);
        }
    }
    Ok(())
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.t[self.i].t
    }
    fn peek_at(&self, k: usize) -> &Tok {
        &self.t[(self.i + k).min(self.t.len() - 1)].t
    }
    fn pos(&self) -> Pos {
        self.t[self.i].pos
    }
    fn nl(&self) -> bool {
        self.t[self.i].nl && self.depth == 0
    }
    fn bump(&mut self) -> Tok {
        let t = self.t[self.i].t.clone();
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
        t
    }
    fn is(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Sym(x) if *x == s)
    }
    fn is_kw(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Kw(x) if *x == s)
    }
    fn eat(&mut self, s: &str) -> bool {
        let r = self.is(s);
        if r {
            self.bump();
        }
        r
    }
    fn eat_kw(&mut self, s: &str) -> bool {
        let r = self.is_kw(s);
        if r {
            self.bump();
        }
        r
    }
    fn expect(&mut self, s: &str) -> R<()> {
        if s == ">" && self.is(">>") {
            self.t[self.i].t = Tok::Sym(">");
            return Ok(());
        }
        if self.eat(s) {
            return Ok(());
        }
        let f = show(self.peek());
        bail!(self.pos(), "esperaba «{s}» y he encontrado {f}", "expected `{s}`, found {f}")
    }
    fn ident(&mut self) -> R<Name> {
        if let Tok::Ident(n) = *self.peek() {
            self.bump();
            return Ok(n);
        }
        let f = show(self.peek());
        bail!(self.pos(), "esperaba un nombre y he encontrado {f}", "expected a name, found {f}")
    }

    /// Lista separada por comas hasta `end`, con coma final opcional.
    fn list<T>(&mut self, end: &str, mut f: impl FnMut(&mut Self) -> R<T>) -> R<Vec<T>> {
        let (d, ns) = (self.depth, self.no_struct);
        self.depth += 1;
        self.no_struct = false;
        let mut v = vec![];
        while !self.is(end) && !(end == ">" && self.is(">>")) {
            v.push(f(self)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(end)?;
        self.depth = d;
        self.no_struct = ns;
        Ok(v)
    }

    fn generics(&mut self) -> R<Vec<Name>> {
        if self.eat("<") {
            self.list(">", |p| p.ident())
        } else {
            Ok(vec![])
        }
    }

    fn item(&mut self, m: &mut Module) -> R<()> {
        let pos = self.pos();
        match *self.peek() {
            Tok::Kw("use") => {
                self.bump();
                let mut path = self.ident()?.to_string();
                while self.eat("/") {
                    path = format!("{path}/{}", self.ident()?);
                }
                m.uses.push((intern(&path), pos));
            }
            Tok::Kw("fn") => m.fns.push(Rc::new(self.func(&[], None)?)),
            Tok::Kw("extern") if self.is_std => {
                self.bump();
                m.fns.push(Rc::new(self.func(&[], None)?))
            }
            Tok::Kw("extern") => {
                self.bump();
                let lib = self.text()?;
                if self.eat("{") {
                    while !self.is("}") {
                        m.fns.push(Rc::new(self.foreign(lib)?));
                    }
                    self.expect("}")?;
                } else {
                    m.fns.push(Rc::new(self.foreign(lib)?));
                }
            }
            Tok::Kw("test") => {
                self.bump();
                let name = match self.bump() {
                    Tok::Str(v) if v.len() == 1 => match &v[0] {
                        Part::Lit(s) => intern(s),
                        _ => "test",
                    },
                    _ => bail!(pos, "escribe: test \"nombre\" {{ ... }}", "write: test \"name\" {{ ... }}"),
                };
                // Con parámetros, la prueba vale para todos los valores.
                let params = if self.eat("(") {
                    self.list(")", |p| {
                        let (pos, mode, name) = (p.pos(), p.mode(), p.ident()?);
                        p.expect(":")?;
                        Ok(Param { name, mode, ty: p.ty()?, pos })
                    })?
                } else {
                    vec![]
                };
                let mut requires = vec![];
                while self.eat_kw("requires") {
                    requires.push(self.cond()?);
                }
                let body = Some(self.block()?);
                m.fns.push(Rc::new(FnDecl {
                    name, pos, generics: vec![], params, ret: unit(), requires, ensures: vec![],
                    body, self_ty: None, is_std: false, is_test: true, c: None,
                }));
            }
            Tok::Kw("const") => {
                self.bump();
                let n = self.ident()?;
                let ty = if self.eat(":") { Some(self.ty()?) } else { None };
                self.expect("=")?;
                m.consts.push((n, pos, ty, Rc::new(self.expr()?)));
            }
            Tok::Kw("struct") => {
                self.bump();
                let name = self.ident()?;
                let generics = self.generics()?;
                let fields = if self.eat("{") { self.fields()? } else { vec![] };
                let law = self.law(name, &generics, &fields)?.map(|(f, law)| {
                    m.fns.push(Rc::new(f));
                    law
                });
                m.adts.push(Rc::new(AdtDecl { name, pos, generics, is_enum: false, variants: vec![(name, fields)], law, guessed: false }));
            }
            Tok::Kw("enum") => {
                self.bump();
                let name = self.ident()?;
                let generics = self.generics()?;
                self.expect("{")?;
                let mut variants = vec![];
                while !self.is("}") {
                    let v = self.ident()?;
                    let mut n = 0;
                    let fs = if self.eat("(") {
                        self.list(")", |p| {
                            n += 1;
                            Ok((intern(&(n - 1).to_string()), p.ty()?))
                        })?
                    } else {
                        vec![]
                    };
                    variants.push((v, fs));
                    self.eat(",");
                }
                self.expect("}")?;
                m.adts.push(Rc::new(AdtDecl { name, pos, generics, is_enum: true, variants, law: None, guessed: false }));
            }
            Tok::Kw("impl") => {
                self.bump();
                let g = self.generics()?;
                let ty = self.ty()?;
                self.expect("{")?;
                while !self.is("}") {
                    m.fns.push(Rc::new(self.func(&g, Some(ty.clone()))?));
                }
                self.expect("}")?;
            }
            _ => {
                let f = show(self.peek());
                bail!(pos, "esperaba fn, struct, enum, impl, const, use, extern o test, y he encontrado {f}",
                    "expected fn, struct, enum, impl, const, use, extern or test, found {f}")
            }
        }
        Ok(())
    }

    /// ¿Sigue `x in` o `(a, b) in`? Si no, `all` y `any` son nombres como otro cualquiera.
    fn quantifier(&self) -> bool {
        let mut i = 1;
        if let Tok::Sym("(") = self.peek_at(1) {
            let mut deep = 0;
            loop {
                match self.peek_at(i) {
                    Tok::Sym("(") => deep += 1,
                    Tok::Sym(")") => deep -= 1,
                    Tok::Ident(_) | Tok::Sym("_" | ",") => {}
                    _ => return false,
                }
                if deep == 0 {
                    break;
                }
                i += 1;
            }
        } else if !matches!(self.peek_at(1), Tok::Ident(_) | Tok::Sym("_")) {
            return false;
        }
        matches!(self.peek_at(i + 1), Tok::Kw("in"))
    }
    /// Lo que un struct cumple siempre: una función que recibe los campos de los que habla.
    fn law(&mut self, name: Name, generics: &[Name], fields: &[(Name, TypeE)]) -> R<Option<(FnDecl, Vec<u32>)>> {
        let (pos, from) = (self.pos(), self.i);
        let mut all: Option<Expr> = None;
        while self.eat_kw("requires") {
            let e = self.cond()?;
            all = Some(match all {
                Some(a) => Expr { pos, k: E::Bin("&&", Box::new(a), Box::new(e)) },
                None => e,
            });
        }
        let Some(cond) = all else { return Ok(None) };
        let said = &self.t[from..self.i];
        // Un texto puede nombrar cualquiera por dentro.
        let texts = said.iter().any(|t| matches!(&t.t, Tok::Str(_)));
        let law: Vec<u32> = (0..fields.len() as u32).filter(|i| texts || said.iter().any(|t| t.t == Tok::Ident(fields[*i as usize].0))).collect();
        if law.is_empty() {
            bail!(pos, "el requires de un struct tiene que hablar de sus campos", "the `requires` of a struct must talk about its fields");
        }
        let params = law.iter().map(|i| &fields[*i as usize]).map(|(n, t)| Param { name: n, mode: Mode::Read, ty: t.clone(), pos }).collect();
        let me = TypeE::Name(pos, name, generics.iter().map(|g| TypeE::Name(pos, g, vec![])).collect());
        Ok(Some((
            FnDecl {
                name: LAW, pos: cond.pos, generics: generics.to_vec(), params, ret: TypeE::Name(pos, "bool", vec![]), requires: vec![], ensures: vec![],
                body: Some(Expr { pos, k: E::Block(vec![cond]) }), self_ty: Some(me), is_std: self.is_std, is_test: false, c: None,
            },
            law,
        )))
    }
    fn fields(&mut self) -> R<Vec<(Name, TypeE)>> {
        let mut v = vec![];
        while !self.is("}") {
            let n = self.ident()?;
            self.expect(":")?;
            v.push((n, self.ty()?));
            self.eat(",");
        }
        self.expect("}")?;
        Ok(v)
    }

    fn mode(&mut self) -> Mode {
        if self.eat_kw("mut") {
            Mode::Mut
        } else if self.eat_kw("move") {
            Mode::Move
        } else {
            Mode::Read
        }
    }

    /// Un texto sin huecos, si es lo que viene.
    fn text(&mut self) -> R<Option<Name>> {
        let pos = self.pos();
        let Tok::Str(v) = self.peek() else { return Ok(None) };
        let s = match v.as_slice() {
            [Part::Lit(s)] => intern(s),
            _ => bail!(pos, "aquí va un nombre entre comillas", "expected a quoted name here"),
        };
        self.bump();
        Ok(Some(s))
    }
    /// Una función de C. Por dentro es una función normal cuyo cuerpo llama a la de C: así lo que
    /// pide y lo que promete se comprueba igual que en cualquier otra.
    fn foreign(&mut self, lib: Option<Name>) -> R<FnDecl> {
        let pos = self.pos();
        if let Some(l) = lib {
            let own = l.ends_with(".c");
            let fine = |c: char| c.is_ascii_alphanumeric() || "_.+-".contains(c) || (own && c == '/');
            if l.is_empty() || l.starts_with(['-', '/']) || l.contains("..") || !l.chars().all(fine) {
                bail!(pos, "«{l}» no vale: escribe el nombre de una librería, como \"sqlite3\", o un archivo de C, como \"suma.c\"",
                    "`{l}` is not valid: write a library name such as \"sqlite3\", or a C file such as \"sum.c\"");
            }
        }
        self.ext = Some(lib);
        let f = self.func(&[], None);
        self.ext = None;
        f
    }

    fn func(&mut self, impl_g: &[Name], self_ty: Option<TypeE>) -> R<FnDecl> {
        let pos = self.pos();
        if !self.eat_kw("fn") {
            let f = show(self.peek());
            bail!(pos, "esperaba «fn» y he encontrado {f}", "expected `fn`, found {f}");
        }
        let name = self.ident()?;
        let mut generics = impl_g.to_vec();
        generics.extend(self.generics()?);
        self.expect("(")?;
        let st = self_ty.clone();
        let params = self.list(")", |p| {
            let pos = p.pos();
            let mode = p.mode();
            let name = p.ident()?;
            let ty = match &st {
                Some(t) if name == "self" => t.clone(),
                _ => {
                    p.expect(":")?;
                    p.ty()?
                }
            };
            Ok(Param { name, mode, ty, pos })
        })?;
        let ret = if self.eat("->") { self.ty()? } else { unit() };
        let c = match self.ext {
            Some(lib) => {
                let at = self.pos();
                let sym = if self.eat("=") { self.text()?.unwrap_or("") } else { name };
                let plain = sym.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && sym.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !plain {
                    bail!(at, "aquí va el nombre de la función en C, entre comillas", "expected the C name of the function, in quotes");
                }
                if sym.starts_with("rt_") || sym == "main" {
                    bail!(pos, "«{sym}» es de Fragua por dentro", "`{sym}` is internal to Fragua");
                }
                if let Some(g) = generics.first() {
                    bail!(pos, "una función de C no puede ser genérica («{g}»)", "a C function cannot be generic (`{g}`)");
                }
                Some(Foreign { lib, sym })
            }
            None => None,
        };
        let (mut requires, mut ensures) = (vec![], vec![]);
        loop {
            if self.eat_kw("requires") {
                requires.push(self.cond()?);
            } else if self.eat_kw("ensures") {
                ensures.push(self.cond()?);
            } else {
                break;
            }
        }
        let mut body = if self.is("{") { Some(self.block()?) } else { None };
        if let Some(c) = c {
            if body.is_some() {
                bail!(pos, "«{name}» es de C: no lleva cuerpo", "`{name}` is a C function: it has no body");
            }
            body = Some(Expr { pos, k: E::Block(vec![Expr { pos, k: E::Foreign(c.sym) }]) });
        }
        if body.is_none() && !self.is_std {
            let f = show(self.peek());
            bail!(self.pos(), "esperaba «{{» y he encontrado {f}", "expected `{{`, found {f}");
        }
        Ok(FnDecl { name, pos, generics, params, ret, requires, ensures, body, self_ty, is_std: self.is_std, is_test: false, c })
    }

    pub fn ty(&mut self) -> R<TypeE> {
        self.deeper(Self::ty_in)
    }
    fn ty_in(&mut self) -> R<TypeE> {
        let pos = self.pos();
        if self.eat("[") {
            let t = self.ty()?;
            self.expect("]")?;
            return Ok(TypeE::Slice(Box::new(t)));
        }
        if self.eat("&") {
            if self.eat_kw("mut") {
                return Ok(TypeE::RefMut(Box::new(self.ty()?)));
            }
            return Ok(TypeE::Ref(Box::new(self.ty()?)));
        }
        if self.eat("(") {
            let mut v = self.list(")", |p| p.ty())?;
            return Ok(if v.len() == 1 { v.pop().unwrap() } else { TypeE::Tuple(v) });
        }
        let mut par = Par::No;
        for (n, k) in [("par", Par::Many), ("once", Par::Once)] {
            if matches!(self.peek(), Tok::Ident(x) if *x == n) && matches!(self.peek_at(1), Tok::Kw(x) if *x == "fn") && (self.is_std || k == Par::Many) {
                self.bump();
                par = k;
            }
        }
        if self.eat_kw("fn") {
            self.expect("(")?;
            let ps = self.list(")", |p| Ok((p.mode(), p.ty()?)))?;
            let r = if self.eat("->") { self.ty()? } else { unit() };
            return Ok(TypeE::Fn(ps, Box::new(r), par));
        }
        let n = self.ident()?;
        let a = if self.eat("<") { self.list(">", |p| p.ty())? } else { vec![] };
        Ok(TypeE::Name(pos, n, a))
    }

    fn block(&mut self) -> R<Expr> {
        let pos = self.pos();
        self.expect("{")?;
        let (d, ns) = (self.depth, self.no_struct);
        self.depth = 0;
        self.no_struct = false;
        let mut v = vec![];
        loop {
            while self.eat(";") {}
            if self.is("}") {
                break;
            }
            v.push(self.stmt()?);
            if !self.is("}") && !self.is(";") && !self.t[self.i].nl {
                let f = show(self.peek());
                bail!(self.pos(), "aquí sobra {f}: cada instrucción va en su línea", "unexpected {f}: put each statement on its own line");
            }
        }
        self.depth = d;
        self.no_struct = ns;
        self.expect("}")?;
        Ok(Expr { pos, k: E::Block(v) })
    }

    fn stmt(&mut self) -> R<Expr> {
        let pos = self.pos();
        let mk = |k| Ok(Expr { pos, k });
        if self.is_kw("let") || self.is_kw("var") {
            let mutable = self.is_kw("var");
            self.bump();
            let pat = self.pat()?;
            let ty = if self.eat(":") { Some(self.ty()?) } else { None };
            self.expect("=")?;
            let init = Box::new(self.expr()?);
            let els = if self.eat_kw("else") { Some(Box::new(self.block()?)) } else { None };
            return mk(E::Let { pat, mutable, ty, init, els });
        }
        if self.is("_") {
            self.bump();
            self.expect("=")?;
            let init = Box::new(self.expr()?);
            return mk(E::Let { pat: Pat { pos, k: P::Wild }, mutable: false, ty: None, init, els: None });
        }
        self.expr_stmt()
    }

    /// Expresión que además puede ser una asignación.
    fn expr_stmt(&mut self) -> R<Expr> {
        let pos = self.pos();
        let e = self.expr()?;
        if self.nl() {
            return Ok(e);
        }
        if self.eat("=") {
            return Ok(Expr { pos, k: E::Assign(Box::new(e), Box::new(self.expr()?)) });
        }
        for (s, op) in [
            ("+=", "+"), ("-=", "-"), ("*=", "*"), ("/=", "/"), ("%=", "%"), ("&=", "&"), ("|=", "|"), ("^=", "^"),
            ("<<=", "<<"), (">>=", ">>"), ("+%=", "+%"), ("-%=", "-%"), ("*%=", "*%"),
        ] {
            if self.eat(s) {
                return Ok(Expr { pos, k: E::OpAssign(op, Box::new(e), Box::new(self.expr()?)) });
            }
        }
        Ok(e)
    }

    pub fn expr(&mut self) -> R<Expr> {
        let pos = self.pos();
        if self.eat_kw("return") {
            let v = if self.is("}") || self.is(",") || self.is(")") || self.t[self.i].nl { None } else { Some(Box::new(self.expr()?)) };
            return Ok(Expr { pos, k: E::Return(v) });
        }
        if self.eat_kw("break") {
            return Ok(Expr { pos, k: E::Break });
        }
        if self.eat_kw("continue") {
            return Ok(Expr { pos, k: E::Continue });
        }
        self.range()
    }

    fn range(&mut self) -> R<Expr> {
        let pos = self.pos();
        let lo = if self.is("..") { None } else { Some(Box::new(self.bin(0)?)) };
        let incl = self.is("..=");
        if !incl && !self.is("..") {
            return Ok(*lo.unwrap());
        }
        self.bump();
        let hi = if self.is("]") || self.is(")") || self.is("{") { None } else { Some(Box::new(self.bin(0)?)) };
        Ok(Expr { pos, k: E::Range(lo, hi, incl) })
    }

    fn cond(&mut self) -> R<Expr> {
        let ns = std::mem::replace(&mut self.no_struct, true);
        let e = self.expr();
        self.no_struct = ns;
        e
    }

    fn bin(&mut self, min: u8) -> R<Expr> {
        let mut l = self.unary()?;
        loop {
            let pos = self.pos();
            if self.is_kw("as") {
                self.bump();
                let wrap = self.eat("%");
                let t = self.ty()?;
                l = Expr { pos, k: E::Cast(Box::new(l), t, wrap) };
                continue;
            }
            let Tok::Sym(op) = *self.peek() else { return Ok(l) };
            let p = match op {
                "||" => 1,
                "&&" => 2,
                "==" | "!=" | "<" | ">" | "<=" | ">=" => 3,
                "|" => 4,
                "^" => 5,
                "&" => 6,
                "<<" | ">>" => 7,
                "+" | "-" | "+%" | "-%" => 8,
                "*" | "/" | "%" | "*%" => 9,
                _ => return Ok(l),
            };
            // «-», «&» y «|» al principio de una línea empiezan una instrucción nueva.
            if p <= min || (self.nl() && matches!(op, "-" | "&" | "|" | "||")) {
                return Ok(l);
            }
            self.bump();
            let r = self.bin(p)?;
            if p == 3 && matches!(self.peek(), Tok::Sym("==" | "!=" | "<" | ">" | "<=" | ">=")) {
                bail!(self.pos(), "no se pueden encadenar comparaciones: usa &&", "comparisons cannot be chained: use &&");
            }
            l = Expr { pos, k: E::Bin(op, Box::new(l), Box::new(r)) };
        }
    }

    fn unary(&mut self) -> R<Expr> {
        self.deeper(Self::unary_in)
    }
    fn unary_in(&mut self) -> R<Expr> {
        let pos = self.pos();
        let k = if self.eat("-") {
            E::Neg(Box::new(self.unary()?))
        } else if self.eat("!") {
            E::Not(Box::new(self.unary()?))
        } else if self.eat("&") {
            E::AddrOf(Box::new(self.unary()?))
        } else {
            return self.postfix();
        };
        Ok(Expr { pos, k })
    }

    /// Intenta leer `<A, B>` seguido de algo que solo tiene sentido tras un tipo.
    fn try_targs(&mut self) -> Vec<TypeE> {
        if !self.is("<") {
            return vec![];
        }
        let (save, d, ns) = (self.i, self.depth, self.no_struct);
        let keep = self.t[self.i..(self.i + 40).min(self.t.len())].to_vec();
        self.bump();
        if let Ok(v) = self.list(">", |p| p.ty()) {
            if !v.is_empty() && (self.is("(") || self.is(".") || (self.is("{") && !self.no_struct)) {
                return v;
            }
        }
        self.i = save;
        self.depth = d;
        self.no_struct = ns;
        for (k, t) in keep.into_iter().enumerate() {
            self.t[save + k] = t;
        }
        vec![]
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            let pos = self.pos();
            if self.is(".") {
                self.bump();
                let n = match self.peek().clone() {
                    Tok::Int(v) => {
                        self.bump();
                        intern(&v.to_string())
                    }
                    // `t.0.1` llega como un decimal.
                    Tok::Float(v) => {
                        self.bump();
                        let s = format!("{v:?}");
                        let (a, b) = s.split_once('.').unwrap();
                        e = Expr { pos, k: E::Field(Box::new(e), intern(a), vec![]) };
                        intern(b)
                    }
                    _ => self.ident()?,
                };
                let g = self.try_targs();
                e = Expr { pos, k: E::Field(Box::new(e), n, g) };
            } else if self.is("?") {
                self.bump();
                e = Expr { pos, k: E::Try(Box::new(e)) };
            } else if self.is("(") && !self.nl() {
                self.bump();
                let a = self.list(")", |p| Ok(Arg { mode: p.mode(), e: p.expr()? }))?;
                e = Expr { pos, k: E::Call(Box::new(e), a) };
            } else if self.is("[") && !self.nl() {
                self.bump();
                let (d, ns) = (self.depth, self.no_struct);
                self.depth += 1;
                self.no_struct = false;
                let i = self.expr()?;
                self.expect("]")?;
                self.depth = d;
                self.no_struct = ns;
                e = Expr { pos, k: E::Index(Box::new(e), Box::new(i)) };
            } else {
                return Ok(e);
            }
        }
    }

    fn if_expr(&mut self) -> R<Expr> {
        let pos = self.pos();
        self.bump();
        if self.eat_kw("let") {
            let pat = self.pat()?;
            self.expect("=")?;
            let mode = self.mode();
            let c = self.cond()?;
            let body = self.block()?;
            let els = self.else_part()?.map_or(Expr { pos, k: E::Block(vec![]) }, |b| *b);
            let arms = vec![
                Arm { pat, guard: None, body },
                Arm { pat: Pat { pos, k: P::Wild }, guard: None, body: els },
            ];
            return Ok(Expr { pos, k: E::Match(mode, Box::new(c), arms) });
        }
        let c = Box::new(self.cond()?);
        let t = Box::new(self.block()?);
        let e = self.else_part()?;
        Ok(Expr { pos, k: E::If(c, t, e) })
    }

    fn else_part(&mut self) -> R<Option<BE>> {
        if !self.eat_kw("else") {
            return Ok(None);
        }
        Ok(Some(Box::new(if self.is_kw("if") { self.if_expr()? } else { self.block()? })))
    }

    /// Pone un límite a los anidamientos: el compilador es recursivo y su pila no es infinita.
    fn deeper<T>(&mut self, f: fn(&mut Self) -> R<T>) -> R<T> {
        if self.nest >= 6000 {
            bail!(self.pos(), "hay demasiadas cosas unas dentro de otras", "too many things nested inside one another");
        }
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        r
    }
    fn primary(&mut self) -> R<Expr> {
        self.deeper(Self::primary_in)
    }
    fn primary_in(&mut self) -> R<Expr> {
        let pos = self.pos();
        let mk = |k| Ok(Expr { pos, k });
        match self.peek().clone() {
            Tok::Int(v) => {
                self.bump();
                mk(E::Int(v))
            }
            Tok::Float(v) => {
                self.bump();
                mk(E::Float(v))
            }
            Tok::Char(v) => {
                self.bump();
                mk(E::Char(v))
            }
            Tok::Str(parts) => {
                self.bump();
                if let [Part::Lit(s)] = &parts[..] {
                    return mk(E::Str(s.as_str().into()));
                }
                let mut v = vec![];
                for p in parts {
                    v.push(match p {
                        Part::Lit(s) => FPart::Lit(s.into()),
                        Part::Expr(t, spec) => {
                            let mut p = Parser { t, i: 0, depth: 1, no_struct: false, is_std: self.is_std, ext: None, nest: self.nest };
                            let e = p.expr()?;
                            if *p.peek() != Tok::Eof {
                                let f = show(p.peek());
                                bail!(p.pos(), "aquí sobra {f}", "unexpected {f}");
                            }
                            FPart::Expr(e, spec)
                        }
                    })
                }
                mk(E::Fmt(v))
            }
            Tok::Kw("true") | Tok::Kw("false") => {
                let b = self.is_kw("true");
                self.bump();
                mk(E::Bool(b))
            }
            Tok::Kw("if") => self.if_expr(),
            Tok::Kw("match") => {
                self.bump();
                let mode = self.mode();
                let s = self.cond()?;
                self.expect("{")?;
                let (d, ns) = (self.depth, self.no_struct);
                self.depth = 0;
                self.no_struct = false;
                let mut arms = vec![];
                while !self.is("}") {
                    let pat = self.pat()?;
                    let guard = if self.eat_kw("if") { Some(self.expr()?) } else { None };
                    self.expect("=>")?;
                    let body = self.expr_stmt()?;
                    if !self.eat(",") && !self.is("}") && !self.t[self.i].nl {
                        self.expect(",")?;
                    }
                    arms.push(Arm { pat, guard, body });
                }
                self.depth = d;
                self.no_struct = ns;
                self.expect("}")?;
                mk(E::Match(mode, Box::new(s), arms))
            }
            Tok::Kw("while") => {
                self.bump();
                if self.eat_kw("let") {
                    // while let P = e { b }  ==>  loop { match e { P => b, _ => break } }
                    let pat = self.pat()?;
                    self.expect("=")?;
                    let mode = self.mode();
                    let c = self.cond()?;
                    let body = self.block()?;
                    let arms = vec![
                        Arm { pat, guard: None, body },
                        Arm { pat: Pat { pos, k: P::Wild }, guard: None, body: Expr { pos, k: E::Break } },
                    ];
                    let m = Expr { pos, k: E::Match(mode, Box::new(c), arms) };
                    return mk(E::Loop(Box::new(Expr { pos, k: E::Block(vec![m]) })));
                }
                let c = Box::new(self.cond()?);
                mk(E::While(c, Box::new(self.block()?)))
            }
            Tok::Kw("loop") => {
                self.bump();
                mk(E::Loop(Box::new(self.block()?)))
            }
            Tok::Kw("for") => {
                self.bump();
                let m = self.eat_kw("mut");
                let pat = self.pat()?;
                if !self.eat_kw("in") {
                    let f = show(self.peek());
                    bail!(self.pos(), "esperaba «in» y he encontrado {f}", "expected `in`, found {f}");
                }
                let e = Box::new(self.cond()?);
                mk(E::For(m, pat, e, Box::new(self.block()?)))
            }
            Tok::Sym("{") => self.block(),
            Tok::Sym("(") => {
                self.bump();
                let mut comma = false;
                let mut v = self.list(")", |p| {
                    let e = p.expr()?;
                    comma |= p.is(",");
                    Ok(e)
                })?;
                if v.len() == 1 && !comma {
                    return Ok(v.pop().unwrap());
                }
                mk(E::Tuple(v))
            }
            Tok::Sym("[") => {
                self.bump();
                if self.eat("]") {
                    return mk(E::List(vec![]));
                }
                let (d, ns) = (self.depth, self.no_struct);
                self.depth += 1;
                self.no_struct = false;
                let first = self.expr()?;
                let k = if self.eat(";") {
                    let n = self.expr()?;
                    self.expect("]")?;
                    E::Fill(Box::new(first), Box::new(n))
                } else {
                    let mut v = vec![first];
                    if self.eat(",") {
                        v.extend(self.list("]", |p| p.expr())?);
                    } else {
                        self.expect("]")?;
                    }
                    E::List(v)
                };
                self.depth = d;
                self.no_struct = ns;
                mk(k)
            }
            Tok::Sym("|") | Tok::Sym("||") => {
                let ps = if self.eat("||") {
                    vec![]
                } else {
                    self.bump();
                    self.list("|", |p| if p.eat("_") { Ok("_") } else { p.ident() })?
                };
                let b = self.expr_stmt()?;
                mk(E::Closure(ps, Rc::new(b)))
            }
            Tok::Ident(n @ ("all" | "any")) if self.quantifier() => {
                self.bump();
                let pat = self.pat1()?;
                self.bump();
                let e = Box::new(self.cond()?);
                mk(E::Quant(n == "any", pat, e, Box::new(self.block()?)))
            }
            Tok::Ident(n) => {
                self.bump();
                let g = self.try_targs();
                let upper = n.trim_start_matches('_').starts_with(char::is_uppercase);
                if self.is("{") && upper && !self.no_struct {
                    self.bump();
                    let mut v = vec![];
                    let d = std::mem::replace(&mut self.depth, 0);
                    while !self.is("}") {
                        let p = self.pos();
                        let f = self.ident()?;
                        let e = if self.eat(":") { self.expr()? } else { Expr { pos: p, k: E::Name(f, vec![]) } };
                        v.push((f, e));
                        if !self.eat(",") && !self.is("}") && !self.t[self.i].nl {
                            self.expect(",")?;
                        }
                    }
                    self.depth = d;
                    self.expect("}")?;
                    return mk(E::Struct(n, g, v));
                }
                mk(E::Name(n, g))
            }
            t => {
                let f = show(&t);
                bail!(pos, "esperaba una expresión y he encontrado {f}", "expected an expression, found {f}")
            }
        }
    }

    fn pat(&mut self) -> R<Pat> {
        self.deeper(Self::pat_in)
    }
    fn pat_in(&mut self) -> R<Pat> {
        let pos = self.pos();
        let p = self.pat1()?;
        if !self.is("|") {
            return Ok(p);
        }
        let mut v = vec![p];
        while self.eat("|") {
            v.push(self.pat1()?);
        }
        Ok(Pat { pos, k: P::Or(v) })
    }

    fn pat1(&mut self) -> R<Pat> {
        let pos = self.pos();
        let mk = |k| Ok(Pat { pos, k });
        let lit = |p: &mut Self| -> Option<i128> {
            let neg = matches!((p.peek(), p.peek_at(1)), (Tok::Sym("-"), Tok::Int(_)));
            if neg {
                p.bump();
            }
            match *p.peek() {
                Tok::Int(v) => {
                    p.bump();
                    Some(if neg { -(v as i128) } else { v as i128 })
                }
                Tok::Char(v) => {
                    p.bump();
                    Some(v as i128)
                }
                _ => None,
            }
        };
        let was_char = matches!(self.peek(), Tok::Char(_));
        if let Some(v) = lit(self) {
            let incl = self.is("..=");
            if incl || self.is("..") {
                self.bump();
                let Some(h) = lit(self) else {
                    bail!(self.pos(), "falta el final del rango", "missing end of range");
                };
                return mk(P::Range(v, if incl { h } else { h - 1 }, was_char));
            }
            return mk(if was_char { P::Char(v as u32) } else { P::Int(v) });
        }
        match self.bump() {
            Tok::Sym("_") => mk(P::Wild),
            Tok::Sym("(") => {
                let mut v = self.list(")", |p| p.pat())?;
                if v.len() == 1 {
                    return Ok(v.pop().unwrap());
                }
                mk(P::Tuple(v))
            }
            Tok::Kw("true") => mk(P::Bool(true)),
            Tok::Kw("false") => mk(P::Bool(false)),
            Tok::Str(v) if v.len() == 1 => match &v[0] {
                Part::Lit(s) => mk(P::Str(s.clone())),
                _ => bail!(pos, "un patrón no puede llevar {{}}", "patterns cannot contain {{}}"),
            },
            Tok::Ident(n) => {
                if !n.chars().next().unwrap().is_uppercase() {
                    return mk(P::Bind(n));
                }
                let (en, vn) = if self.eat(".") { (Some(n), self.ident()?) } else { (None, n) };
                let a = if self.eat("(") { self.list(")", |p| p.pat())? } else { vec![] };
                mk(P::Variant(en, vn, a))
            }
            t => {
                let f = show(&t);
                bail!(pos, "esperaba un patrón y he encontrado {f}", "expected a pattern, found {f}")
            }
        }
    }
}
