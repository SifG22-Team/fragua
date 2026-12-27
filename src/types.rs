//! Tipos internados, disposición en memoria y registro de instancias genéricas.
use crate::bail;
use crate::lexer::*;
use crate::parser::*;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Ty(pub u32);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum K {
    Never,
    Bool,
    Char,
    Int(u32, bool),
    F32,
    F64,
    Str,
    Slice(Ty),
    Ptr(Ty),
    Ref(Ty),
    RefMut(Ty),
    Adt(u32, Vec<Ty>),
    Tuple(Vec<Ty>),
    Var(u32),
    Closure(u32),
}

pub const NEVER: Ty = Ty(0);
pub const BOOL: Ty = Ty(1);
pub const CHAR: Ty = Ty(2);
pub const INT: Ty = Ty(3);
pub const U8: Ty = Ty(4);
pub const U64: Ty = Ty(5);
pub const F64: Ty = Ty(6);
pub const STR: Ty = Ty(7);
pub const UNIT: Ty = Ty(8);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tag {
    None,
    /// Un byte al principio.
    Byte,
    /// La variante vacía es el puntero nulo.
    Null { empty: u32 },
}
#[derive(Debug)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    pub tag: Tag,
    pub offs: Vec<Vec<u64>>,
}

/// Nombre que el editor escribe donde está el cursor para preguntar qué cabe ahí.
pub const MARK: &str = "fragua__aquí";

/// Un nombre del programa, para enseñarlo o saltar a él.
pub struct Note {
    pub pos: Pos,
    pub name: Name,
    pub text: String,
    pub def: Option<Pos>,
    pub kind: Kind,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Donde se crea una variable.
    New,
    Use,
    Fn(usize),
}
/// Algo que se puede escribir en un sitio.
pub struct Item {
    pub name: Name,
    pub text: String,
    /// Función, si lo es.
    pub fid: Option<usize>,
}
pub struct Inst {
    pub fid: usize,
    pub targs: Vec<Ty>,
    pub name: String,
}

#[derive(Default)]
struct Props {
    copy: HashMap<Ty, bool>,
    drop: HashMap<Ty, bool>,
    view: HashMap<Ty, bool>,
    layout: HashMap<Ty, Rc<Layout>>,
    fields: HashMap<Ty, Rc<Vec<Vec<Ty>>>>,
}

pub struct Cx {
    kinds: Vec<K>,
    ids: HashMap<K, Ty>,
    pub adts: Vec<Rc<AdtDecl>>,
    /// Funciones y constantes del usuario: tapan a las de std que se llamen igual, así
    /// que la biblioteca puede crecer sin romper programas.
    user_free: HashMap<Name, usize>,
    user_consts: HashMap<Name, (Option<TypeE>, Rc<Expr>)>,
    pub adt_by_name: HashMap<Name, u32>,
    pub variants: HashMap<Name, Vec<(u32, u32)>>,
    pub fns: Vec<Rc<FnDecl>>,
    pub free: HashMap<Name, usize>,
    pub methods: HashMap<(Name, Name), usize>,
    pub consts: HashMap<Name, (Option<TypeE>, Rc<Expr>)>,
    /// Para los editores: qué hay en cada sitio (None si nadie lo pide) y qué cabe donde
    /// está escrito `MARK`.
    pub notes: Option<Vec<Note>>,
    pub asked: Vec<Item>,
    /// Número de cierres creados: cada uno es un tipo distinto.
    pub closures: u32,
    /// Struct con algo supuesto que además se presta con `mut`: no se puede seguir.
    pub lent: Vec<Name>,
    pub insts: Vec<Inst>,
    inst_ids: HashMap<(usize, Vec<Ty>), usize>,
    p: Props,
    computing: Vec<Ty>,
    pub std_adts: usize,
    /// Los que cruzan a C: sus campos van en el orden en que están escritos.
    pub c_adts: std::collections::HashSet<u32>,
    pub list: u32,
    pub string: u32,
    pub boxed: u32,
    pub option: u32,
    pub result: u32,
}

fn int_by_name(n: &str) -> Option<K> {
    Some(match n {
        "int" | "i64" => K::Int(64, true),
        "i32" => K::Int(32, true),
        "i16" => K::Int(16, true),
        "i8" => K::Int(8, true),
        "u64" => K::Int(64, false),
        "u32" => K::Int(32, false),
        "u16" => K::Int(16, false),
        "u8" | "byte" => K::Int(8, false),
        "f64" | "float" => K::F64,
        "f32" => K::F32,
        "bool" => K::Bool,
        "char" => K::Char,
        "str" => K::Str,
        _ => return None,
    })
}

