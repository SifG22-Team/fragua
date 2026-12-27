//! Genera LLVM IR a partir de las funciones ya comprobadas.
use crate::check::*;
use crate::lexer::*;
use crate::own::*;
use crate::parser::Mode;
use crate::types::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;

const VIEW: &str = "{ ptr, i64 }";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Glue {
    Drop,
    Clone,
    Eq,
    Cmp,
    Hash,
    Show,
    /// Como Show, pero con los textos entre comillas.
    ShowIn,
}

#[derive(Clone, PartialEq)]
enum Rep {
    Void,
    Scalar(String),
    Mem,
}
/// Cómo viaja un argumento.
#[derive(Clone, PartialEq)]
enum Pass {
    None,
    Direct(String),
    Coerced(String),
    Ptr,
}

#[derive(Clone)]
struct DropItem {
    ptr: String,
    ty: Ty,
    flag: Option<String>,
    /// Distinto de 0: valor ya calculado de una expresión que aún no ha terminado.
    guard: u32,
}

#[derive(Default)]
struct Fx {
    code: String,
    allocas: String,
    n: u32,
    guards: u32,
    term: bool,
    /// Versión que no mira lo que pide la función.
    bare: bool,
    /// La función.
    me: usize,
    /// Lo que está demostrado que no puede pasar aquí: no se comprueba.
    safe: std::collections::BTreeSet<(crate::prove::Why, Pos)>,
    locals: Vec<String>,
    flags: Vec<Option<String>>,
    scopes: Vec<Vec<DropItem>>,
    loops: Vec<(String, String, usize)>,
    ret_ptr: String,
    ret_label: String,
    ret_ty: Option<Ty>,
    /// Función que puede llamarse a sí misma al final saltando a su principio.
    tail: Option<usize>,
    /// Con promesas que comprobar, los parámetros se destruyen después de mirarlas: 1; si no, 0.
    keep: usize,
    /// Lo acumulado por esos saltos, y dónde estaba la suma.
    acc: Option<(String, Pos)>,
}

/// Fuera de Windows hay que pedir que cada función toque todas las páginas de su pila: si no, una
/// con muchas variables podría saltarse la página que avisa de que se ha acabado.
const PROBE: &str = if cfg!(windows) { "" } else { "\"probe-stack\"=\"inline-asm\" " };

pub struct Cg {
    /// Funciones cuyas promesas están demostradas: no hace falta comprobarlas al salir.
    /// Funciones de C ya declaradas.
    foreign: HashSet<Name>,
    pub proved: std::collections::HashSet<usize>,
    /// Quitar las comprobaciones que estén demostradas.
    pub lean: bool,
    pub known: crate::prove::Known,
    /// Se ha topado con algo supuesto que no estaba demostrado: este código no vale.
    pub loose: bool,
    /// Para buscar mentiras: lo que cumple cada struct se comprueba aunque esté demostrado.
    pub doubt: bool,
    pub p: Program,
    f: Fx,
    b: Option<Rc<Checked>>,
    out: String,
    globals: String,
    strs: HashMap<String, String>,
    decls: BTreeSet<String>,
    glue_done: HashSet<(Glue, Ty)>,
    glue_todo: Vec<(Glue, Ty)>,
    need: Vec<(usize, bool)>,
    needed: HashSet<(usize, bool)>,
    closed: HashSet<u32>,
    files: Vec<String>,
}

impl Cg {
    pub fn new(p: Program, files: Vec<String>) -> Self {
        Cg {
            foreign: HashSet::new(),
            proved: Default::default(), lean: false, known: Default::default(), loose: false, doubt: std::env::var_os("FRAGUA_DUDA").is_some(), p, f: Fx::default(), b: None, out: String::new(), globals: String::new(), strs: HashMap::new(),
            decls: BTreeSet::new(), glue_done: HashSet::new(), glue_todo: vec![], need: vec![], needed: HashSet::new(), closed: HashSet::new(), files,
        }
    }

    /// Genera el programa entero a partir de sus funciones de entrada.
    pub fn program(&mut self, entries: &[usize], main_result: bool) -> R<String> {
        for e in entries {
            self.want(*e, false);
        }
        loop {
            if let Some((id, bare)) = self.need.pop() {
                self.p.ensure(id)?;
                self.function(id, bare)?;
            } else if let Some((g, t)) = self.glue_todo.pop() {
                self.glue_fn(g, t)?;
            } else {
                break;
            }
        }
        let mut m = String::from("define i32 @main(i32 %c, ptr %v) nounwind {\n  call void @rt_init(i32 %c, ptr %v)\n");
        if !self.foreign.is_empty() {
            self.decl("declare void @rt_c_init() nounwind");
            m.push_str("  call void @rt_c_init()\n");
        }
        if main_result {
            let n = &self.p.cx.insts[entries[0]].name;
            let _ = write!(m, "  %r = call fastcc i64 @{n}()\n  call void @rt_end()\n  %q = trunc i64 %r to i32\n  ret i32 %q\n}}\n");
        } else if entries.len() == 1 {
            let n = &self.p.cx.insts[entries[0]].name;
            let _ = write!(m, "  call fastcc void @{n}()\n  call void @rt_end()\n  ret i32 0\n}}\n");
        } else {
            // Modo pruebas: el primer argumento dice cuál ejecutar.
            m.push_str("  %n = call i64 @rt_test_index()\n  switch i64 %n, label %fin [\n");
            for i in 0..entries.len() {
                let _ = writeln!(m, "    i64 {i}, label %t{i}");
            }
            m.push_str("  ]\n");
            for (i, e) in entries.iter().enumerate() {
                let n = &self.p.cx.insts[*e].name;
                let _ = write!(m, "t{i}:\n  call fastcc void @{n}()\n  br label %fin\n");
            }
            m.push_str("fin:\n  call void @rt_end()\n  ret i32 0\n}\n");
        }
        self.decls.insert("declare void @rt_init(i32, ptr)".into());
        self.decls.insert("declare void @rt_end()".into());
        self.decls.insert("declare i64 @rt_test_index()".into());
        let decls: Vec<_> = self.decls.iter().cloned().collect();
        Ok(format!("{}\n{}\n{}\n{}", decls.join("\n"), self.globals, self.out, m))
    }

    /// Con `bare`, la versión que no mira lo que pide: para quien ha demostrado que lo cumple.
    fn want(&mut self, id: usize, bare: bool) -> String {
        if self.needed.insert((id, bare)) && self.p.cx.fns[self.p.cx.insts[id].fid].body.is_some() {
            self.need.push((id, bare));
        }
        self.name(id, bare)
    }
    fn name(&self, id: usize, bare: bool) -> String {
        let n = &self.p.cx.insts[id].name;
        if bare { format!("{}.ok\"", n.trim_end_matches('"')) } else { n.clone() }
    }

    // ---- escritura ----
    fn e(&mut self, s: impl AsRef<str>) {
        if self.f.term {
            let l = self.label();
            self.at(&l);
        }
        self.f.code.push_str("  ");
        self.f.code.push_str(s.as_ref());
        self.f.code.push('\n');
    }
    fn v(&mut self, s: impl AsRef<str>) -> String {
        let r = self.tmp();
        self.e(format!("{r} = {}", s.as_ref()));
        r
    }
    fn tmp(&mut self) -> String {
        self.f.n += 1;
        format!("%t{}", self.f.n)
    }
    fn label(&mut self) -> String {
        self.f.n += 1;
        format!("b{}", self.f.n)
    }
    fn at(&mut self, l: &str) {
        if !self.f.term {
            let _ = writeln!(self.f.code, "  br label %{l}");
        }
        let _ = writeln!(self.f.code, "{l}:");
        self.f.term = false;
    }
    fn br(&mut self, l: &str) {
        if !self.f.term {
            self.e(format!("br label %{l}"));
            self.f.term = true;
        }
    }
    fn cond(&mut self, c: &str, a: &str, b: &str) {
        self.e(format!("br i1 {c}, label %{a}, label %{b}"));
        self.f.term = true;
    }
    fn dead(&mut self) {
        if !self.f.term {
            self.e("unreachable");
            self.f.term = true;
        }
    }
    fn alloca(&mut self, t: Ty) -> String {
        let l = self.p.cx.layout(t);
        let r = self.tmp();
        let _ = writeln!(self.f.allocas, "  {r} = alloca [{} x i8], align {}", l.size.max(1), l.align);
        r
    }
    fn flag(&mut self) -> String {
        let r = self.tmp();
        let _ = writeln!(self.f.allocas, "  {r} = alloca i1\n  store i1 false, ptr {r}");
        r
    }
    fn decl(&mut self, s: &str) {
        if !self.decls.contains(s) {
            self.decls.insert(s.to_string());
        }
    }

    fn t(&mut self, x: &X) -> Ty {
        let b = self.b.clone().unwrap();
        b.body.t(&mut self.p.cx, x.ty)
    }
    fn ty(&mut self, t: Ty) -> Ty {
        let b = self.b.clone().unwrap();
        b.body.t(&mut self.p.cx, t)
    }
    fn size(&mut self, t: Ty) -> u64 {
        self.p.cx.layout(t).size
    }
    fn rep(&mut self, t: Ty) -> Rep {
        Rep::Scalar(
            match self.p.cx.k(t) {
                K::Never | K::Var(_) => return Rep::Void,
                K::Bool => "i1",
                K::Char => "i32",
                K::Int(b, _) => match b {
                    8 => "i8",
                    16 => "i16",
                    32 => "i32",
                    _ => "i64",
                },
                K::F32 => "float",
                K::F64 => "double",
                K::Str | K::Slice(_) => VIEW,
                K::Ptr(_) | K::Ref(_) | K::RefMut(_) | K::Closure(_) => "ptr",
                K::Tuple(_) | K::Adt(..) => return if self.size(t) == 0 { Rep::Void } else { Rep::Mem },
            }
            .into(),
        )
    }
    fn all_f64(&mut self, t: Ty) -> bool {
        match self.p.cx.k(t) {
            K::F64 => true,
            K::Tuple(_) | K::Adt(..) => {
                let fs = self.p.cx.fields(t);
                let plain = self.p.cx.layout(t).tag == Tag::None;
                plain && fs.iter().flatten().all(|f| self.all_f64(*f))
            }
            _ => false,
        }
    }
    /// Tipo con el que un agregado pequeño cabe en registros.
    fn coerced(&mut self, t: Ty) -> Option<String> {
        let s = self.size(t);
        if s > 16 {
            None
        } else if self.all_f64(t) {
            Some(format!("[{} x double]", s / 8))
        } else if s % 8 == 0 {
            Some(format!("[{} x i64]", s / 8))
        } else {
            Some(format!("i{}", s * 8))
        }
    }
    fn pass(&mut self, m: Mode, t: Ty) -> Pass {
        if m == Mode::Mut {
            return if matches!(self.p.cx.k(t), K::Slice(_)) { Pass::Direct(VIEW.into()) } else { Pass::Ptr };
        }
        if m == Mode::Read && !self.p.cx.is_copy(t) {
            return Pass::Ptr;
        }
        match self.rep(t) {
            Rep::Void => Pass::None,
            Rep::Scalar(s) => Pass::Direct(s),
            Rep::Mem if m == Mode::Move => Pass::Ptr,
            Rep::Mem => self.coerced(t).map_or(Pass::Ptr, Pass::Coerced),
        }
    }

    fn load(&mut self, t: Ty, p: &str) -> String {
        match self.rep(t) {
            Rep::Scalar(s) if s == "i1" => {
                let b = self.v(format!("load i8, ptr {p}"));
                self.v(format!("trunc i8 {b} to i1"))
            }
            Rep::Scalar(s) => {
                let a = self.p.cx.layout(t).align;
                self.v(format!("load {s}, ptr {p}, align {a}"))
            }
            _ => String::new(),
        }
    }
    fn store(&mut self, t: Ty, v: &str, p: &str) {
        match self.rep(t) {
            Rep::Scalar(s) if s == "i1" => {
                let b = self.v(format!("zext i1 {v} to i8"));
                self.e(format!("store i8 {b}, ptr {p}"));
            }
            Rep::Scalar(s) => {
                let a = self.p.cx.layout(t).align;
                self.e(format!("store {s} {v}, ptr {p}, align {a}"))
            }
            _ => {}
        }
    }
    fn copy(&mut self, t: Ty, src: &str, dst: &str) {
        let l = self.p.cx.layout(t);
        if l.size == 0 || src == dst {
            return;
        }
        if let Rep::Scalar(_) = self.rep(t) {
            let v = self.load(t, src);
            return self.store(t, &v, dst);
        }
        self.decl("declare void @llvm.memcpy.p0.p0.i64(ptr noalias writeonly, ptr noalias readonly, i64, i1 immarg)");
        self.e(format!("call void @llvm.memcpy.p0.p0.i64(ptr align {a} {dst}, ptr align {a} {src}, i64 {}, i1 false)", l.size, a = l.align));
    }
    fn off(&mut self, p: &str, o: u64) -> String {
        if o == 0 { p.to_string() } else { self.v(format!("getelementptr inbounds i8, ptr {p}, i64 {o}")) }
    }
    fn elem(&mut self, t: Ty, p: &str, i: &str) -> String {
        let s = self.size(t);
        self.v(format!("getelementptr inbounds [{s} x i8], ptr {p}, i64 {i}"))
    }
    fn parts(&mut self, v: &str) -> (String, String) {
        (self.v(format!("extractvalue {VIEW} {v}, 0")), self.v(format!("extractvalue {VIEW} {v}, 1")))
    }
    fn view(&mut self, p: &str, n: &str) -> String {
        let a = self.v(format!("insertvalue {VIEW} undef, ptr {p}, 0"));
        self.v(format!("insertvalue {VIEW} {a}, i64 {n}, 1"))
    }