impl Cx {
    pub fn new() -> Self {
        let mut c = Cx {
            kinds: vec![], ids: HashMap::new(), adts: vec![], adt_by_name: HashMap::new(), user_free: HashMap::new(), user_consts: HashMap::new(), variants: HashMap::new(),
            fns: vec![], free: HashMap::new(), methods: HashMap::new(), consts: HashMap::new(), closures: 0, lent: vec![],
            notes: None, asked: vec![], insts: vec![], inst_ids: HashMap::new(), p: Props::default(), computing: vec![],
            std_adts: 0, c_adts: Default::default(), list: 0, string: 0, boxed: 0, option: 0, result: 0,
        };
        for k in [K::Never, K::Bool, K::Char, K::Int(64, true), K::Int(8, false), K::Int(64, false), K::F64, K::Str, K::Tuple(vec![])] {
            c.mk(k);
        }
        c
    }

    pub fn mk(&mut self, k: K) -> Ty {
        if let Some(t) = self.ids.get(&k) {
            return *t;
        }
        let t = Ty(self.kinds.len() as u32);
        self.kinds.push(k.clone());
        self.ids.insert(k, t);
        t
    }
    pub fn k(&self, t: Ty) -> &K {
        &self.kinds[t.0 as usize]
    }

    pub fn free_fn(&self, n: &str, is_std: bool) -> Option<usize> {
        // El arranque y los buscadores de fallos son de std, pero llaman al usuario.
        if is_std && n != "main" && !n.starts_with("__fn_") && !n.starts_with("__req_") { None } else { self.user_free.get(n) }.or_else(|| self.free.get(n)).copied()
    }
    pub fn alias(&mut self, n: Name, fid: usize) {
        self.user_free.insert(n, fid);
    }
    pub fn constant(&self, n: &str, is_std: bool) -> Option<&(Option<TypeE>, Rc<Expr>)> {
        if is_std { None } else { self.user_consts.get(n) }.or_else(|| self.consts.get(n))
    }
    /// Todos los nombres globales, para sugerir uno parecido.
    pub fn globals(&self) -> Vec<Name> {
        let it = self.free.keys().chain(self.user_free.keys()).chain(self.consts.keys()).chain(self.user_consts.keys());
        it.copied().filter(|n| !n.starts_with("__")).collect()
    }

    pub fn add_module(&mut self, m: Module) -> R<()> {
        for a in m.adts {
            let id = self.adts.len() as u32;
            let name = a.name;
            if int_by_name(name).is_some() || self.adt_by_name.insert(name, id).is_some() {
                bail!(a.pos, "el tipo «{name}» ya existe", "type `{name}` is already defined");
            }
            if a.is_enum {
                if a.variants.len() > 256 {
                    bail!(a.pos, "un enum admite como mucho 256 variantes", "an enum can have at most 256 variants");
                }
                for (i, v) in a.variants.iter().enumerate() {
                    self.variants.entry(v.0).or_default().push((id, i as u32));
                }
            }
            self.adts.push(a);
        }
        for f in m.fns {
            let id = self.fns.len();
            let name = f.name;
            let dup = match &f.self_ty {
                _ if f.is_test => false,
                None if f.is_std => self.free.insert(name, id).is_some(),
                None => self.user_free.insert(name, id).is_some(),
                Some(t) => {
                    let head = match t {
                        TypeE::Name(_, n, _) => match int_by_name(n) {
                            Some(k) => {
                                let t = self.mk(k);
                                self.head(t).unwrap()
                            }
                            None => n,
                        },
                        TypeE::Slice(_) => "[]",
                        _ => bail!(f.pos, "aquí no se puede usar impl", "cannot use impl here"),
                    };
                    self.methods.insert((head, name), id).is_some()
                }
            };
            if dup {
                bail!(f.pos, "la función «{name}» ya existe", "function `{name}` is already defined");
            }
            self.fns.push(f);
        }
        for (n, pos, t, e) in m.consts {
            let map = if self.std_adts == 0 { &mut self.consts } else { &mut self.user_consts };
            if map.insert(n, (t, e)).is_some() {
                bail!(pos, "la constante «{n}» ya existe", "constant `{n}` is already defined");
            }
        }
        Ok(())
    }

    pub fn find_lang(&mut self) {
        self.std_adts = self.adts.len();
        self.list = self.adt_by_name["List"];
        self.string = self.adt_by_name["String"];
        self.boxed = self.adt_by_name["Box"];
        self.option = self.adt_by_name["Option"];
        self.result = self.adt_by_name["Result"];
    }

    pub fn string_ty(&mut self) -> Ty {
        self.mk(K::Adt(self.string, vec![]))
    }

    /// Nombre bajo el que se buscan los métodos de un tipo.
    pub fn head(&self, t: Ty) -> Option<Name> {
        Some(match self.k(t) {
            K::Bool => "bool",
            K::Char => "char",
            K::Int(b, s) => match (b, s) {
                (64, true) => "i64",
                (32, true) => "i32",
                (16, true) => "i16",
                (8, true) => "i8",
                (64, false) => "u64",
                (32, false) => "u32",
                (16, false) => "u16",
                _ => "u8",
            },
            K::F32 => "f32",
            K::F64 => "f64",
            K::Str => "str",
            K::Slice(_) => "[]",
            K::Adt(a, _) => self.adts[*a as usize].name,
            _ => return None,
        })
    }

    pub fn lower(&mut self, t: &TypeE, env: &[(Name, Ty)], is_std: bool) -> R<Ty> {
        Ok(match t {
            TypeE::Slice(t) => {
                let t = self.lower(t, env, is_std)?;
                self.mk(K::Slice(t))
            }
            TypeE::Ref(t) => {
                let t = self.lower(t, env, is_std)?;
                self.mk(K::Ref(t))
            }
            TypeE::RefMut(t) => {
                let t = self.lower(t, env, is_std)?;
                self.mk(K::RefMut(t))
            }
            TypeE::Tuple(v) => {
                let v = v.iter().map(|t| self.lower(t, env, is_std)).collect::<R<Vec<_>>>()?;
                self.mk(K::Tuple(v))
            }
            TypeE::Fn(..) => {
                return Err(Error {
                    pos: Pos::default(),
                    es: "un tipo función solo puede ser un parámetro".into(),
                    en: "function types are only allowed as parameters".into(),
                })
            }
            TypeE::Name(pos, n, a) => {
                if let Some((_, t)) = env.iter().find(|x| x.0 == *n) {
                    return Ok(*t);
                }
                if a.iter().any(|t| matches!(t, TypeE::RefMut(_))) {
                    bail!(*pos, "&mut solo puede ser lo que devuelve una función", "&mut is only allowed as a function's return type");
                }
                let v = a.iter().map(|t| self.lower(t, env, is_std)).collect::<R<Vec<_>>>()?;
                if let Some(k) = int_by_name(n) {
                    return Ok(self.mk(k));
                }
                if *n == "ptr" && is_std {
                    return Ok(self.mk(K::Ptr(v[0])));
                }
                let Some(id) = self.adt_by_name.get(n).copied() else {
                    bail!(*pos, "no existe el tipo «{n}»", "unknown type `{n}`");
                };
                let want = self.adts[id as usize].generics.len();
                if want != v.len() {
                    let got = v.len();
                    bail!(*pos, "«{n}» necesita {want} tipos entre < > y tiene {got}", "`{n}` takes {want} type arguments but got {got}");
                }
                self.mk(K::Adt(id, v))
            }
        })
    }

    /// Tipos de los campos, por variante. Vale también para tuplas.
    pub fn fields(&mut self, t: Ty) -> Rc<Vec<Vec<Ty>>> {
        if let Some(f) = self.p.fields.get(&t) {
            return f.clone();
        }
        let r = match self.k(t).clone() {
            K::Tuple(v) => vec![v],
            K::Adt(id, args) => {
                let d = self.adts[id as usize].clone();
                let env: Vec<_> = d.generics.iter().copied().zip(args).collect();
                d.variants.iter().map(|v| v.1.iter().map(|f| self.lower(&f.1, &env, true).unwrap_or(UNIT)).collect()).collect()
            }
            _ => vec![],
        };
        let r = Rc::new(r);
        self.p.fields.insert(t, r.clone());
        r
    }