    fn string(&mut self, s: &str) -> String {
        if s.is_empty() {
            return "@.nada".into();
        }
        if let Some(n) = self.strs.get(s) {
            return n.clone();
        }
        let n = format!("@.s{}", self.strs.len());
        let mut e = String::new();
        for b in s.bytes() {
            if (32..127).contains(&b) && b != b'"' && b != b'\\' { e.push(b as char) } else { let _ = write!(e, "\\{b:02X}"); }
        }
        let _ = writeln!(self.globals, "{n} = private unnamed_addr constant [{} x i8] c\"{e}\"", s.len());
        self.strs.insert(s.into(), n.clone());
        n
    }
    fn lit(&mut self, s: &str) -> String {
        if s.is_empty() && !self.globals.contains("@.nada =") {
            self.globals.push_str("@.nada = private unnamed_addr constant [1 x i8] zeroinitializer\n");
        }
        format!("{{ ptr {}, i64 {} }}", self.string(s), s.len())
    }
    fn loc(&mut self, p: Pos) -> String {
        let s = format!("{}:{}:{}\0", self.files[p.file as usize], p.line, p.col);
        self.string(&s)
    }

    /// Salta a un aviso y termina si `bad` es cierto.
    /// Seguro que calcularlo no imprime nada.
    fn quiet(&self, x: &X) -> bool {
        match &x.k {
            XK::Int(_) | XK::Float(_) | XK::Bool(_) | XK::Char(_) | XK::Str(_) | XK::Local(_) => true,
            XK::Field(a, _) | XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) | XK::Neg(a) | XK::Not(a) | XK::Cast(a, _) => self.quiet(a),
            XK::Index(a, b) | XK::Bin(_, a, b) => self.quiet(a) && self.quiet(b),
            XK::Call { fid, args, .. } => self.p.cx.fns[*fid].is_std && args.iter().all(|a| self.quiet(&a.1)),
            _ => false,
        }
    }
    fn trap_if(&mut self, bad: &str, call: &str, args: &str, pos: Pos) {
        use crate::prove::Why;
        let why = match call {
            "rt_overflow" => Some(Why::Overflow),
            "rt_bounds" | "rt_slice" | "rt_cut_panic" => Some(Why::Bounds),
            "rt_cast" => Some(Why::Cast),
            "rt_div_zero" => Some(Why::Zero),
            _ => None,
        };
        if why.is_some_and(|w| self.f.safe.contains(&(w, pos))) {
            return;
        }
        let (t, ok) = (self.label(), self.label());
        self.decl("declare i1 @llvm.expect.i1(i1, i1)");
        let c = self.v(format!("call i1 @llvm.expect.i1(i1 {bad}, i1 false)"));
        self.cond(&c, &t, &ok);
        self.at(&t);
        let l = self.loc(pos);
        let sig: Vec<&str> = args.split(", ").filter(|s| !s.is_empty()).map(|a| a.split(' ').next().unwrap()).chain(["ptr"]).collect();
        self.decl(&format!("declare void @{call}({}) cold noreturn nounwind", sig.join(", ")));
        let sep = if args.is_empty() { "" } else { ", " };
        self.e(format!("call void @{call}({args}{sep}ptr {l})"));
        self.dead();
        self.at(&ok);
    }

    // ---- destrucción ----
    fn drop_at(&mut self, t: Ty, p: &str) {
        if self.p.cx.needs_drop(t) {
            let g = self.glue(Glue::Drop, t);
            self.e(format!("call fastcc void {g}(ptr {p})"));
        }
    }
    fn emit_drops(&mut self, from: usize) {
        if self.f.term {
            return;
        }
        for i in (from..self.f.scopes.len()).rev() {
            for d in self.f.scopes[i].clone().into_iter().rev() {
                match &d.flag {
                    None => self.drop_at(d.ty, &d.ptr),
                    Some(f) => {
                        let v = self.v(format!("load i1, ptr {f}"));
                        let (y, n) = (self.label(), self.label());
                        self.cond(&v, &y, &n);
                        self.at(&y);
                        self.drop_at(d.ty, &d.ptr);
                        self.at(&n);
                    }
                }
            }
        }
    }
    fn scoped<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.f.scopes.push(vec![]);
        let r = f(self)?;
        let n = self.f.scopes.len() - 1;
        self.emit_drops(n);
        self.f.scopes.pop();
        Ok(r)
    }
    /// Si algo sale con return, ? o break antes de `unguard`, este valor se destruye.
    fn guard(&mut self, t: Ty, p: &str) {
        if self.p.cx.needs_drop(t) {
            self.f.guards += 1;
            let guard = self.f.guards;
            self.f.scopes.last_mut().unwrap().push(DropItem { ptr: p.into(), ty: t, flag: None, guard });
        }
    }
    fn unguard(&mut self, mark: u32) {
        self.f.scopes.last_mut().unwrap().retain(|d| d.guard <= mark);
    }
    /// Da de alta una variable con valor para que se destruya al salir.
    fn own_local(&mut self, l: u32, scope: usize) {
        let b = self.b.clone().unwrap();
        let t = b.body.locals[l as usize].ty;
        if !self.p.cx.needs_drop(t) {
            return;
        }
        let flag = if b.moved_ever[l as usize] {
            let f = match &self.f.flags[l as usize] {
                Some(f) => f.clone(),
                None => self.flag(),
            };
            self.e(format!("store i1 true, ptr {f}"));
            self.f.flags[l as usize] = Some(f.clone());
            Some(f)
        } else {
            None
        };
        let ptr = self.f.locals[l as usize].clone();
        self.f.scopes[scope].push(DropItem { ptr, ty: t, flag, guard: 0 });
    }
    fn local_mem(&mut self, l: u32) -> String {
        if self.f.locals[l as usize].is_empty() {
            let t = self.b.as_ref().unwrap().body.locals[l as usize].ty;
            self.f.locals[l as usize] = self.alloca(t);
        }
        self.f.locals[l as usize].clone()
    }

    // ---- funciones ----
    fn begin(&mut self, n_locals: usize, ret: Ty) -> Fx {
        let f = Fx {
            locals: vec![String::new(); n_locals], flags: vec![None; n_locals], ret_label: "fin".into(), ret_ty: Some(ret), ..Fx::default()
        };
        let old = std::mem::replace(&mut self.f, f);
        self.f.scopes.push(vec![]);
        old
    }
    /// Cierra la función en curso y la escribe.
    fn end(&mut self, old: Fx, name: &str, mut params: Vec<String>, attrs: &str) {
        let ret = self.f.ret_ty.unwrap();
        self.br("fin");
        self.f.term = true;
        let (rt, code) = match self.rep(ret) {
            Rep::Void => ("void".to_string(), "  ret void\n".to_string()),
            Rep::Scalar(s) if self.f.acc.is_some() => {
                let (acc, pos) = self.f.acc.clone().unwrap();
                let g = if matches!(self.p.cx.k(ret), K::Int(_, true)) { "s" } else { "u" };
                let l = self.loc(pos);
                self.decl(&format!("declare {{ {s}, i1 }} @llvm.{g}add.with.overflow.{s}({s}, {s})"));
                self.decl("declare void @rt_overflow(ptr) cold noreturn nounwind");
                (s.clone(), format!(
                    "  %rv = load {s}, ptr {r}\n  %ra = load {s}, ptr {acc}\n  %rs = call {{{s}, i1}} @llvm.{g}add.with.overflow.{s}({s} %ra, {s} %rv)\n  %rt = extractvalue {{{s}, i1}} %rs, 0\n  %rb = extractvalue {{{s}, i1}} %rs, 1\n  br i1 %rb, label %rbad, label %rok\nrbad:\n  call void @rt_overflow(ptr {l})\n  unreachable\nrok:\n  ret {s} %rt\n",
                    r = self.f.ret_ptr))
            }
            Rep::Scalar(s) if s == "i1" => ("i1".into(), format!("  %rb = load i8, ptr {p}\n  %rv = trunc i8 %rb to i1\n  ret i1 %rv\n", p = self.f.ret_ptr)),
            Rep::Scalar(s) => (s.clone(), format!("  %rv = load {s}, ptr {}\n  ret {s} %rv\n", self.f.ret_ptr)),
            Rep::Mem => match self.coerced(ret) {
                Some(s) => (s.clone(), format!("  %rv = load {s}, ptr {}, align {}\n  ret {s} %rv\n", self.f.ret_ptr, self.p.cx.layout(ret).align)),
                None => {
                    params.insert(0, "ptr noalias writable %ret".into());
                    ("void".into(), "  ret void\n".into())
                }
            },
        };
        let f = std::mem::replace(&mut self.f, old);
        let body = format!("{}{}{}{code}", f.allocas, f.code, if f.code.contains("\nfin:\n") { "" } else { "fin:\n" });
        let ps = params.join(", ");
        // Una función pequeña que se llama a sí misma lleva dentro un nivel de su propia
        // recursión: se hacen muchas menos llamadas de verdad.
        let me = format!("@{name}(");
        let mine = |l: &str| l.contains(&me) && !l.ends_with("cold noinline");
        let calls = body.lines().filter(|l| mine(l)).count();
        let mut outer = None;
        if (1..=4).contains(&calls) && body.lines().count() * calls <= 400 {
            let inner = match name.strip_suffix('"') {
                Some(n) => format!("@{n}.in\"("),
                None => format!("@{name}.in("),
            };
            outer = Some(body.lines().map(|l| if mine(l) { l.replace(&me, &inner) } else { l.to_string() } + "\n").collect::<String>());
            let _ = write!(self.out, "define internal fastcc {rt} {inner}{ps}) nounwind alwaysinline {PROBE}{{\nentry:\n{body}}}\n\n");
        }
        let _ = write!(self.out, "define internal fastcc {rt} @{name}({ps}) nounwind {attrs}{PROBE}{{\nentry:\n{}}}\n\n", outer.as_ref().unwrap_or(&body));
    }
    /// `f(...)` y `a + f(...)` al final de la propia `f`: en vez de llamar, se cambian los
    /// parámetros y se vuelve al principio, así que no gastan pila. Sumar en otro orden
    /// podría desbordar a mitad aunque el total quepa: ese caso raro llama de verdad y suma
    /// en 128 bits. Así nunca falla donde el orden normal no fallaría.
    fn tail(&mut self, x: &X) -> R<bool> {
        let Some(id) = self.f.tail else { return Ok(false) };
        if self.f.scopes.iter().flatten().next().is_some() {
            return Ok(false);
        }
        let b = self.b.clone().unwrap();
        let me = |s: &mut Self, x: &X| matches!(&x.k, XK::Call { fid, targs, .. } if *fid == s.p.cx.insts[id].fid && s.p.callee(&b.body, *fid, targs) == id);
        let t = self.t(x);
        let (sum, call, pos) = match &x.k {
            XK::Call { .. } if me(self, x) => (None, x, x.pos),
            XK::Bin("+", a, c) if matches!(self.p.cx.k(t), K::Int(..)) => {
                if me(self, c) {
                    (Some(a), &**c, x.pos)
                } else if me(self, a) && matches!(c.k, XK::Int(_)) {
                    (Some(c), &**a, x.pos)
                } else {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        };
        // Volver arriba no pasa por lo que pide la función.
        if self.f.bare && !self.f.safe.contains(&(crate::prove::Why::Requires, call.pos)) {
            return Ok(false);
        }
        let XK::Call { args, .. } = &call.k else { unreachable!() };
        // Una vista solo vale si no puede mirar algo de esta vuelta.
        fn steady(x: &X) -> bool {
            match &x.k {
                XK::Str(_) | XK::Local(_) => true,
                XK::Field(a, _) | XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) | XK::SliceRange(a, ..) => steady(a),
                _ => false,
            }
        }
        fn same(x: &X, l: u32) -> bool {
            match &x.k {
                XK::Local(v) => *v == l,
                XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) => same(a, l),
                _ => false,
            }
        }
        let mut sets = vec![];
        for ((m, a), (_, l)) in args.iter().zip(&b.body.params) {
            if same(a, *l) {
                continue;
            }
            let at = self.t(a);
            let ok = *m != Mode::Mut && match self.p.cx.k(at) {
                K::Int(..) | K::F64 | K::F32 | K::Bool | K::Char => true,
                K::Str | K::Slice(_) => steady(a),
                _ => false,
            };
            if !ok {
                return Ok(false);
            }
            sets.push((a, *l, at));
        }
        let sum = match sum {
            Some(a) => Some(self.scoped(|s| s.val(a))?),
            None => None,
        };
        let mut vals = vec![];
        for (a, l, at) in sets {
            if self.f.term {
                return Ok(true);
            }
            let v = self.scoped(|s| s.val(a))?;
            vals.push((l, at, v));
        }
        if self.f.term {
            return Ok(true);
        }
        for (l, at, v) in vals {
            let m = self.local_mem(l);
            self.store(at, &v, &m);
        }
        if let Some(v) = sum {
            let K::Int(bits, s) = *self.p.cx.k(t) else { unreachable!() };
            let (ty, g, ext) = (format!("i{bits}"), if s { "s" } else { "u" }, if s { "sext" } else { "zext" });
            if self.f.acc.is_none() {
                let m = self.tmp();
                let _ = writeln!(self.f.allocas, "  {m} = alloca {ty}\n  store {ty} 0, ptr {m}");
                self.f.acc = Some((m, pos));
            }
            let m = self.f.acc.clone().unwrap().0;
            let o = self.v(format!("load {ty}, ptr {m}"));
            self.decl(&format!("declare {{ {ty}, i1 }} @llvm.{g}add.with.overflow.{ty}({ty}, {ty})"));
            let r = self.v(format!("call {{{ty}, i1}} @llvm.{g}add.with.overflow.{ty}({ty} {o}, {ty} {v})"));
            let n = self.v(format!("extractvalue {{{ty}, i1}} {r}, 0"));
            let bad = self.v(format!("extractvalue {{{ty}, i1}} {r}, 1"));
            let (slow, ok) = (self.label(), self.label());
            self.cond(&bad, &slow, &ok);
            self.at(&slow);
            let mut out = vec![];
            for (mode, l) in &b.body.params {
                let lt = b.body.locals[*l as usize].ty;
                let p = self.local_mem(*l);
                // Los que llegan por referencia guardan un puntero en su sitio.
                let how = match self.p.cx.k(lt) {
                    K::Ref(_) | K::RefMut(_) => Pass::Direct("ptr".into()),
                    _ => self.pass(*mode, lt),
                };
                match how {
                    Pass::None => {}
                    Pass::Direct(s) if s == "i1" => {
                        let v = self.load(lt, &p);
                        out.push(format!("i1 {v}"))
                    }
                    Pass::Direct(s) | Pass::Coerced(s) => {
                        let al = self.p.cx.layout(lt).align;
                        let v = self.v(format!("load {s}, ptr {p}, align {al}"));
                        out.push(format!("{s} {v}"))
                    }
                    Pass::Ptr => out.push(format!("ptr {p}")),
                }
            }
            let name = self.p.cx.insts[id].name.clone();
            let rest = self.v(format!("call fastcc {ty} @{name}({}) cold noinline", out.join(", ")));
            let w: Vec<String> = [&o, &v, &rest].iter().map(|x| self.v(format!("{ext} {ty} {x} to i128"))).collect();
            let s1 = self.v(format!("add i128 {}, {}", w[0], w[1]));
            let s2 = self.v(format!("add i128 {s1}, {}", w[2]));
            let low = self.v(format!("trunc i128 {s2} to {ty}"));
            let back = self.v(format!("{ext} {ty} {low} to i128"));
            let bad = self.v(format!("icmp ne i128 {back}, {s2}"));
            self.trap_if(&bad, "rt_overflow", "", pos);
            let rp = self.f.ret_ptr.clone();
            self.e(format!("store {ty} {low}, ptr {rp}"));
            self.e(format!("store {ty} 0, ptr {m}"));
            self.br("fin");
            self.at(&ok);
            self.e(format!("store {ty} {n}, ptr {m}"));
        }
        self.br("top");
        Ok(true)
    }

    fn ret_slot(&mut self, ret: Ty) {
        let big = self.rep(ret) == Rep::Mem && self.coerced(ret).is_none();
        self.f.ret_ptr = if big { "%ret".into() } else { self.alloca(ret) };
    }

    /// Recibe los parámetros en sus variables.
    fn params(&mut self, ps: &[(Mode, u32)]) -> Vec<String> {
        let b = self.b.clone().unwrap();
        let mut out = vec![];
        for (i, (m, l)) in ps.iter().enumerate() {
            let t = b.body.locals[*l as usize].ty;
            let a = format!("%a{i}");
            let by_ref = match self.p.cx.k(t) {
                K::Ref(u) if *m == Mode::Read => Some((*u, "noalias readonly")),
                K::RefMut(u) if *m == Mode::Mut => Some((*u, "noalias")),
                _ => None,
            };
            if let Some((u, attr)) = by_ref {
                let l2 = self.p.cx.layout(u);
                out.push(format!("ptr {attr} nonnull align {} dereferenceable({}) {a}", l2.align, l2.size.max(1)));
                let m = self.local_mem(*l);
                self.e(format!("store ptr {a}, ptr {m}"));
                continue;
            }
            match self.pass(if *m == Mode::Mut { Mode::Read } else { *m }, t) {
                Pass::None => {
                    self.local_mem(*l);
                }
                Pass::Direct(s) => {
                    out.push(format!("{s} {a}"));
                    let m = self.local_mem(*l);
                    self.store(t, &a, &m);
                }
                Pass::Coerced(s) => {
                    out.push(format!("{s} {a}"));
                    let m = self.local_mem(*l);
                    let al = self.p.cx.layout(t).align;
                    self.e(format!("store {s} {a}, ptr {m}, align {al}"));
                }
                Pass::Ptr => {
                    out.push(format!("ptr noalias {a}"));
                    self.f.locals[*l as usize] = a;
                }
            }
            if *m == Mode::Move {
                self.own_local(*l, 0);
            }
        }
        out
    }

    fn function(&mut self, id: usize, bare: bool) -> R<()> {
        let Some(Some(Slot::Done(c, _))) = self.p.slots.get(id) else { unreachable!() };
        let c = c.clone();
        let old_b = self.b.replace(c.clone());
        let b = &c.body;
        let old = self.begin(b.locals.len(), b.ret);
        self.ret_slot(b.ret);
        let ps = self.params(&b.params);
        let proved = self.proved.contains(&id);
        self.f.me = id;
        let fid = self.p.cx.insts[id].fid;
        if !self.p.cx.fns[fid].is_std && (self.lean || proved) {
            self.f.safe = crate::prove::safe(&mut self.p, &mut self.known, id);
            if !self.lean {
                // Sin `--prove` solo se quita lo que promete.
                self.f.safe.retain(|w| w.0 == crate::prove::Why::Law);
            }
        }
        if b.result.is_none() || proved {
            self.f.tail = Some(id);
            self.at("top");
        }
        self.f.bare = bare;
        for r in b.requires.iter().filter(|_| !bare) {
            let v = self.scoped(|s| s.val(r))?;
            let bad = self.v(format!("xor i1 {v}, true"));
            self.trap_if(&bad, "rt_requires", "", r.pos);
        }
        if !proved && b.result.is_some() {
            self.f.keep = 1;
            for o in &b.olds {
                self.scoped(|s| s.val(o))?;
            }
        }
        let rp = self.f.ret_ptr.clone();
        self.scoped(|s| s.into(&b.root, &rp))?;
        self.emit_drops(self.f.keep);
        if let (Some(r), false) = (b.result, proved) {
            self.br("fin");
            self.at("fin");
            let t = b.locals[r as usize].ty;
            if t == b.ret {
                self.f.locals[r as usize] = rp;
            } else {
                let m = self.local_mem(r);
                self.e(format!("store ptr {rp}, ptr {m}"));
            }
            for e in b.ensures.iter().filter(|_| !proved) {
                let v = self.scoped(|s| s.val(e))?;
                let bad = self.v(format!("xor i1 {v}, true"));
                self.trap_if(&bad, "rt_ensures", "", e.pos);
            }
            self.emit_drops(0);
            // La etiqueta `fin` ya está abierta: `end` añade solo el retorno.
            self.f.term = true;
            let name = self.name(id, bare);
            self.end(old, &name, ps, "");
        } else {
            let name = self.name(id, bare);
            self.end(old, &name, ps, "");
        }
        self.b = old_b;
        Ok(())
    }

    fn closure(&mut self, i: usize) -> R<String> {
        let c = self.b.clone().unwrap();
        let cl = &c.body.closures[i];
        // Entorno: un puntero por variable capturada.
        let env = self.tmp();
        let n = cl.captures.len().max(1);
        let _ = writeln!(self.f.allocas, "  {env} = alloca [{n} x ptr]");
        for (k, l) in cl.captures.iter().enumerate() {
            let m = self.local_mem(*l);
            let s = self.off(&env, 8 * k as u64);
            self.e(format!("store ptr {m}, ptr {s}"));
        }
        let (start, safe, me) = (self.out.len(), self.f.safe.clone(), self.f.me);
        let old = self.begin(c.body.locals.len(), cl.ret);
        (self.f.safe, self.f.me) = (safe, me);
        self.ret_slot(cl.ret);
        for (k, l) in cl.captures.iter().enumerate() {
            let s = self.off("%env", 8 * k as u64);
            self.f.locals[*l as usize] = self.v(format!("load ptr, ptr {s}, !invariant.load !0"));
        }
        let mut ps = vec!["ptr noalias readonly %env".to_string()];
        ps.extend(self.params(&cl.params));
        let rp = self.f.ret_ptr.clone();
        self.scoped(|s| s.into(&cl.body, &rp))?;
        self.emit_drops(0);
        // `sret` debe ir el primero, así que el entorno se inserta después.
        self.end(old, &format!("clo.{}", cl.gid), ps, "inlinehint ");
        // La función puede escribirse dos veces, pero sus cierres solo una.
        if !self.closed.insert(cl.gid) {
            self.out.truncate(start);
        }
        if !self.globals.contains("!0 = !{}") {
            self.globals.push_str("!0 = !{}\n");
        }
        Ok(env)
    }

    // ---- llamadas ----
    fn emit_call(&mut self, name: &str, mut args: Vec<String>, ret: Ty, dst: Option<&str>, c_abi: bool) -> String {
        let cc = if c_abi { "" } else { "fastcc " };
        match self.rep(ret) {
            Rep::Void => {
                self.e(format!("call {cc}void @{name}({})", args.join(", ")));
                if ret == NEVER {
                    self.dead();
                }
                String::new()
            }
            Rep::Scalar(s) => {
                let v = self.v(format!("call {cc}{s} @{name}({})", args.join(", ")));
                if let Some(d) = dst {
                    self.store(ret, &v, d);
                }
                v
            }
            Rep::Mem => {
                let d = match dst {
                    Some(d) => d.to_string(),
                    None => self.alloca(ret),
                };
                match self.coerced(ret) {
                    Some(s) => {
                        let v = self.v(format!("call {cc}{s} @{name}({})", args.join(", ")));
                        let a = self.p.cx.layout(ret).align;
                        self.e(format!("store {s} {v}, ptr {d}, align {a}"));
                    }
                    None => {
                        args.insert(0, format!("ptr {d}"));
                        self.e(format!("call {cc}void @{name}({})", args.join(", ")));
                    }
                }
                d
            }
        }
    }

    fn arg(&mut self, m: Mode, a: &X, out: &mut Vec<String>) -> R<()> {
        let t = self.t(a);
        match self.pass(m, t) {
            Pass::None => {
                self.val(a)?;
            }
            Pass::Direct(s) => {
                let v = self.val(a)?;
                out.push(format!("{s} {v}"));
            }
            Pass::Coerced(s) => {
                let p = if Self::is_place(a) { self.place(a)? } else { self.val(a)? };
                let al = self.p.cx.layout(t).align;
                let v = self.v(format!("load {s}, ptr {p}, align {al}"));
                out.push(format!("{s} {v}"));
            }
            Pass::Ptr => {
                let p = if m == Mode::Move || self.p.cx.is_copy(t) && m == Mode::Read { self.val(a)? } else { self.place(a)? };
                if m == Mode::Move {
                    self.guard(t, &p);
                }
                out.push(format!("ptr {p}"));
            }
        }
        Ok(())
    }

    /// Llama a la función de C `sym` con los parámetros de la función en la que está.
    fn foreign(&mut self, sym: Name, ret: Ty, pos: Pos) -> String {
        let b = self.b.clone().unwrap();
        // Hay sistemas en los que C espera los enteros pequeños ya extendidos.
        let wide = |k: &K| match k {
            K::Bool | K::Int(8 | 16, false) => " zeroext",
            K::Int(8 | 16, true) => " signext",
            _ => "",
        };
        let (mut args, mut texts) = (vec![], vec![]);
        for (_, l) in &b.body.params {
            let t = b.body.locals[*l as usize].ty;
            let m = self.local_mem(*l);
            let k = self.p.cx.k(t).clone();
            match k {
                K::Str | K::Slice(_) => {
                    let v = self.v(format!("load {VIEW}, ptr {m}"));
                    let p = self.v(format!("extractvalue {VIEW} {v}, 0"));
                    if k != K::Str {
                        args.push(format!("ptr {p}"));
                        continue;
                    }
                    let n = self.v(format!("extractvalue {VIEW} {v}, 1"));
                    let at = self.loc(pos);
                    self.decl("declare ptr @rt_c_in(ptr, i64, ptr) nounwind");
                    let c = self.v(format!("call ptr @rt_c_in(ptr {p}, i64 {n}, ptr {at})"));
                    args.push(format!("ptr {c}"));
                    texts.push(c);
                }
                K::Ref(_) | K::RefMut(_) => {
                    let p = self.v(format!("load ptr, ptr {m}"));
                    args.push(format!("ptr {p}"));
                }
                _ => {
                    let Rep::Scalar(s) = self.rep(t) else {
                        // Un struct va por puntero, a la copia que ya tiene esta función.
                        args.push(format!("ptr {m}"));
                        continue;
                    };
                    let v = self.load(t, &m);
                    args.push(format!("{s}{} {v}", wide(&k)));
                }
            }
        }
        self.decl("declare void @rt_c_sync() nounwind");
        self.e("call void @rt_c_sync()");
        // El 1 inicial evita que LLVM la confunda con otra suya del mismo nombre.
        let name = format!("@\"\\01{sym}\"");
        let r = match self.rep(ret) {
            // Al volver, C no garantiza nada de los bits que sobran.
            Rep::Scalar(s) => s,
            _ => "void".into(),
        };
        if self.foreign.insert(sym) {
            let sig: Vec<_> = args.iter().map(|a| a.rsplit_once(' ').unwrap().0).collect();
            let d = format!("declare {r} {name}({}) nounwind", sig.join(", "));
            self.decl(&d);
        }
        let call = format!("call {r} {name}({}) nounwind", args.join(", "));
        let v = if r == "void" {
            self.e(call);
            String::new()
        } else {
            self.v(call)
        };
        for c in texts {
            self.decl("declare void @rt_c_out(ptr) nounwind");
            self.e(format!("call void @rt_c_out(ptr {c})"));
        }
        v
    }

    fn call(&mut self, x: &X, dst: Option<&str>) -> R<String> {
        let ret = self.t(x);
        let mut out = vec![];
        let (name, args, c_abi) = match &x.k {
            XK::Call { fid, targs, args } => {
                let b = self.b.clone().unwrap();
                let id = self.p.callee(&b.body, *fid, targs);
                let bare = self.f.safe.contains(&(crate::prove::Why::Requires, x.pos)) && !self.p.cx.fns[*fid].requires.is_empty();
                let name = self.want(id, bare);
                (name, args, self.p.cx.fns[*fid].body.is_none())
            }
            XK::CallLocal(l, args) => {
                let m = self.local_mem(*l);
                let env = self.v(format!("load ptr, ptr {m}"));
                out.push(format!("ptr {env}"));
                let K::Closure(g) = *self.p.cx.k(self.b.as_ref().unwrap().body.locals[*l as usize].ty) else { unreachable!() };
                (format!("clo.{g}"), args, false)
            }
            _ => unreachable!(),
        };
        let mark = self.f.guards;
        for (m, a) in args {
            if let XK::Closure(i) = a.k {
                let env = self.closure(i)?;
                out.push(format!("ptr {env}"));
            } else {
                self.arg(*m, a, &mut out)?;
            }
        }
        self.unguard(mark);
        if c_abi {
            let r = match self.rep(ret) {
                Rep::Scalar(s) => s,
                _ => "void".into(),
            };
            let sig: Vec<String> = out.iter().map(|a| a.rsplit_once(' ').unwrap().0.to_string()).collect();
            self.decl(&format!("declare {r} @{name}({}) nounwind", sig.join(", ")));
        }
        Ok(self.emit_call(&name, out, ret, dst, c_abi))
    }

    /// Llama a un método por su nombre con argumentos ya preparados.
    fn call_method(&mut self, head: &'static str, m: &'static str, targs: Vec<Ty>, args: Vec<String>, ret: Ty, dst: Option<&str>) -> R<String> {
        let fid = self.p.cx.methods[&(head, m)];
        let id = self.p.cx.inst(fid, targs);
        self.p.ensure(id)?;
        let n = self.want(id, false);
        Ok(self.emit_call(&n, args, ret, dst, false))
    }
    fn push_str(&mut self, out: &str, v: &str) -> R<()> {
        self.call_method("String", "push_str", vec![], vec![format!("ptr {out}"), format!("{VIEW} {v}")], UNIT, None).map(|_| ())
    }

    // ---- expresiones ----
    fn is_place(x: &X) -> bool {
        matches!(x.k, XK::Local(_) | XK::Field(..) | XK::Index(..) | XK::Deref(_))
    }

    fn place(&mut self, x: &X) -> R<String> {
        match &x.k {
            XK::Local(l) => Ok(self.local_mem(*l)),
            XK::Field(b, i) => {
                let p = self.place(b)?;
                let t = self.t(b);
                let o = self.p.cx.layout(t).offs[0][*i as usize];
                Ok(self.off(&p, o))
            }
            XK::Deref(e) => match &e.k {
                XK::AddrOf(p) => self.place(p),
                _ => self.val(e),
            },
            XK::Index(b, i) => {
                let bt = self.t(b);
                let et = self.t(x);
                let (p, n, i) = match self.p.cx.k(bt).clone() {
                    K::Ptr(_) => {
                        let p = self.val(b)?;
                        let i = self.val(i)?;
                        return Ok(if i == "0" { p } else { self.elem(et, &p, &i) });
                    }
                    K::Slice(_) | K::Str => {
                        let v = self.val(b)?;
                        let i = self.val(i)?;
                        let (p, n) = self.parts(&v);
                        (p, n, i)
                    }
                    _ => {
                        let h = self.place(b)?;
                        let i = self.val(i)?;
                        let (p, n) = self.list_parts(bt, &h);
                        (p, n, i)
                    }
                };
                let bad = self.v(format!("icmp uge i64 {i}, {n}"));
                self.trap_if(&bad, "rt_bounds", &format!("i64 {i}, i64 {n}"), x.pos);
                Ok(self.elem(et, &p, &i))
            }
            _ => {
                let t = self.t(x);
                let v = self.val(x)?;
                match self.rep(t) {
                    Rep::Mem => {
                        if self.p.cx.needs_drop(t) {
                            self.f.scopes.last_mut().unwrap().push(DropItem { ptr: v.clone(), ty: t, flag: None, guard: 0 });
                        }
                        Ok(v)
                    }
                    _ => {
                        let m = self.alloca(t);
                        self.store(t, &v, &m);
                        Ok(m)
                    }
                }
            }
        }
    }
    fn list_parts(&mut self, t: Ty, h: &str) -> (String, String) {
        let l = self.p.cx.layout(t);
        let a = self.off(h, l.offs[0][0]);
        let b = self.off(h, l.offs[0][1]);
        (self.v(format!("load ptr, ptr {a}, align 8")), self.v(format!("load i64, ptr {b}, align 8")))
    }

    /// Valor escalar, o puntero a memoria cuyo contenido pasa a ser de quien llama.
    fn val(&mut self, x: &X) -> R<String> {
        let t = self.t(x);
        let rep = self.rep(t);
        if let (Rep::Mem, XK::Local(l)) = (&rep, &x.k) {
            if !self.p.cx.is_copy(t) {
                let m = self.local_mem(*l);
                self.unflag(*l);
                return Ok(m);
            }
        }
        if rep == Rep::Mem {
            let m = self.alloca(t);
            self.into(x, &m)?;
            return Ok(m);
        }
        if Self::is_place(x) {
            let p = self.place(x)?;
            return Ok(self.load(t, &p));
        }
        Ok(match &x.k {
            XK::Int(v) => match self.p.cx.k(t) {
                K::F64 | K::F32 => self.float(*v as f64, t),
                _ => {
                    if let K::Int(b, s) = *self.p.cx.k(t) {
                        let (lo, hi) = range(b, s);
                        if *v < lo || *v > hi {
                            let n = self.p.cx.show(t);
                            crate::bail!(x.pos, "{v} no cabe en {n}", "{v} does not fit in {n}");
                        }
                    }
                    v.to_string()
                }
            },
            XK::Float(v) => self.float(*v, t),
            XK::Bool(b) => b.to_string(),
            XK::Char(c) => c.to_string(),
            XK::Str(s) => self.lit(s),
            XK::Unit => String::new(),
            XK::Foreign(sym) => self.foreign(sym, t, x.pos),
            XK::AddrOf(p) => self.place(p)?,
            XK::ToView(b) => {
                let bt = self.t(b);
                let h = self.place(b)?;
                let (p, n) = self.list_parts(bt, &h);
                self.view(&p, &n)
            }
            XK::SliceRange(b, lo, hi, incl) => {
                let v = self.val(b)?;
                let lo = match lo {
                    Some(e) => self.val(e)?,
                    None => "0".into(),
                };
                let hi = match hi {
                    Some(e) => Some(self.val(e)?),
                    None => None,
                };
                let (p, n) = self.parts(&v);
                let hi = match hi {
                    Some(h) if *incl => self.v(format!("add i64 {h}, 1")),
                    Some(h) => h,
                    None => n.clone(),
                };
                let a = self.v(format!("icmp ugt i64 {lo}, {hi}"));
                let b2 = self.v(format!("icmp ugt i64 {hi}, {n}"));
                let bad = self.v(format!("or i1 {a}, {b2}"));
                self.trap_if(&bad, "rt_slice", &format!("i64 {lo}, i64 {hi}, i64 {n}"), x.pos);
                if t == STR {
                    // No se puede partir una letra por la mitad.
                    self.decl("declare i32 @rt_cut(ptr, i64, i64) nounwind willreturn memory(argmem: read)");
                    for c in [&lo, &hi] {
                        if c == "0" || *c == n {
                            continue;
                        }
                        let r = self.v(format!("call i32 @rt_cut(ptr {p}, i64 {n}, i64 {c})"));
                        let bad = self.v(format!("icmp ne i32 {r}, 0"));
                        self.trap_if(&bad, "rt_cut_panic", &format!("i64 {c}"), x.pos);
                    }
                }
                let et = match self.p.cx.k(t) {
                    K::Slice(e) => *e,
                    _ => U8,
                };
                let p = self.elem(et, &p, &lo);
                let n = self.v(format!("sub nuw nsw i64 {hi}, {lo}"));
                self.view(&p, &n)
            }
            XK::Bin(op, a, b) => {
                let a = self.val(a)?;
                let b = self.val(b)?;
                self.arith(op, t, &a, &b, x.pos)
            }
            XK::Cmp(op, a, b) => {
                let at = self.t(a);
                if let Rep::Scalar(_) = self.rep(at) {
                    let a = self.val(a)?;
                    let b = self.val(b)?;
                    return self.compare(op, at, &a, &b);
                }
                let a = self.place(a)?;
                let b = self.place(b)?;
                self.compare(op, at, &a, &b)?
            }
            XK::And(a, b) | XK::Or(a, b) => {
                let and = matches!(x.k, XK::And(..));
                let r = self.alloca(BOOL);
                let av = self.val(a)?;
                self.store(BOOL, &av, &r);
                let (more, end) = (self.label(), self.label());
                if and { self.cond(&av, &more, &end) } else { self.cond(&av, &end, &more) }
                self.at(&more);
                self.scoped(|s| {
                    let bv = s.val(b)?;
                    s.store(BOOL, &bv, &r);
                    Ok(())
                })?;
                self.at(&end);
                self.load(BOOL, &r)
            }
            XK::Neg(a) => {
                let v = self.val(a)?;
                match self.rep(t) {
                    Rep::Scalar(s) if s == "double" || s == "float" => self.v(format!("fneg {s} {v}")),
                    _ => self.arith("-", t, "0", &v, x.pos),
                }
            }
            XK::Not(a) => {
                let v = self.val(a)?;
                let Rep::Scalar(s) = rep else { unreachable!() };
                self.v(format!("xor {s} {v}, -1"))
            }
            XK::Cast(a, wrap) => {
                let at = self.t(a);
                let v = self.val(a)?;
                self.cast(&v, at, t, *wrap, x.pos)
            }
            XK::Call { .. } | XK::CallLocal(..) => self.call(x, None)?,
            XK::Intrin(n, ty, args) => self.intrin(n, *ty, args, t)?,
            XK::Clone(p) => {
                // Los escalares y las vistas se copian tal cual.
                let p = self.place(p)?;
                self.load(t, &p)
            }
            XK::Print { parts, err, nl } => {
                let f = if *err { "rt_err" } else { "rt_out" };
                self.decl(&format!("declare ptr @{f}() nounwind"));
                // Si calcular el texto puede imprimir algo, primero se calcula entero.
                let quiet = parts.iter().all(|p| match p {
                    FP::Lit(_) => true,
                    FP::Val(x, _) => self.quiet(x),
                });
                let o = if quiet {
                    let o = self.v(format!("call ptr @{f}()"));
                    self.fmt(parts, &o)?;
                    o
                } else {
                    let st = self.p.cx.string_ty();
                    let m = self.alloca(st);
                    self.e(format!("store [3 x i64] zeroinitializer, ptr {m}, align 8"));
                    let mark = self.f.guards;
                    self.guard(st, &m);
                    self.fmt(parts, &m)?;
                    self.unguard(mark);
                    if self.f.term {
                        return Ok(String::new());
                    }
                    let o = self.v(format!("call ptr @{f}()"));
                    let (p, n) = self.list_parts(st, &m);
                    let v = self.view(&p, &n);
                    self.push_str(&o, &v)?;
                    self.drop_at(st, &m);
                    o
                };
                if *nl {
                    let s = self.lit("\n");
                    self.push_str(&o, &s)?;
                }
                self.decl(&format!("declare void @{f}_flush() nounwind"));
                self.e(format!("call void @{f}_flush()"));
                String::new()
            }
            XK::Panic(parts) => {
                let st = self.p.cx.string_ty();
                let m = self.alloca(st);
                self.e(format!("store [3 x i64] zeroinitializer, ptr {m}, align 8"));
                self.fmt(parts, &m)?;
                let l = self.loc(x.pos);
                self.decl("declare void @rt_panic(ptr, ptr) cold noreturn nounwind");
                self.e(format!("call void @rt_panic(ptr {m}, ptr {l})"));
                self.dead();
                String::new()
            }
            XK::Let(l, init) => {
                let m = self.local_mem(*l);
                self.into(init, &m)?;
                let n = self.f.scopes.len();
                self.own_local(*l, n - 2);
                String::new()
            }
            XK::LetPat { pat, init, els } => {
                let it = self.t(init);
                let p = self.owned_mem(init, it)?;
                if let Some(e) = els {
                    let (bad, ok) = (self.label(), self.label());
                    self.test(pat, &p, &bad)?;
                    self.br(&ok);
                    self.at(&bad);
                    self.drop_at(it, &p);
                    self.scoped(|s| s.val(e))?;
                    self.dead();
                    self.at(&ok);
                }
                let n = self.f.scopes.len();
                self.bind(pat, &p);
                self.settle(pat, &p, n - 2);
                String::new()
            }
            XK::Assign(l, r) => {
                let lt = self.t(l);
                let v = self.val(r)?;
                if self.f.term {
                    return Ok(String::new());
                }
                let mark = self.f.guards;
                if self.rep(lt) == Rep::Mem {
                    self.guard(lt, &v);
                }
                let p = self.place(l)?;
                self.unguard(mark);
                let flag = if let XK::Local(i) = &l.k { self.f.flags[*i as usize].clone() } else { None };
                if self.p.cx.needs_drop(lt) {
                    match &flag {
                        Some(f) => {
                            let c = self.v(format!("load i1, ptr {f}"));
                            let (y, n) = (self.label(), self.label());
                            self.cond(&c, &y, &n);
                            self.at(&y);
                            self.drop_at(lt, &p);
                            self.at(&n);
                        }
                        None => self.drop_at(lt, &p),
                    }
                }
                match self.rep(lt) {
                    Rep::Mem => self.copy(lt, &v, &p),
                    _ => self.store(lt, &v, &p),
                }
                if let Some(f) = flag {
                    self.e(format!("store i1 true, ptr {f}"));
                }
                String::new()
            }
            XK::OpAssign(op, l, r) => {
                let lt = self.t(l);
                let r = self.val(r)?;
                let p = self.place(l)?;
                let a = self.load(lt, &p);
                let v = self.arith(op, lt, &a, &r, x.pos);
                self.store(lt, &v, &p);
                String::new()
            }
            XK::Discard(a) => {
                if !Self::is_place(a) {
                    let at = self.t(a);
                    let v = self.val(a)?;
                    if self.rep(at) == Rep::Mem && !self.f.term {
                        self.drop_at(at, &v);
                    }
                }
                String::new()
            }
            XK::While(c, b) => {
                let (head, body, end) = (self.label(), self.label(), self.label());
                self.at(&head);
                let v = self.scoped(|s| s.val(c))?;
                self.cond(&v, &body, &end);
                self.at(&body);
                self.loop_body(b, &end, &head)?;
                self.br(&head);
                self.at(&end);
                String::new()
            }
            XK::Loop(b) => {
                let (head, end) = (self.label(), self.label());
                self.at(&head);
                self.loop_body(b, &end, &head)?;
                self.br(&head);
                self.at(&end);
                if t == NEVER {
                    self.dead();
                }
                String::new()
            }
            XK::ForRange { var, lo, hi, incl, body } => self.for_range(*var, lo, hi, *incl, body)?,
            XK::ForEach { seq, init, elem, body } => {
                let v = self.val(init)?;
                let _ = seq;
                let (p, n) = self.parts(&v);
                let it = self.t(init);
                let K::Slice(et) = *self.p.cx.k(it) else { unreachable!() };
                let i = self.alloca(INT);
                self.e(format!("store i64 0, ptr {i}"));
                let (head, b, next, end) = (self.label(), self.label(), self.label(), self.label());
                self.at(&head);
                let iv = self.v(format!("load i64, ptr {i}"));
                let c = self.v(format!("icmp slt i64 {iv}, {n}"));
                self.cond(&c, &b, &end);
                self.at(&b);
                let ep = self.elem(et, &p, &iv);
                let m = self.local_mem(*elem);
                let lt = self.b.as_ref().unwrap().body.locals[*elem as usize].ty;
                if lt == et { self.copy(et, &ep, &m) } else { self.e(format!("store ptr {ep}, ptr {m}")) }
                self.loop_body(body, &end, &next)?;
                self.at(&next);
                let j = self.v(format!("load i64, ptr {i}"));
                let j = self.v(format!("add nuw nsw i64 {j}, 1"));
                self.e(format!("store i64 {j}, ptr {i}"));
                self.br(&head);
                self.at(&end);
                String::new()
            }
            XK::Quant(_, a) => self.val(a)?,
            XK::Return(v) => {
                if let Some(v) = v {
                    let p = self.f.ret_ptr.clone();
                    // Puede haber un resultado a medio construir justo en `ret_ptr`.
                    if self.f.scopes.iter().flatten().any(|d| d.guard > 0) {
                        let rt = self.f.ret_ty.unwrap();
                        let m = self.alloca(rt);
                        self.into(v, &m)?;
                        self.emit_drops(self.f.keep);
                        self.copy(rt, &m, &p);
                        let l = self.f.ret_label.clone();
                        self.br(&l);
                        return Ok(String::new());
                    }
                    self.into(v, &p)?;
                }
                self.emit_drops(self.f.keep);
                let l = self.f.ret_label.clone();
                self.br(&l);
                String::new()
            }
            XK::Break | XK::Continue => {
                let (b, c, d) = self.f.loops.last().unwrap().clone();
                self.emit_drops(d);
                self.br(if matches!(x.k, XK::Break) { &b } else { &c });
                String::new()
            }
            XK::If(..) | XK::Match { .. } | XK::Block(..) | XK::Make(..) => {
                let m = if rep == Rep::Void { String::new() } else { self.alloca(t) };
                self.into(x, &m)?;
                if self.f.term && t == NEVER {
                    return Ok(String::new());
                }
                self.load(t, &m)
            }
            XK::Closure(_) | XK::List(_) | XK::Fmt(_) | XK::Local(_) | XK::Field(..) | XK::Index(..) | XK::Deref(_) => unreachable!(),
        })
    }

    fn unflag(&mut self, l: u32) {
        if let Some(f) = self.f.flags[l as usize].clone() {
            self.e(format!("store i1 false, ptr {f}"));
        }
    }

    fn loop_body(&mut self, b: &X, brk: &str, cont: &str) -> R<()> {
        let d = self.f.scopes.len();
        self.f.loops.push((brk.into(), cont.into(), d));
        self.scoped(|s| s.val(b))?;
        self.f.loops.pop();
        Ok(())
    }

    fn for_range(&mut self, var: u32, lo: &X, hi: &X, incl: bool, body: &X) -> R<String> {
        let t = self.t(lo);
        let K::Int(bits, signed) = *self.p.cx.k(t) else { unreachable!() };
        let (lo, hi) = (self.val(lo)?, self.val(hi)?);
        let s = if signed { "s" } else { "u" };
        let i = self.alloca(t);
        self.store(t, &lo, &i);
        let (head, b, next, end) = (self.label(), self.label(), self.label(), self.label());
        self.at(&head);
        let v = self.load(t, &i);
        let c = self.v(format!("icmp {s}l{} i{bits} {v}, {hi}", if incl { "e" } else { "t" }));
        self.cond(&c, &b, &end);
        self.at(&b);
        let m = self.local_mem(var);
        self.store(t, &v, &m);
        self.loop_body(body, &end, &next)?;
        self.at(&next);
        let v = self.load(t, &i);
        if incl {
            // Con ..= el último valor puede ser el máximo del tipo.
            let step = self.label();
            let last = self.v(format!("icmp eq i{bits} {v}, {hi}"));
            self.cond(&last, &end, &step);
            self.at(&step);
        }
        let v = self.v(format!("add n{s}w i{bits} {v}, 1"));
        self.store(t, &v, &i);
        self.br(&head);
        self.at(&end);
        Ok(String::new())
    }

    /// Memoria con un valor que ahora es nuestro.
    fn owned_mem(&mut self, x: &X, t: Ty) -> R<String> {
        let v = self.val(x)?;
        if self.rep(t) == Rep::Mem {
            return Ok(v);
        }
        let m = self.alloca(t);
        self.store(t, &v, &m);
        Ok(m)
    }

    /// Calcula `x` directamente en su destino.
    fn into(&mut self, x: &X, dst: &str) -> R<()> {
        let t = self.t(x);
        if dst == self.f.ret_ptr && Some(t) == self.f.ret_ty && self.tail(x)? {
            return Ok(());
        }
        match &x.k {
            XK::Block(st, tail) => {
                self.scoped(|s| {
                    for e in st {
                        s.scoped(|s| s.val(e))?;
                    }
                    if let Some(e) = tail {
                        s.scoped(|s| s.into(e, dst))?;
                    }
                    Ok(())
                })?;
            }
            XK::If(c, a, b) => {
                let cv = self.scoped(|s| s.val(c))?;
                let (y, n, end) = (self.label(), self.label(), self.label());
                self.cond(&cv, &y, if b.is_some() { &n } else { &end });
                self.at(&y);
                self.scoped(|s| s.into(a, dst))?;
                self.br(&end);
                if let Some(b) = b {
                    self.at(&n);
                    self.scoped(|s| s.into(b, dst))?;
                    self.br(&end);
                }
                self.at(&end);
                if t == NEVER {
                    self.dead();
                }
            }
            XK::Match { scrut, mode, arms } => {
                let st = self.t(scrut);
                let p = if *mode == Mode::Move { self.owned_mem(scrut, st)? } else { self.place(scrut)? };
                if self.f.term {
                    return Ok(());
                }
                let end = self.label();
                for a in arms {
                    let next = self.label();
                    self.test(&a.pat, &p, &next)?;
                    self.f.scopes.push(vec![]);
                    let n = self.f.scopes.len() - 1;
                    self.bind(&a.pat, &p);
                    if let Some(g) = &a.guard {
                        let mark = self.f.guards;
                        if *mode == Mode::Move {
                            self.guard(st, &p);
                        }
                        let v = self.scoped(|s| s.val(g))?;
                        self.unguard(mark);
                        let ok = self.label();
                        self.cond(&v, &ok, &next);
                        self.at(&ok);
                    }
                    if *mode == Mode::Move {
                        self.settle(&a.pat, &p, n);
                    }
                    self.scoped(|s| s.into(&a.body, dst))?;
                    self.emit_drops(n);
                    self.f.scopes.pop();
                    self.br(&end);
                    self.at(&next);
                }
                self.dead();
                self.at(&end);
                if t == NEVER {
                    self.dead();
                }
            }
            XK::Make(v, fs) => {
                let l = self.p.cx.layout(t);
                if let Tag::Null { empty } = l.tag {
                    if empty == *v {
                        self.e(format!("store ptr null, ptr {dst}"));
                        return Ok(());
                    }
                }
                let mark = self.f.guards;
                for (i, f) in fs {
                    let p = self.off(dst, l.offs[*v as usize][*i as usize]);
                    self.into(f, &p)?;
                    let ft = self.t(f);
                    self.guard(ft, &p);
                }
                self.unguard(mark);
                if l.tag == Tag::Byte && !self.f.term {
                    self.e(format!("store i8 {v}, ptr {dst}"));
                }
            }
            XK::List(v) => {
                let K::Adt(_, a) = self.p.cx.k(t).clone() else { unreachable!() };
                let (et, n) = (a[0], v.len());
                let l = self.p.cx.layout(t);
                let buf = if n == 0 { "null".into() } else { self.alloc(et, &n.to_string()) };
                for (o, s) in [(0, format!("ptr {buf}")), (1, "i64 0".into()), (2, format!("i64 {n}"))] {
                    let p = self.off(dst, l.offs[0][o]);
                    self.e(format!("store {s}, ptr {p}, align 8"));
                }
                // La lista ya es válida: si algo sale a mitad, se destruye con lo que tenga.
                let mark = self.f.guards;
                self.guard(t, dst);
                let len = self.off(dst, l.offs[0][1]);
                for (i, e) in v.iter().enumerate() {
                    let p = self.elem(et, &buf, &i.to_string());
                    self.into(e, &p)?;
                    if self.f.term {
                        break;
                    }
                    self.e(format!("store i64 {}, ptr {len}, align 8", i + 1));
                }
                self.unguard(mark);
            }
            XK::Fmt(parts) => {
                self.e(format!("store [3 x i64] zeroinitializer, ptr {dst}, align 8"));
                let mark = self.f.guards;
                self.guard(t, dst);
                self.fmt(parts, dst)?;
                self.unguard(mark);
            }
            XK::Clone(p) if self.rep(t) == Rep::Mem => {
                let p = self.place(p)?;
                if self.p.cx.is_copy(t) {
                    self.copy(t, &p, dst);
                } else {
                    let g = self.glue(Glue::Clone, t);
                    self.e(format!("call fastcc void {g}(ptr {dst}, ptr {p})"));
                }
            }
            XK::Call { .. } | XK::CallLocal(..) => {
                self.call(x, Some(dst))?;
            }
            XK::Intrin("__take", _, a) => {
                let p = self.place(&a[0])?;
                self.copy(t, &p, dst);
            }
            XK::Intrin("__own", _, a) => {
                // Una copia propia de algo prestado.
                let at = self.t(&a[0]);
                if at == STR && t != STR {
                    let v = self.val(&a[0])?;
                    self.e(format!("store [3 x i64] zeroinitializer, ptr {dst}, align 8"));
                    self.push_str(dst, &v)?;
                } else {
                    let p = self.place(&a[0])?;
                    if self.p.cx.is_copy(t) {
                        self.copy(t, &p, dst);
                    } else {
                        let g = self.glue(Glue::Clone, t);
                        self.e(format!("call fastcc void {g}(ptr {dst}, ptr {p})"));
                    }
                }
            }
            _ if self.rep(t) == Rep::Mem => {
                let p = if self.p.cx.is_copy(t) || !matches!(x.k, XK::Local(_)) { self.place(x)? } else { self.val(x)? };
                self.copy(t, &p, dst);
            }
            _ => {
                let v = self.val(x)?;
                if !self.f.term {
                    self.store(t, &v, dst);
                }
            }
        }
        Ok(())
    }

    // ---- patrones ----
    fn strip(&mut self, mut t: Ty, mut p: String) -> (Ty, String) {
        while let K::Ref(u) | K::RefMut(u) = *self.p.cx.k(t) {
            p = self.v(format!("load ptr, ptr {p}"));
            t = u;
        }
        (t, p)
    }
    fn test(&mut self, tp: &TP, p: &str, fail: &str) -> R<()> {
        if matches!(tp.k, TPK::Wild | TPK::Bind(_)) {
            return Ok(());
        }
        let t = self.ty(tp.ty);
        if let TPK::Or(v) = &tp.k {
            let ok = self.label();
            for a in v {
                let next = self.label();
                self.test(a, p, &next)?;
                self.br(&ok);
                self.at(&next);
            }
            self.br(fail);
            self.at(&ok);
            return Ok(());
        }
        let (t, p) = self.strip(t, p.to_string());
        let c = match &tp.k {
            TPK::Int(v) => {
                let x = self.load(t, &p);
                let Rep::Scalar(s) = self.rep(t) else { unreachable!() };
                let v = if t == BOOL { (*v != 0).to_string() } else { v.to_string() };
                self.v(format!("icmp eq {s} {x}, {v}"))
            }
            TPK::Range(a, b) => {
                let x = self.load(t, &p);
                let Rep::Scalar(s) = self.rep(t) else { unreachable!() };
                let g = if matches!(self.p.cx.k(t), K::Int(_, true)) { "s" } else { "u" };
                let l = self.v(format!("icmp {g}ge {s} {x}, {a}"));
                let h = self.v(format!("icmp {g}le {s} {x}, {b}"));
                self.v(format!("and i1 {l}, {h}"))
            }
            TPK::Str(s) => {
                let x = if t == STR {
                    self.load(t, &p)
                } else {
                    let (p, n) = self.list_parts(t, &p);
                    self.view(&p, &n)
                };
                let s = self.lit(s);
                self.compare("==", STR, &x, &s)?
            }
            TPK::Variant(v, ps) => {
                let l = self.p.cx.layout(t);
                let c = match l.tag {
                    Tag::None => None,
                    Tag::Byte => {
                        let g = self.v(format!("load i8, ptr {p}"));
                        Some(self.v(format!("icmp eq i8 {g}, {v}")))
                    }
                    Tag::Null { empty } => {
                        let g = self.v(format!("load ptr, ptr {p}"));
                        Some(self.v(format!("icmp {} ptr {g}, null", if empty == *v { "eq" } else { "ne" })))
                    }
                };
                if let Some(c) = c {
                    let ok = self.label();
                    self.cond(&c, &ok, fail);
                    self.at(&ok);
                }
                for (i, q) in ps.iter().enumerate() {
                    if !matches!(q.k, TPK::Wild | TPK::Bind(_)) {
                        let f = self.off(&p, l.offs[*v as usize][i]);
                        self.test(q, &f, fail)?;
                    }
                }
                return Ok(());
            }
            _ => unreachable!(),
        };
        let ok = self.label();
        self.cond(&c, &ok, fail);
        self.at(&ok);
        Ok(())
    }
    fn bind(&mut self, tp: &TP, p: &str) {
        match &tp.k {
            TPK::Bind(l) => {
                let t = self.ty(tp.ty);
                let lt = self.b.as_ref().unwrap().body.locals[*l as usize].ty;
                if lt == t {
                    if self.p.cx.is_copy(t) {
                        let m = self.local_mem(*l);
                        self.copy(t, p, &m);
                    } else {
                        // Se queda donde está: no hace falta copiarlo.
                        self.f.locals[*l as usize] = p.to_string();
                    }
                } else {
                    let m = self.local_mem(*l);
                    self.e(format!("store ptr {p}, ptr {m}"));
                }
            }
            TPK::Variant(v, ps) if !ps.is_empty() => {
                let t = self.ty(tp.ty);
                let (t, p) = self.strip(t, p.to_string());
                let l = self.p.cx.layout(t);
                for (i, q) in ps.iter().enumerate() {
                    if !matches!(q.k, TPK::Wild) {
                        let f = self.off(&p, l.offs[*v as usize][i]);
                        self.bind(q, &f);
                    }
                }
            }
            _ => {}
        }
    }
    /// Tras elegir rama: lo capturado tiene dueño nuevo y el resto se destruye.
    fn settle(&mut self, tp: &TP, p: &str, scope: usize) {
        let t = self.ty(tp.ty);
        if !self.p.cx.needs_drop(t) {
            return;
        }
        match &tp.k {
            TPK::Bind(l) => self.own_local(*l, scope),
            // Con destructor propio se destruye entero: `own` ya impidió sacar partes.
            TPK::Variant(v, ps) if self.p.cx.user_method(t, "drop").is_none() => {
                let l = self.p.cx.layout(t);
                for (i, q) in ps.iter().enumerate() {
                    let f = self.off(p, l.offs[*v as usize][i]);
                    self.settle(q, &f, scope);
                }
            }
            _ => self.drop_at(t, p),
        }
    }

    // ---- operaciones ----
    fn float(&self, v: f64, t: Ty) -> String {
        let v = if self.p.cx.k(t) == &K::F32 { v as f32 as f64 } else { v };
        format!("0x{:016X}", v.to_bits())
    }

    fn arith(&mut self, op: &str, t: Ty, a: &str, b: &str, pos: Pos) -> String {
        let Rep::Scalar(s) = self.rep(t) else { unreachable!() };
        if s == "double" || s == "float" {
            let o = match op {
                "+" => "fadd",
                "-" => "fsub",
                "*" => "fmul",
                "/" => "fdiv",
                _ => "frem",
            };
            return self.v(format!("{o} {s} {a}, {b}"));
        }
        let (bits, signed) = match *self.p.cx.k(t) {
            K::Int(b, s) => (b, s),
            _ => (1, false),
        };
        let g = if signed { "s" } else { "u" };
        match op {
            "+" | "-" | "*" => {
                let o = match op {
                    "+" => "add",
                    "-" => "sub",
                    _ => "mul",
                };
                let f = format!("llvm.{g}{o}.with.overflow.{s}");
                self.decl(&format!("declare {{ {s}, i1 }} @{f}({s}, {s})"));
                let r = self.v(format!("call {{ {s}, i1 }} @{f}({s} {a}, {s} {b})"));
                let v = self.v(format!("extractvalue {{ {s}, i1 }} {r}, 0"));
                let c = self.v(format!("extractvalue {{ {s}, i1 }} {r}, 1"));
                self.trap_if(&c, "rt_overflow", "", pos);
                v
            }
            "/" | "%" => {
                let z = self.v(format!("icmp eq {s} {b}, 0"));
                self.trap_if(&z, "rt_div_zero", "", pos);
                if signed {
                    let m = self.v(format!("icmp eq {s} {a}, {}", range(bits, true).0));
                    let n = self.v(format!("icmp eq {s} {b}, -1"));
                    let c = self.v(format!("and i1 {m}, {n}"));
                    self.trap_if(&c, "rt_overflow", "", pos);
                }
                self.v(format!("{g}{} {s} {a}, {b}", if op == "/" { "div" } else { "rem" }))
            }
            "<<" | ">>" => {
                let c = self.v(format!("icmp uge {s} {b}, {bits}"));
                self.trap_if(&c, "rt_overflow", "", pos);
                let o = match (op, signed) {
                    ("<<", _) => "shl",
                    (_, true) => "ashr",
                    _ => "lshr",
                };
                self.v(format!("{o} {s} {a}, {b}"))
            }
            _ => {
                let o = match op {
                    "+%" => "add",
                    "-%" => "sub",
                    "*%" => "mul",
                    "&" => "and",
                    "|" => "or",
                    _ => "xor",
                };
                self.v(format!("{o} {s} {a}, {b}"))
            }
        }
    }

    /// Para escalares recibe valores; para el resto, punteros.
    fn compare(&mut self, op: &str, t: Ty, a: &str, b: &str) -> R<String> {
        let k = self.p.cx.k(t).clone();
        let ord = |s: bool| match op {
            "==" => "eq",
            "!=" => "ne",
            "<" => if s { "slt" } else { "ult" },
            ">" => if s { "sgt" } else { "ugt" },
            "<=" => if s { "sle" } else { "ule" },
            _ => if s { "sge" } else { "uge" },
        };
        match (k, self.rep(t)) {
            (K::F64 | K::F32, Rep::Scalar(s)) => {
                let o = match op {
                    "==" => "oeq",
                    "!=" => "une",
                    "<" => "olt",
                    ">" => "ogt",
                    "<=" => "ole",
                    _ => "oge",
                };
                Ok(self.v(format!("fcmp {o} {s} {a}, {b}")))
            }
            (K::Int(_, true), Rep::Scalar(s)) => Ok(self.v(format!("icmp {} {s} {a}, {b}", ord(true)))),
            (K::Int(..) | K::Bool | K::Char | K::Ptr(_), Rep::Scalar(s)) => Ok(self.v(format!("icmp {} {s} {a}, {b}", ord(false)))),
            (_, Rep::Void) => Ok(matches!(op, "==" | "<=" | ">=").to_string()),
            (_, rep) => {
                let ll = if let Rep::Scalar(s) = rep { s } else { "ptr".into() };
                if op == "==" || op == "!=" {
                    let g = self.glue(Glue::Eq, t);
                    let v = self.v(format!("call fastcc i1 {g}({ll} {a}, {ll} {b})"));
                    return Ok(if op == "==" { v } else { self.v(format!("xor i1 {v}, true")) });
                }
                let g = self.glue(Glue::Cmp, t);
                let v = self.v(format!("call fastcc i64 {g}({ll} {a}, {ll} {b})"));
                Ok(self.v(format!("icmp {} i64 {v}, 0", ord(true))))
            }
        }
    }

    fn cast(&mut self, v: &str, a: Ty, b: Ty, wrap: bool, pos: Pos) -> String {
        let (Rep::Scalar(sa), Rep::Scalar(sb)) = (self.rep(a), self.rep(b)) else { unreachable!() };
        let info = |k: &K| match k {
            K::Int(b, s) => (*b, *s),
            K::Bool => (1, false),
            _ => (32, false),
        };
        let fl = |k: &K| matches!(k, K::F32 | K::F64);
        let (ka, kb) = (self.p.cx.k(a).clone(), self.p.cx.k(b).clone());
        if sa == sb && ka == kb {
            return v.to_string();
        }
        match (fl(&ka), fl(&kb)) {
            (true, true) => self.v(format!("{} {sa} {v} to {sb}", if kb == K::F64 { "fpext" } else { "fptrunc" })),
            (false, true) => self.v(format!("{}itofp {sa} {v} to {sb}", if info(&ka).1 { "s" } else { "u" })),
            (true, false) => {
                let f = format!("llvm.fpto{}i.sat.{sb}.{}", if info(&kb).1 { "s" } else { "u" }, if ka == K::F64 { "f64" } else { "f32" });
                self.decl(&format!("declare {sb} @{f}({sa})"));
                self.v(format!("call {sb} @{f}({sa} {v})"))
            }
            (false, false) => {
                let ((ba, s1), (bb, s2)) = (info(&ka), info(&kb));
                if !wrap {
                    let ((lo1, hi1), (lo2, hi2)) = (range(ba, s1), range(bb, s2));
                    let hi2 = if kb == K::Char { 0x10FFFF } else { hi2 };
                    if lo2 > lo1 {
                        let c = self.v(format!("icmp slt {sa} {v}, {lo2}"));
                        self.trap_if(&c, "rt_cast", "", pos);
                    }
                    if hi2 < hi1 {
                        let c = self.v(format!("icmp {}gt {sa} {v}, {hi2}", if s1 { "s" } else { "u" }));
                        self.trap_if(&c, "rt_cast", "", pos);
                    }
                }
                match ba.cmp(&bb) {
                    std::cmp::Ordering::Equal => v.to_string(),
                    std::cmp::Ordering::Less => self.v(format!("{}ext {sa} {v} to {sb}", if s1 { "s" } else { "z" })),
                    _ => self.v(format!("trunc {sa} {v} to {sb}")),
                }
            }
        }
    }

    /// Una cantidad desorbitada pararía aquí: nunca se reserva de menos.
    fn sane(&mut self, n: &str, size: u64) {
        if n.parse::<u32>().is_ok() {
            return;
        }
        let bad = self.v(format!("icmp ugt i64 {n}, {}", i64::MAX as u64 / 2 / size));
        let (t, ok) = (self.label(), self.label());
        self.cond(&bad, &t, &ok);
        self.at(&t);
        self.decl("declare void @rt_too_big() cold noreturn nounwind");
        self.e("call void @rt_too_big()");
        self.dead();
        self.at(&ok);
    }
    fn alloc(&mut self, t: Ty, n: &str) -> String {
        let s = self.size(t).max(1);
        self.sane(n, s);
        self.decl("declare noalias ptr @rt_alloc(i64) nounwind allocsize(0)");
        let b = self.v(format!("mul nuw nsw i64 {n}, {s}"));
        self.v(format!("call ptr @rt_alloc(i64 {b})"))
    }

    fn intrin(&mut self, n: &str, t: Ty, args: &[X], ret: Ty) -> R<String> {
        let t = self.ty(t);
        let size = if matches!(self.p.cx.k(t), K::Var(_)) { 1 } else { self.size(t).max(1) };
        match n {
            "__take" => {
                let p = self.place(&args[0])?;
                return Ok(self.load(ret, &p));
            }
            // Un struct que cumple siempre algo: si está demostrado, no se mira.
            "__law" => {
                let supposed = matches!(self.p.cx.k(t), K::Adt(d, _) if self.p.cx.adts[*d as usize].guessed);
                if supposed && !self.known.held.contains(&self.f.me) {
                    self.loose = true;
                }
                if self.doubt || !supposed && !self.f.safe.contains(&(crate::prove::Why::Law, args[0].pos)) {
                    let v = self.val(&args[0])?;
                    let bad = self.v(format!("xor i1 {v}, true"));
                    let name = self.p.cx.show(t);
                    let name = self.string(&format!("{name}\0"));
                    self.trap_if(&bad, "rt_law", &format!("ptr {name}"), args[0].pos);
                }
                return Ok(String::new());
            }
            "__init" => {
                let at = self.t(&args[1]);
                // Primero el valor: calcularlo puede mover la memoria.
                let v = self.val(&args[1])?;
                let p = self.place(&args[0])?;
                if self.rep(at) == Rep::Mem { self.copy(at, &v, &p) } else { self.store(at, &v, &p) }
                return Ok(String::new());
            }
            "__drop" => {
                let at = self.t(&args[0]);
                let p = self.place(&args[0])?;
                self.drop_at(at, &p);
                return Ok(String::new());
            }
            "__needs_drop" => return Ok(self.p.cx.needs_drop(t).to_string()),
            "__size" => return Ok(self.size(t).to_string()),
            "__radix" => return Ok(self.p.cx.radix(t).to_string()),
            "__key" => {
                let at = self.t(&args[0]);
                let v = self.val(&args[0])?;
                return Ok(match *self.p.cx.k(at) {
                    K::Int(b, s) => {
                        let w = if b == 64 { v } else { self.v(format!("{} i{b} {v} to i64", if s { "sext" } else { "zext" })) };
                        if s { self.v(format!("xor i64 {w}, {}", i64::MIN)) } else { w }
                    }
                    K::Char => self.v(format!("zext i32 {v} to i64")),
                    K::F64 | K::F32 => {
                        let v = self.cast(&v, at, F64, false, args[0].pos);
                        let b = self.v(format!("bitcast double {v} to i64"));
                        let m = self.v(format!("ashr i64 {b}, 63"));
                        let m = self.v(format!("or i64 {m}, {}", i64::MIN));
                        self.v(format!("xor i64 {b}, {m}"))
                    }
                    _ => "0".into(),
                });
            }
            // Entero con signo llevado a 64 bits.
            "__wide" => {
                let at = self.t(&args[0]);
                let v = self.val(&args[0])?;
                return Ok(match *self.p.cx.k(at) {
                    K::Int(64, _) => v,
                    K::Int(b, s) => self.v(format!("{} i{b} {v} to i64", if s { "sext" } else { "zext" })),
                    _ => "0".into(),
                });
            }
            "__par" => {
                let (n, g) = (self.val(&args[0])?, self.val(&args[1])?);
                let XK::Local(l) = args[2].k else { unreachable!() };
                let K::Closure(c) = *self.p.cx.k(self.b.as_ref().unwrap().body.locals[l as usize].ty) else { unreachable!() };
                let m = self.local_mem(l);
                let env = self.v(format!("load ptr, ptr {m}"));
                // Puente con las convenciones de C para que lo llame el soporte.
                self.decl(&format!("define internal void @par.{c}(ptr %e, i64 %a, i64 %b) nounwind {{\n  call fastcc void @clo.{c}(ptr %e, i64 %a, i64 %b)\n  ret void\n}}"));
                self.decl("declare void @rt_par(ptr, ptr, i64, i64) nounwind");
                self.e(format!("call void @rt_par(ptr @par.{c}, ptr {env}, i64 {n}, i64 {g})"));
                return Ok(String::new());
            }
            "__null" => return Ok("null".into()),
            "__forget" => {
                self.val(&args[0])?;
                return Ok(String::new());
            }
            "__hash" => {
                let at = self.t(&args[0]);
                let s = self.val(&args[1])?;
                return self.hash(at, &args[0], &s);
            }
            "__cmp" => {
                let at = self.t(&args[0]);
                let g = self.glue(Glue::Cmp, at);
                let (a, b, ll) = match self.rep(at) {
                    Rep::Scalar(s) => (self.val(&args[0])?, self.val(&args[1])?, s),
                    _ => (self.place(&args[0])?, self.place(&args[1])?, "ptr".into()),
                };
                return Ok(self.v(format!("call fastcc i64 {g}({ll} {a}, {ll} {b})")));
            }
            "__show" => {
                let o = self.place(&args[0])?;
                let at = self.t(&args[1]);
                let p = self.place(&args[1])?;
                self.show(Glue::ShowIn, at, &p, &o)?;
                return Ok(String::new());
            }
            "__own" => return self.val(&args[0]),
            "__llvm" => {
                let XK::Str(f) = &args[0].k else { unreachable!() };
                let (mut sig, mut vs) = (vec![], vec![]);
                for a in &args[1..] {
                    let at = self.t(a);
                    let Rep::Scalar(s) = self.rep(at) else { unreachable!() };
                    let v = self.val(a)?;
                    vs.push(format!("{s} {v}"));
                    sig.push(s);
                }
                let Rep::Scalar(r) = self.rep(ret) else { unreachable!() };
                self.decl(&format!("declare {r} @{f}({})", sig.join(", ")));
                return Ok(self.v(format!("call {r} @{f}({})", vs.join(", "))));
            }
            _ => {}
        }
        let a = args.iter().map(|x| self.val(x)).collect::<R<Vec<_>>>()?;
        Ok(match n {
            "__alloc" => self.alloc(t, &a[0]),
            "__free" => {
                self.decl("declare void @rt_free(ptr, i64) nounwind");
                let b = self.v(format!("mul nuw nsw i64 {}, {size}", a[1]));
                self.e(format!("call void @rt_free(ptr {}, i64 {b})", a[0]));
                String::new()
            }
            "__realloc" => {
                self.decl("declare noalias ptr @rt_realloc(ptr, i64, i64) nounwind");
                self.sane(&a[2], size);
                let o = self.v(format!("mul nuw nsw i64 {}, {size}", a[1]));
                let b = self.v(format!("mul nuw nsw i64 {}, {size}", a[2]));
                self.v(format!("call ptr @rt_realloc(ptr {}, i64 {o}, i64 {b})", a[0]))
            }
            "__move" => {
                self.decl("declare void @llvm.memmove.p0.p0.i64(ptr writeonly, ptr readonly, i64, i1 immarg)");
                let b = self.v(format!("mul nuw nsw i64 {}, {size}", a[2]));
                self.e(format!("call void @llvm.memmove.p0.p0.i64(ptr {}, ptr {}, i64 {b}, i1 false)", a[0], a[1]));
                String::new()
            }
            "__fill" => {
                self.decl("declare void @llvm.memset.p0.i64(ptr writeonly, i8, i64, i1 immarg)");
                let b = self.v(format!("mul nuw nsw i64 {}, {size}", a[2]));
                let v = self.v(format!("trunc i64 {} to i8", a[1]));
                self.e(format!("call void @llvm.memset.p0.i64(ptr {}, i8 {v}, i64 {b}, i1 false)", a[0]));
                String::new()
            }
            "__slice" | "__str" => self.view(&a[0], &a[1]),
            "__ptr" => self.parts(&a[0]).0,
            "__len" => self.parts(&a[0]).1,
            "__add" => self.elem(t, &a[0], &a[1]),
            "__same" => self.v(format!("icmp eq ptr {}, {}", a[0], a[1])),
            "__isnull" => self.v(format!("icmp eq ptr {}, null", a[0])),
            _ => panic!("intrínseca desconocida: {n}"),
        })
    }

    fn hash(&mut self, t: Ty, x: &X, seed: &str) -> R<String> {
        if let Rep::Scalar(s) = self.rep(t) {
            let v = self.val(x)?;
            return Ok(self.hash_scalar(t, &s, &v, seed));
        }
        let p = self.place(x)?;
        let g = self.glue(Glue::Hash, t);
        Ok(self.v(format!("call fastcc i64 {g}(ptr {p}, i64 {seed})")))
    }
    fn hash_scalar(&mut self, _t: Ty, s: &str, v: &str, seed: &str) -> String {
        if s == VIEW {
            self.decl("declare i64 @rt_hash(ptr, i64, i64) nounwind willreturn memory(argmem: read)");
            let (p, n) = self.parts(v);
            return self.v(format!("call i64 @rt_hash(ptr {p}, i64 {n}, i64 {seed})"));
        }
        let w = match s {
            "i64" => v.to_string(),
            "double" => self.v(format!("bitcast double {v} to i64")),
            "ptr" => self.v(format!("ptrtoint ptr {v} to i64")),
            "float" => {
                let b = self.v(format!("bitcast float {v} to i32"));
                self.v(format!("zext i32 {b} to i64"))
            }
            _ => self.v(format!("zext {s} {v} to i64")),
        };
        let a = self.v(format!("xor i64 {w}, {seed}"));
        let m = self.v(format!("mul i64 {a}, -7046029254386353131"));
        let h = self.v(format!("lshr i64 {m}, 32"));
        self.v(format!("xor i64 {m}, {h}"))
    }

    // ---- texto ----
    fn fmt(&mut self, parts: &[FP], out: &str) -> R<()> {
        for p in parts {
            match p {
                FP::Lit(s) => {
                    let s = self.lit(s);
                    self.push_str(out, &s)?;
                }
                FP::Val(x, spec) => {
                    let t = self.t(x);
                    let p = self.place(x)?;
                    if self.f.term {
                        return Ok(());
                    }
                    let (left, zero) = (spec.starts_with('<'), spec.starts_with('0'));
                    let s = spec.trim_start_matches(['<', '>']);
                    let (w, prec) = s.split_once('.').unwrap_or((s, ""));
                    let start = if w.is_empty() { String::new() } else { self.off(out, 8) };
                    let start = if w.is_empty() { start } else { self.v(format!("load i64, ptr {start}")) };
                    if prec.is_empty() {
                        self.show(Glue::Show, t, &p, out)?;
                    } else {
                        let (t, p) = self.strip(t, p);
                        let v = self.load(t, &p);
                        if !matches!(self.p.cx.k(t), K::F64 | K::F32) {
                            crate::bail!(x.pos, "los decimales «.{prec}» solo valen para f64", "precision `.{prec}` only works on f64");
                        }
                        let v = self.cast(&v, t, F64, false, x.pos);
                        self.decl("declare void @rt_show_f64(ptr, double, i32) nounwind");
                        self.e(format!("call void @rt_show_f64(ptr {out}, double {v}, i32 {prec})"));
                    }
                    if !w.is_empty() {
                        self.decl("declare void @rt_pad(ptr, i64, i64, i32) nounwind");
                        let m = if left { 0 } else if zero { 2 } else { 1 };
                        self.e(format!("call void @rt_pad(ptr {out}, i64 {start}, i64 {}, i32 {m})", w.parse::<u32>().unwrap_or(0)));
                    }
                }
            }
        }
        Ok(())
    }

    fn show(&mut self, g: Glue, t: Ty, p: &str, out: &str) -> R<()> {
        let (t, p) = self.strip(t, p.to_string());
        let k = self.p.cx.k(t).clone();
        let is_string = matches!(k, K::Adt(d, _) if d == self.p.cx.string);
        if k == K::Str || is_string {
            let v = if is_string {
                let (p, n) = self.list_parts(t, &p);
                self.view(&p, &n)
            } else {
                self.load(t, &p)
            };
            if g == Glue::Show {
                return self.push_str(out, &v);
            }
            self.decl("declare void @rt_show_quoted(ptr, ptr, i64) nounwind");
            let (p, n) = self.parts(&v);
            self.e(format!("call void @rt_show_quoted(ptr {out}, ptr {p}, i64 {n})"));
            return Ok(());
        }
        match k {
            K::Int(_, s) => {
                let v = self.load(t, &p);
                let f = if s { "rt_show_i64" } else { "rt_show_u64" };
                let v = self.cast(&v, t, if s { INT } else { U64 }, true, Pos::default());
                self.decl(&format!("declare void @{f}(ptr, i64) nounwind"));
                self.e(format!("call void @{f}(ptr {out}, i64 {v})"));
            }
            K::F64 | K::F32 => {
                let v = self.load(t, &p);
                let v = self.cast(&v, t, F64, false, Pos::default());
                self.decl("declare void @rt_show_f64(ptr, double, i32) nounwind");
                let prec = if k == K::F32 { -2 } else { -1 };
                self.e(format!("call void @rt_show_f64(ptr {out}, double {v}, i32 {prec})"));
            }
            K::Bool => {
                let v = self.load(t, &p);
                let (a, b) = (self.lit("true"), self.lit("false"));
                let s = self.v(format!("select i1 {v}, {VIEW} {a}, {VIEW} {b}"));
                self.push_str(out, &s)?;
            }
            K::Char => {
                let v = self.load(t, &p);
                self.decl("declare void @rt_show_char(ptr, i32) nounwind");
                self.e(format!("call void @rt_show_char(ptr {out}, i32 {v})"));
            }
            K::Slice(e) => {
                let v = self.load(t, &p);
                let args = vec![format!("{VIEW} {v}"), format!("ptr {out}")];
                self.call_method("[]", "show", vec![e], args, UNIT, None)?;
            }
            _ => {
                let g = self.glue(Glue::Show, t);
                self.e(format!("call fastcc void {g}(ptr {p}, ptr {out})"));
            }
        }
        Ok(())
    }

    // ---- funciones automáticas por tipo ----
    fn glue(&mut self, g: Glue, t: Ty) -> String {
        if self.glue_done.insert((g, t)) {
            self.glue_todo.push((g, t));
        }
        format!("@auto.{g:?}.{}", t.0)
    }

    fn glue_fn(&mut self, g: Glue, t: Ty) -> R<()> {
        let old_b = self.b.take();
        let ret = match g {
            Glue::Eq => BOOL,
            Glue::Cmp => INT,
            Glue::Hash => U64,
            _ => UNIT,
        };
        let old = self.begin(0, ret);
        if ret != UNIT {
            self.f.ret_ptr = self.alloca(ret);
        }
        let name = format!("auto.{g:?}.{}", t.0);
        let mut ps = match g {
            Glue::Drop => vec!["ptr %a"],
            Glue::Hash => vec!["ptr %a", "i64 %b"],
            _ => vec!["ptr %a", "ptr %b"],
        }
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
        let k = self.p.cx.k(t).clone();
        let rp = self.f.ret_ptr.clone();
        // Escalares y vistas: solo llegan aquí para Eq y Cmp.
        if let Rep::Scalar(s) = self.rep(t) {
            ps = vec![format!("{s} %a"), format!("{s} %b")];
            match (&k, g) {
                (K::Str, _) => {
                    let ((p, n), (q, m)) = (self.parts("%a"), self.parts("%b"));
                    if g == Glue::Eq {
                        self.decl("declare i32 @memcmp(ptr, ptr, i64) nounwind willreturn memory(argmem: read)");
                        self.store(BOOL, "false", &rp);
                        let c = self.v(format!("icmp eq i64 {n}, {m}"));
                        let y = self.label();
                        self.cond(&c, &y, "fin");
                        self.at(&y);
                        let r = self.v(format!("call i32 @memcmp(ptr {p}, ptr {q}, i64 {n})"));
                        let c = self.v(format!("icmp eq i32 {r}, 0"));
                        self.store(BOOL, &c, &rp);
                    } else {
                        self.decl("declare i64 @rt_cmp(ptr, i64, ptr, i64) nounwind willreturn memory(argmem: read)");
                        let r = self.v(format!("call i64 @rt_cmp(ptr {p}, i64 {n}, ptr {q}, i64 {m})"));
                        self.store(INT, &r, &rp);
                    }
                }
                (K::Slice(e), _) => {
                    let m = if g == Glue::Eq { "eq" } else { "cmp" };
                    let r = self.call_method("[]", m, vec![*e], vec![format!("{VIEW} %a"), format!("{VIEW} %b")], ret, None)?;
                    self.store(ret, &r, &rp);
                }
                (K::Ref(u), _) => {
                    let (a, b) = match self.rep(*u) {
                        Rep::Scalar(_) => (self.load(*u, "%a"), self.load(*u, "%b")),
                        _ => ("%a".into(), "%b".into()),
                    };
                    let r = if g == Glue::Eq { self.compare("==", *u, &a, &b)? } else { self.cmp3(*u, &a, &b)? };
                    self.store(ret, &r, &rp);
                }
                _ => {
                    let r = self.cmp3(t, "%a", "%b")?;
                    self.store(INT, &r, &rp);
                }
            }
            self.end(old, &name, ps, "");
            self.b = old_b;
            return Ok(());
        }
        let (mname, margs, mret): (&'static str, Vec<String>, Ty) = match g {
            Glue::Drop => ("drop", vec!["ptr %a".into()], UNIT),
            Glue::Clone => ("clone", vec!["ptr %b".into()], t),
            Glue::Eq => ("eq", vec!["ptr %a".into(), "ptr %b".into()], BOOL),
            Glue::Cmp => ("cmp", vec!["ptr %a".into(), "ptr %b".into()], INT),
            Glue::Hash => ("hash", vec!["ptr %a".into(), "i64 %b".into()], U64),
            Glue::Show | Glue::ShowIn => ("show", vec!["ptr %a".into(), "ptr %b".into()], UNIT),
        };
        if let (Some(fid), K::Adt(d, targs)) = (self.p.cx.user_method(t, mname), &k) {
            let head = self.p.cx.adts[*d as usize].name;
            let _ = fid;
            // Un valor pequeño viaja en registros aunque el método pida solo mirarlo.
            let mut margs = margs;
            if self.p.cx.is_copy(t) {
                if let Pass::Coerced(s) = self.pass(Mode::Read, t) {
                    let al = self.p.cx.layout(t).align;
                    let n = if matches!(g, Glue::Eq | Glue::Cmp) { 2 } else { 1 };
                    for a in margs.iter_mut().take(n) {
                        let p = a.rsplit_once(' ').unwrap().1.to_string();
                        let v = self.v(format!("load {s}, ptr {p}, align {al}"));
                        *a = format!("{s} {v}");
                    }
                }
            }
            let dst = if g == Glue::Clone { Some("%a") } else { None };
            let r = self.call_method(head, mname, targs.clone(), margs, mret, dst)?;
            if ret != UNIT {
                self.store(ret, &r, &rp);
            }
            if g != Glue::Drop {
                self.end(old, &name, ps, "");
                self.b = old_b;
                return Ok(());
            }
        }
        let fields = self.p.cx.fields(t);
        let l = self.p.cx.layout(t);
        let decl = if let K::Adt(d, _) = &k { Some(self.p.cx.adts[*d as usize].clone()) } else { None };
        match g {
            Glue::Eq => self.store(BOOL, "true", &rp),
            Glue::Cmp => self.store(INT, "0", &rp),
            Glue::Hash => self.store(U64, "%b", &rp),
            _ => {}
        }
        let (src, two) = if g == Glue::Clone { ("%b", None) } else { ("%a", matches!(g, Glue::Eq | Glue::Cmp).then_some("%b")) };
        if l.tag != Tag::None {
            let tag = |s: &mut Self, p: &str| match l.tag {
                Tag::Byte => {
                    let v = s.v(format!("load i8, ptr {p}"));
                    s.v(format!("zext i8 {v} to i64"))
                }
                Tag::Null { empty } => {
                    let v = s.v(format!("load ptr, ptr {p}"));
                    let c = s.v(format!("icmp eq ptr {v}, null"));
                    s.v(format!("select i1 {c}, i64 {empty}, i64 {}", 1 - empty))
                }
                Tag::None => unreachable!(),
            };
            let ta = tag(self, src);
            if let Some(b) = two {
                let tb = tag(self, b);
                let c = self.v(format!("icmp eq i64 {ta}, {tb}"));
                let r = if g == Glue::Eq { None } else { Some(self.cmp3(INT, &ta, &tb)?) };
                let (same, diff) = (self.label(), self.label());
                self.cond(&c, &same, &diff);
                self.at(&diff);
                match r {
                    None => self.store(BOOL, "false", &rp),
                    Some(r) => self.store(INT, &r, &rp),
                }
                self.br("fin");
                self.at(&same);
            }
            if g == Glue::Hash {
                let h = self.hash_scalar(INT, "i64", &ta, "%b");
                self.store(U64, &h, &rp);
            }
            let labels: Vec<String> = fields.iter().map(|_| self.label()).collect();
            let none = self.label();
            let cases: Vec<String> = labels.iter().enumerate().map(|(i, l)| format!("i64 {i}, label %{l}")).collect();
            self.e(format!("switch i64 {ta}, label %{none} [ {} ]", cases.join(" ")));
            self.f.term = true;
            self.at(&none);
            self.dead();
            for (i, lb) in labels.iter().enumerate() {
                self.at(lb);
                let name = decl.as_ref().map(|d| d.variants[i].0);
                self.glue_fields(g, &fields[i], &l.offs[i], src, two, name, None)?;
                if g == Glue::Clone && l.tag == Tag::Byte {
                    self.e(format!("store i8 {i}, ptr %a"));
                }
                if let (Glue::Clone, Tag::Null { empty }) = (g, l.tag) {
                    if empty == i as u32 {
                        self.e("store ptr null, ptr %a");
                    }
                }
                self.br("fin");
            }
        } else if let Some(fs) = fields.first() {
            let names: Option<Vec<Name>> = decl.as_ref().filter(|d| !d.is_enum).map(|d| d.variants[0].1.iter().map(|f| f.0).collect());
            let name = decl.as_ref().map(|d| d.variants[0].0);
            let off = l.offs[0].clone();
            self.glue_fields(g, fs, &off, src, two, name, names.as_deref())?;
        }
        self.end(old, &name, ps, "");
        self.b = old_b;
        Ok(())
    }

    fn cmp3(&mut self, t: Ty, a: &str, b: &str) -> R<String> {
        if t == INT || matches!(self.p.cx.k(t), K::Int(..) | K::F64 | K::F32 | K::Bool | K::Char) {
            let l = self.compare("<", t, a, b)?;
            let g = self.compare(">", t, a, b)?;
            let (l, g) = (self.v(format!("zext i1 {l} to i64")), self.v(format!("zext i1 {g} to i64")));
            return Ok(self.v(format!("sub i64 {g}, {l}")));
        }
        let ll = if let Rep::Scalar(s) = self.rep(t) { s } else { "ptr".into() };
        if self.rep(t) == Rep::Void {
            return Ok("0".into());
        }
        let g = self.glue(Glue::Cmp, t);
        Ok(self.v(format!("call fastcc i64 {g}({ll} {a}, {ll} {b})")))
    }

    #[allow(clippy::too_many_arguments)]
    fn glue_fields(&mut self, g: Glue, fs: &[Ty], offs: &[u64], src: &str, two: Option<&str>, name: Option<Name>, names: Option<&[Name]>) -> R<()> {
        let rp = self.f.ret_ptr.clone();
        let text = |s: &mut Self, t: &str| -> R<()> {
            let v = s.lit(t);
            s.push_str("%b", &v)
        };
        let show = matches!(g, Glue::Show | Glue::ShowIn);
        if show {
            if let Some(n) = name {
                text(self, n)?;
            }
            if names.is_some() {
                text(self, " { ")?;
            } else if !fs.is_empty() || name.is_none() {
                text(self, "(")?;
            }
        }
        for (i, (t, o)) in fs.iter().zip(offs).enumerate() {
            let p = self.off(src, *o);
            match g {
                Glue::Drop => self.drop_at(*t, &p),
                Glue::Clone => {
                    let d = self.off("%a", *o);
                    if self.p.cx.is_copy(*t) {
                        self.copy(*t, &p, &d);
                    } else {
                        let g = self.glue(Glue::Clone, *t);
                        self.e(format!("call fastcc void {g}(ptr {d}, ptr {p})"));
                    }
                }
                Glue::Eq | Glue::Cmp => {
                    let q = self.off(two.unwrap(), *o);
                    let (a, b) = match self.rep(*t) {
                        Rep::Scalar(_) => (self.load(*t, &p), self.load(*t, &q)),
                        Rep::Void => continue,
                        _ => (p, q),
                    };
                    let next = self.label();
                    if g == Glue::Eq {
                        let c = self.compare("==", *t, &a, &b)?;
                        self.store(BOOL, &c, &rp);
                        self.cond(&c, &next, "fin");
                    } else {
                        let c = self.cmp3(*t, &a, &b)?;
                        self.store(INT, &c, &rp);
                        let z = self.v(format!("icmp eq i64 {c}, 0"));
                        self.cond(&z, &next, "fin");
                    }
                    self.at(&next);
                }
                Glue::Hash => {
                    let h = self.load(U64, &rp);
                    let h = match self.rep(*t) {
                        Rep::Scalar(s) => {
                            let v = self.load(*t, &p);
                            self.hash_scalar(*t, &s, &v, &h)
                        }
                        Rep::Void => continue,
                        _ => {
                            let g = self.glue(Glue::Hash, *t);
                            self.v(format!("call fastcc i64 {g}(ptr {p}, i64 {h})"))
                        }
                    };
                    self.store(U64, &h, &rp);
                }
                Glue::Show | Glue::ShowIn => {
                    if i > 0 {
                        text(self, ", ")?;
                    }
                    if let Some(n) = names {
                        text(self, &format!("{}: ", n[i]))?;
                    }
                    self.show(Glue::ShowIn, *t, &p, "%b")?;
                }
            }
        }
        if show {
            if names.is_some() {
                text(self, " }")?;
            } else if !fs.is_empty() || name.is_none() {
                text(self, ")")?;
            }
        }
        Ok(())
    }
}

pub fn range(bits: u32, signed: bool) -> (i128, i128) {
    if signed { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) } else { (0, (1i128 << bits) - 1) }
}