    /// Comprueba que los tipos de los campos existen.
    pub fn check_adts(&mut self, first_user: usize) -> R<()> {
        for i in 0..self.adts.len() {
            let d = self.adts[i].clone();
            let env: Vec<_> = d.generics.iter().map(|g| (*g, UNIT)).collect();
            for (_, fs) in &d.variants {
                for (n, t) in fs {
                    if let Err(mut e) = self.lower(t, &env, i < first_user) {
                        if e.pos == Pos::default() {
                            e.pos = d.pos;
                        }
                        return Err(e);
                    }
                    if matches!(t, TypeE::RefMut(_)) {
                        bail!(d.pos, "el campo «{n}» no puede ser &mut", "field `{n}` cannot be &mut");
                    }
                }
            }
            if d.generics.is_empty() {
                let t = self.mk(K::Adt(i as u32, vec![]));
                if self.infinite(t, &mut vec![]) {
                    let n = d.name;
                    bail!(d.pos, "«{n}» se contiene a sí mismo y no tendría fin: usa Box<{n}> o List<{n}>",
                        "`{n}` contains itself and would be infinite: use Box<{n}> or List<{n}>");
                }
            }
        }
        Ok(())
    }
    /// Los tipos que cruzan a C: solo números, textos, listas de números y struct de números.
    pub fn check_foreign(&mut self, first_user: usize) -> R<()> {
        for i in first_user..self.fns.len() {
            let d = self.fns[i].clone();
            let Some(c) = d.c else { continue };
            let mut seen = vec![];
            for p in &d.params {
                if matches!(p.ty, TypeE::Fn(..)) {
                    bail!(p.pos, "todavía no se puede dar una función de Fragua a C", "passing a Fragua function to C is not supported yet");
                }
                let t = self.lower(&p.ty, &[], false)?;
                let before = seen.len();
                let ok = match (p.mode, self.k(t).clone()) {
                    (Mode::Move, _) => false,
                    (_, K::Slice(e)) => self.plain(e, &mut seen),
                    (Mode::Read, K::Bool | K::Str) => true,
                    _ => self.plain(t, &mut seen),
                };
                if !ok {
                    let (n, t) = (p.name, format!("{}{}", p.mode.word(), self.show(t)));
                    bail!(p.pos, "«{n}» no puede cruzar a C como «{t}»: vale un número, bool, str, una lista de números como [u8] o un struct de números; con «mut» C puede cambiarlo",
                        "`{n}` cannot cross to C as `{t}`: use a number, bool, str, a list of numbers such as [u8], or a struct of numbers; with `mut` C can change it");
                }
                if let (Mode::Mut, Some(a)) = (p.mode, seen[before..].iter().find(|a| self.adts[**a as usize].law.is_some())) {
                    let a = self.adts[*a as usize].name;
                    bail!(p.pos, "C no puede cambiar un «{a}»: nadie miraría si sigue cumpliendo su requires. Pasa sus campos, o un struct sin requires, y crea después el «{a}»",
                        "C cannot change a `{a}`: nobody would check that it still satisfies its `requires`. Pass its fields, or a struct without `requires`, and then create the `{a}`");
                }
            }
            let r = self.lower(&d.ret, &[], false)?;
            let text = self.string_ty();
            let maybe = matches!(self.k(r), K::Adt(d, a) if *d == self.option && a[0] == text);
            if !(r == UNIT || r == text || maybe || matches!(self.k(r), K::Bool | K::Int(..) | K::F32 | K::F64)) {
                let (n, r) = (c.sym, self.show(r));
                bail!(d.pos, "«{n}» no puede devolver «{r}» desde C: vale un número, bool, String u Option<String>",
                    "`{n}` cannot return `{r}` from C: use a number, bool, String or Option<String>");
            }
            self.c_adts.extend(seen);
        }
        Ok(())
    }
    /// ¿Solo números? Apunta los struct por los que pasa: en la memoria irán como en C.
    fn plain(&mut self, t: Ty, seen: &mut Vec<u32>) -> bool {
        match self.k(t).clone() {
            K::Int(..) | K::F32 | K::F64 => true,
            K::Adt(a, v) if v.is_empty() && !self.adts[a as usize].is_enum && self.user_method(t, "drop").is_none() => {
                seen.push(a);
                let f = self.fields(t);
                !f[0].is_empty() && f[0].iter().all(|t| self.plain(*t, seen))
            }
            _ => false,
        }
    }
    fn infinite(&mut self, t: Ty, seen: &mut Vec<Ty>) -> bool {
        if seen.contains(&t) {
            return true;
        }
        seen.push(t);
        let r = self.fields(t).iter().flatten().any(|f| self.infinite(*f, seen));
        seen.pop();
        r
    }

    fn method_of(&self, t: Ty, m: &'static str) -> Option<usize> {
        self.methods.get(&(self.head(t)?, m)).copied()
    }
    /// ¿Se puede ordenar por los bits de `__key`? 2 si además es un entero que cabe en 64 bits
    /// con signo; 0 si no se puede.
    pub fn radix(&self, t: Ty) -> u8 {
        match self.k(t) {
            K::Int(64, false) | K::F64 | K::F32 | K::Char => 1,
            K::Int(..) => 2,
            _ => 0,
        }
    }
    /// Nombre de una función para enseñarlo: `List.insert`, `leer`.
    pub fn fn_name(&self, id: usize) -> String {
        let d = &self.fns[self.insts[id].fid];
        match &d.self_ty {
            Some(TypeE::Name(_, n, _)) => format!("{n}.{}", d.name),
            Some(_) => format!("[T].{}", d.name),
            None => d.name.to_string(),
        }
    }
    pub fn user_method(&self, t: Ty, m: &'static str) -> Option<usize> {
        if matches!(self.k(t), K::Adt(..)) { self.method_of(t, m) } else { None }
    }

    /// Los datos simples se copian solos; lo que posee memoria se mueve.
    pub fn is_copy(&mut self, t: Ty) -> bool {
        if let Some(b) = self.p.copy.get(&t) {
            return *b;
        }
        let r = match self.k(t) {
            K::Tuple(_) | K::Adt(..) => {
                if self.user_method(t, "drop").is_some() || self.computing.contains(&t) {
                    return false;
                }
                self.computing.push(t);
                let r = self.fields(t).iter().flatten().all(|f| self.is_copy(*f));
                self.computing.pop();
                r
            }
            K::RefMut(_) | K::Var(_) => return false,
            _ => true,
        };
        self.p.copy.insert(t, r);
        r
    }

    pub fn needs_drop(&mut self, t: Ty) -> bool {
        if let Some(b) = self.p.drop.get(&t) {
            return *b;
        }
        let r = match self.k(t) {
            K::Tuple(_) | K::Adt(..) => {
                if self.user_method(t, "drop").is_some() {
                    true
                } else {
                    self.fields(t).iter().flatten().any(|f| self.needs_drop(*f))
                }
            }
            _ => false,
        };
        self.p.drop.insert(t, r);
        r
    }

    /// ¿Mira memoria de otro? Entonces hay que vigilar que ese otro siga vivo.
    pub fn has_view(&mut self, t: Ty) -> bool {
        if let Some(b) = self.p.view.get(&t) {
            return *b;
        }
        let r = match self.k(t).clone() {
            K::Str | K::Slice(_) | K::Ref(_) | K::RefMut(_) | K::Closure(_) => true,
            K::Ptr(t) => {
                if self.computing.contains(&t) {
                    return false;
                }
                self.has_view(t)
            }
            K::Tuple(_) | K::Adt(..) => {
                if self.computing.contains(&t) {
                    return false;
                }
                self.computing.push(t);
                let r = self.fields(t).iter().flatten().any(|f| self.has_view(*f));
                self.computing.pop();
                if !self.computing.is_empty() && !r {
                    return false; // resultado parcial: no se guarda
                }
                r
            }
            _ => false,
        };
        self.p.view.insert(t, r);
        r
    }

    /// ¿Al destruirlo se ejecuta un `drop` del usuario que podría leer sus vistas?
    pub fn drop_looks(&mut self, t: Ty) -> bool {
        fn go(cx: &mut Cx, t: Ty, seen: &mut Vec<Ty>) -> bool {
            if seen.contains(&t) {
                return false;
            }
            seen.push(t);
            match cx.k(t).clone() {
                K::Ptr(u) => go(cx, u, seen),
                K::Adt(d, _) if d as usize >= cx.std_adts && cx.user_method(t, "drop").is_some() && cx.has_view(t) => true,
                K::Tuple(_) | K::Adt(..) => {
                    let fs: Vec<Ty> = cx.fields(t).iter().flatten().copied().collect();
                    fs.into_iter().any(|f| go(cx, f, seen))
                }
                _ => false,
            }
        }
        go(self, t, &mut vec![])
    }

    pub fn layout(&mut self, t: Ty) -> Rc<Layout> {
        if let Some(l) = self.p.layout.get(&t) {
            return l.clone();
        }
        let plain = |size, align| Layout { size, align, tag: Tag::None, offs: vec![] };
        let l = match self.k(t).clone() {
            K::Bool => plain(1, 1),
            K::Char | K::F32 => plain(4, 4),
            K::Int(b, _) => plain(b as u64 / 8, b as u64 / 8),
            K::F64 | K::Ptr(_) | K::Ref(_) | K::RefMut(_) | K::Closure(_) => plain(8, 8),
            K::Str | K::Slice(_) => plain(16, 8),
            K::Never | K::Var(_) => plain(0, 1),
            K::Tuple(_) | K::Adt(..) => {
                let vs = self.fields(t);
                let is_enum = matches!(self.k(t), K::Adt(a, _) if self.adts[*a as usize].is_enum);
                let mut tag = if is_enum && vs.len() > 1 { Tag::Byte } else { Tag::None };
                if is_enum && vs.len() == 2 {
                    for e in 0..2 {
                        if vs[e].is_empty() && vs[1 - e].len() == 1 {
                            let nn = match self.k(vs[1 - e][0]) {
                                K::Ref(_) => true,
                                K::Adt(a, _) => *a == self.boxed,
                                _ => false,
                            };
                            if nn {
                                tag = Tag::Null { empty: e as u32 };
                            }
                        }
                    }
                }
                let base = (tag == Tag::Byte) as u64;
                let (mut size, mut align, mut offs) = (base, 1, vec![]);
                for v in vs.iter() {
                    let ls: Vec<_> = v.iter().map(|t| self.layout(*t)).collect();
                    let mut order: Vec<usize> = (0..v.len()).collect();
                    if !matches!(self.k(t), K::Adt(a, _) if self.c_adts.contains(a)) {
                        order.sort_by_key(|i| std::cmp::Reverse(ls[*i].align));
                    }
                    let (mut o, mut off) = (base, vec![0; v.len()]);
                    for i in order {
                        o = o.next_multiple_of(ls[i].align);
                        off[i] = o;
                        o += ls[i].size;
                        align = align.max(ls[i].align);
                    }
                    size = size.max(o);
                    offs.push(off);
                }
                Layout { size: size.next_multiple_of(align), align, tag, offs }
            }
        };
        let l = Rc::new(l);
        self.p.layout.insert(t, l.clone());
        l
    }

    pub fn inst(&mut self, fid: usize, targs: Vec<Ty>) -> usize {
        if let Some(i) = self.inst_ids.get(&(fid, targs.clone())) {
            return *i;
        }
        let f = &self.fns[fid];
        let id = self.insts.len();
        let name = if f.body.is_none() {
            f.name.to_string()
        } else {
            let head = match &f.self_ty {
                Some(TypeE::Name(_, n, _)) => format!("{n}."),
                Some(_) => "slice.".into(),
                None => String::new(),
            };
            format!("\"{head}{}.{id}\"", f.name.replace(|c: char| c == '"' || c == '\\' || !c.is_ascii(), "_"))
        };
        self.insts.push(Inst { fid, targs: targs.clone(), name });
        self.inst_ids.insert((fid, targs), id);
        id
    }

    pub fn show(&self, t: Ty) -> String {
        let l = |v: &Vec<Ty>| v.iter().map(|t| self.show(*t)).collect::<Vec<_>>().join(", ");
        match self.k(t) {
            K::Never => "!".into(),
            K::Int(64, true) => "int".into(),
            K::Slice(t) => format!("[{}]", self.show(*t)),
            K::Ptr(t) => format!("ptr<{}>", self.show(*t)),
            K::Ref(t) => format!("&{}", self.show(*t)),
            K::RefMut(t) => format!("&mut {}", self.show(*t)),
            K::Tuple(v) => format!("({})", l(v)),
            K::Adt(a, v) => {
                let n = self.adts[*a as usize].name;
                if v.is_empty() { n.into() } else { format!("{n}<{}>", l(v)) }
            }
            K::Var(_) => "_".into(),
            K::Closure(_) => "fn".into(),
            _ => self.head(t).unwrap_or("?").into(),
        }
    }
}
