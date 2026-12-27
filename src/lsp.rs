//! `fragua lsp`: el servidor para editores (Language Server Protocol, por la entrada y la
//! salida estándar).
//!
//! Con cada cambio se comprueba el programa entero, que tarda unos milisegundos. Cuando el
//! usuario para de escribir se demuestran las promesas. Nada de esto ejecuta el programa: para
//! buscar un ejemplo que rompa una promesa, que sí lo hace, hay que pedirlo.
use crate::front::{self, Front};
use crate::json::Json;
use crate::lexer::*;
use crate::parser::*;
use crate::prove;
use crate::types::*;
use crate::{obj, tr};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;

struct Doc {
    path: PathBuf,
    text: String,
    /// La última versión que se entendió entera, para seguir ayudando mientras hay un error.
    good: Option<Front>,
    /// Texto al que corresponde `good`.
    good_text: String,
    dirty: bool,
    unproved: bool,
    lenses: Vec<Lens>,
    /// Avisos de la última búsqueda de fallos.
    found: Vec<Json>,
}
struct Lens {
    line: usize,
    text: String,
    /// Queda algo que buscar ejecutando la función.
    open: bool,
}
struct Server {
    docs: HashMap<String, Doc>,
    next: usize,
    refresh: bool,
    /// Para avisarse a sí mismo cuando termina una búsqueda.
    mail: Sender<Json>,
}

pub fn serve() {
    std::panic::set_hook(Box::new(|i| eprintln!("fragua lsp: {i}")));
    let (tx, rx) = channel();
    let mail = tx.clone();
    std::thread::spawn(move || {
        let mut r = std::io::stdin().lock();
        while let Some(m) = receive(&mut r) {
            if tx.send(m).is_err() {
                return;
            }
        }
        // El editor se ha cerrado sin despedirse.
        let _ = tx.send(obj! { "method": "exit" });
    });
    let mut s = Server { docs: HashMap::new(), next: 0, refresh: false, mail };
    loop {
        let idle = s.docs.values().any(|d| d.unproved);
        let m = match rx.recv_timeout(Duration::from_millis(if idle { 350 } else { 3_600_000 })) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                s.prove();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Lo que ya haya llegado se atiende antes de analizar: solo importa la última versión.
        let mut queue = vec![m];
        queue.extend(rx.try_iter());
        for m in queue {
            if m.get("method").str() == Some("exit") {
                return;
            }
            s.handle(&m);
        }
        s.analyze();
    }
}

fn receive(r: &mut impl BufRead) -> Option<Json> {
    loop {
        let mut size = None;
        loop {
            let mut l = String::new();
            if r.read_line(&mut l).ok()? == 0 {
                return None;
            }
            let l = l.trim();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    size = v.trim().parse::<usize>().ok();
                }
            }
        }
        let mut b = vec![0; size.filter(|n| *n < 1 << 28)?];
        r.read_exact(&mut b).ok()?;
        if let Some(j) = std::str::from_utf8(&b).ok().and_then(Json::parse) {
            return Some(j);
        }
    }
}
fn send(m: Json) {
    let t = m.to_string();
    let mut o = std::io::stdout().lock();
    let _ = write!(o, "Content-Length: {}\r\n\r\n{t}", t.len());
    let _ = o.flush();
}

// ---- sitios del texto ----
/// Los editores cuentan columnas en unidades de 16 bits; Fragua, en caracteres desde 1.
fn to_editor(text: &str, p: Pos) -> Json {
    let line = p.line.max(1) as usize - 1;
    let col: usize = text.lines().nth(line).unwrap_or("").chars().take(p.col.max(1) as usize - 1).map(char::len_utf16).sum();
    obj! { "line": line, "character": col }
}
fn range(text: &str, p: Pos, len: usize) -> Json {
    obj! { "start": to_editor(text, p), "end": to_editor(text, Pos { col: p.col.saturating_add(len as u16), ..p }) }
}
/// Línea (desde 0) y posición en bytes dentro de ella.
fn from_editor<'a>(text: &'a str, at: &Json) -> (usize, &'a str, usize) {
    let (line, col) = (at.get("line").int().unwrap_or(0), at.get("character").int().unwrap_or(0));
    let l = text.lines().nth(line).unwrap_or("");
    let (mut i, mut n) = (0, 0);
    for c in l.chars() {
        if n >= col {
            break;
        }
        n += c.len_utf16();
        i += c.len_utf8();
    }
    (line, l, i)
}
fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric() || c as u32 >= 0x80
}
/// La palabra bajo el cursor: dónde empieza y dónde acaba, en bytes.
fn word_at(l: &str, i: usize) -> (usize, usize) {
    let a = l[..i].char_indices().rev().take_while(|c| is_word(c.1)).last().map_or(i, |c| c.0);
    let b = i + l[i..].chars().take_while(|c| is_word(*c)).map(char::len_utf8).sum::<usize>();
    (a, b)
}
/// Longitud de lo que hay en `p`, para subrayarlo.
fn length(text: &str, p: Pos) -> usize {
    let l: Vec<char> = text.lines().nth(p.line.max(1) as usize - 1).unwrap_or("").chars().skip(p.col.max(1) as usize - 1).collect();
    l.iter().take_while(|c| is_word(**c)).count().max(1)
}
/// Donde está escrito `name`, a partir de `p` en la misma línea.
fn name_pos(text: &str, p: Pos, name: &str) -> Pos {
    let l: Vec<char> = text.lines().nth(p.line.max(1) as usize - 1).unwrap_or("").chars().collect();
    let n: Vec<char> = name.chars().collect();
    let from = p.col.max(1) as usize - 1;
    let hit = (from..l.len()).find(|i| l[*i..].starts_with(&n) && (*i == 0 || !is_word(l[i - 1])) && !l.get(i + n.len()).is_some_and(|c| is_word(*c)));
    hit.map_or(p, |i| Pos { col: i as u16 + 1, ..p })
}

fn to_path(uri: &str) -> PathBuf {
    let s = uri.strip_prefix("file://").unwrap_or(uri).as_bytes();
    let mut b = vec![];
    let mut i = 0;
    while i < s.len() {
        let hex = (s[i] == b'%').then(|| std::str::from_utf8(s.get(i + 1..i + 3)?).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        b.push(hex.unwrap_or(s[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let s = String::from_utf8_lossy(&b).to_string();
    // En Windows llega como /c:/carpeta.
    let drive = s.len() > 2 && s.as_bytes()[0] == b'/' && s.as_bytes()[2] == b':';
    PathBuf::from(if drive { &s[1..] } else { &s })
}
fn to_uri(p: &str) -> String {
    let mut r = String::from(if p.starts_with('/') { "file://" } else { "file:///" });
    for b in p.replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) { r.push(b as char) } else { r += &format!("%{b:02X}") }
    }
    r
}

/// Los comentarios que hay justo encima de una línea.
fn docs(text: &str, line: u32) -> String {
    let l: Vec<&str> = text.lines().take(line.max(1) as usize - 1).collect();
    let mut v: Vec<&str> = l.iter().rev().map_while(|l| l.trim().strip_prefix("//")).map(str::trim).collect();
    v.reverse();
    v.join("\n")
}

/// Lo que promete una función o cumple un struct: las líneas «requires» y «ensures» que siguen a la primera.
fn contract(text: &str, line: u32) -> String {
    let is = |l: &&str| l.trim_start().starts_with("requires ") || l.trim_start().starts_with("ensures ");
    // Los de un struct van detrás de su llave.
    let own = text.lines().skip((line as usize).saturating_sub(1));
    let long = own.clone().next().is_some_and(|l| l.trim_start().starts_with("struct ") && !l.contains('}'));
    let body = if long { own.clone().take_while(|l| !l.trim_start().starts_with('}')).count() } else { 0 };
    own.skip(body + 1).take_while(is).map(|l| format!("\n    {}", l.trim().trim_end_matches('{').trim_end())).collect()
}

impl Server {
    fn handle(&mut self, m: &Json) {
        let (id, p) = (m.get("id"), m.get("params"));
        let uri = p.get("textDocument").get("uri").str().unwrap_or("").to_string();
        let Some(method) = m.get("method").str() else { return };
        match method {
            "textDocument/didOpen" | "textDocument/didChange" => {
                let t = p.get("textDocument").get("text").str().or(p.get("contentChanges").list().last().and_then(|c| c.get("text").str()));
                let Some(t) = t else { return };
                let d = self.docs.entry(uri.clone()).or_insert_with(|| Doc {
                    path: to_path(&uri),
                    text: String::new(),
                    good: None,
                    good_text: String::new(),
                    dirty: true,
                    unproved: false,
                    lenses: vec![],
                    found: vec![],
                });
                d.text = t.to_string();
                d.dirty = true;
                d.found.clear();
                return;
            }
            "fragua/found" => return self.found(m),
            "textDocument/didClose" => {
                self.docs.remove(&uri);
                return send(obj! { "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": obj! { "uri": uri, "diagnostics": vec![] } });
            }
            _ => {}
        }
        if *id == Json::Null {
            return;
        }
        // Las preguntas se responden con el texto al día.
        self.analyze();
        let r = catch_unwind(AssertUnwindSafe(|| match method {
            "initialize" => {
                self.refresh = *p.get("capabilities").get("workspace").get("codeLens").get("refreshSupport") == Json::Bool(true);
                Some(obj! {
                    "serverInfo": obj! { "name": "fragua", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": obj! {
                        "textDocumentSync": 1usize,
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "documentSymbolProvider": true,
                        "inlayHintProvider": true,
                        "codeLensProvider": obj! {},
                        "completionProvider": obj! { "triggerCharacters": vec![".".into()] },
                        "executeCommandProvider": obj! { "commands": vec!["fragua.buscar".into()] },
                    },
                })
            }
            "shutdown" => Some(Json::Null),
            "workspace/executeCommand" => {
                let uri = p.get("arguments").list().first().and_then(|u| u.str()).unwrap_or("").to_string();
                self.search(&uri);
                Some(Json::Null)
            }
            _ => {
                let d = self.docs.get_mut(&uri)?;
                let at = p.get("position");
                match method {
                    "textDocument/hover" => Some(d.hover(at).unwrap_or(Json::Null)),
                    "textDocument/definition" => Some(d.definition(at).unwrap_or(Json::Null)),
                    "textDocument/completion" => Some(d.complete(at).into()),
                    "textDocument/documentSymbol" => Some(d.symbols().into()),
                    "textDocument/inlayHint" => Some(d.hints().into()),
                    "textDocument/codeLens" => Some(d.lens_list(&uri).into()),
                    _ => None,
                }
            }
        }));
        send(match r {
            Ok(Some(r)) => obj! { "jsonrpc": "2.0", "id": id.clone(), "result": r },
            Ok(None) => obj! { "jsonrpc": "2.0", "id": id.clone(), "error": obj! { "code": Json::Num(-32601.0), "message": "no disponible" } },
            Err(_) => obj! { "jsonrpc": "2.0", "id": id.clone(), "error": obj! { "code": Json::Num(-32603.0), "message": "fallo interno" } },
        });
    }

    fn analyze(&mut self) {
        let texts: HashMap<PathBuf, String> = self.docs.values().map(|d| (key(&d.path), d.text.clone())).collect();
        for (uri, d) in self.docs.iter_mut().filter(|d| d.1.dirty) {
            d.dirty = false;
            let _ = catch_unwind(AssertUnwindSafe(|| d.check(&texts)));
            d.publish(uri);
        }
    }

    fn prove(&mut self) {
        for d in self.docs.values_mut().filter(|d| d.unproved) {
            d.unproved = false;
            let r = catch_unwind(AssertUnwindSafe(|| d.prove()));
            if r.is_err() {
                // Un fallo a medias puede haber dejado el programa a medio mirar.
                d.good = None;
            }
        }
        self.show_lenses();
    }
    fn show_lenses(&mut self) {
        if self.refresh {
            self.next += 1;
            send(obj! { "jsonrpc": "2.0", "id": format!("r{}", self.next), "method": "workspace/codeLens/refresh" });
        }
    }

    /// Busca ejemplos que rompan las promesas, con `fragua prove` en otro proceso y sin dejar
    /// de atender al editor mientras tanto.
    fn search(&mut self, uri: &str) {
        let Some(d) = self.docs.get_mut(uri) else { return };
        for l in d.lenses.iter_mut().filter(|l| l.open) {
            l.text = tr("buscando un fallo…", "looking for a failure…").into();
            l.open = false;
        }
        let (uri, text, path, mail) = (uri.to_string(), d.text.clone(), d.path.clone(), self.mail.clone());
        std::thread::spawn(move || {
            let run = || {
                use std::process::{Command, Stdio};
                let mut c = Command::new(std::env::current_exe()?);
                let mut c = c.args(["prove", "--json", "--stdin"]).arg(&path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
                c.stdin.take().unwrap().write_all(text.as_bytes())?;
                c.wait_with_output()
            };
            let out = run().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let r = Json::parse(out.trim()).unwrap_or(Json::Null);
            let _ = mail.send(obj! { "method": "fragua/found", "uri": uri, "text": text, "result": r });
        });
        self.show_lenses();
    }
    fn found(&mut self, m: &Json) {
        let uri = m.get("uri").str().unwrap_or("");
        // Si el texto ha cambiado mientras tanto, el resultado ya no vale.
        let Some(d) = self.docs.get_mut(uri).filter(|d| Some(d.text.as_str()) == m.get("text").str()) else { return };
        let r = m.get("result");
        d.found.clear();
        for i in r.list() {
            let line = i.get("line").int().unwrap_or(1);
            let Some(msg) = i.get("broken").str() else { continue };
            let p = Pos { line: line as u32, col: 1, file: 0 };
            let p = name_pos(&d.text, p, i.get("name").str().unwrap_or(""));
            let bad = *i.get("false") == Json::Bool(true);
            let msg = if bad { format!("{} {msg}", tr("Falso: falla con", "False: fails with")) } else { format!("{} {msg}", tr("Se para con", "Stops with")) };
            d.found.push(obj! { "range": range(&d.text, p, length(&d.text, p)), "severity": if bad { 1usize } else { 3 }, "source": "fragua prove", "message": msg });
        }
        for l in &mut d.lenses {
            if let Some(i) = r.list().iter().find(|i| i.get("line").int() == Some(l.line)) {
                l.text = i.get("summary").str().unwrap_or("").to_string();
                l.open = false;
            }
        }
        d.publish(uri);
        self.show_lenses();
    }
}
/// En Windows, la misma ruta puede llegar con otras mayúsculas u otras barras.
fn key(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().replace('\\', "/");
    PathBuf::from(if cfg!(windows) { s.to_lowercase() } else { s })
}

impl Doc {
    fn load(&self, texts: &HashMap<PathBuf, String>, me: Option<&str>) -> Result<Front, (front::Sources, Error)> {
        let read = |p: &Path| match me {
            Some(t) if p == self.path => Some(t.to_string()),
            _ => texts.get(&key(p)).cloned().or_else(|| front::disk(p)),
        };
        front::load(&self.path, &read, true)
    }
    fn check(&mut self, texts: &HashMap<PathBuf, String>) {
        self.unproved = false;
        let errors = match self.load(texts, None) {
            Ok(mut f) => {
                let errors: Vec<Json> = f.check_all().iter().map(|e| self.problem(e, &f.src)).collect();
                self.unproved = errors.is_empty();
                self.good = Some(f);
                self.good_text = self.text.clone();
                errors
            }
            Err((src, e)) => vec![self.problem(&e, &src)],
        };
        if !self.unproved {
            self.lenses.clear();
        }
        self.found = errors;
    }
    fn problem(&self, e: &Error, src: &front::Sources) -> Json {
        let msg = tr(&e.es, &e.en).to_string();
        let file = &src.names[e.pos.file as usize];
        let first = Pos { line: 1, col: 1, file: 0 };
        // El fallo puede estar en otro archivo de los que usa este.
        let here = key(Path::new(file)) == key(&self.path);
        let (p, msg) = if here { (e.pos, msg) } else { (first, format!("{file}:{}: {msg}", e.pos.line)) };
        obj! { "range": range(&self.text, p, length(&self.text, p)), "severity": 1usize, "source": "fragua", "message": msg }
    }
    fn publish(&self, uri: &str) {
        send(obj! { "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": obj! { "uri": uri, "diagnostics": self.found.clone() } });
    }

    /// Número de este archivo dentro del programa.
    fn file(&self) -> u16 {
        self.good.as_ref().map_or(0, |f| f.src.names.iter().position(|n| key(Path::new(n)) == key(&self.path)).unwrap_or(0) as u16)
    }
    fn prove(&mut self) {
        let file = self.file();
        let Some(f) = &mut self.good else { return };
        let mut known = prove::Known::default();
        let mut lenses = vec![];
        for fid in prove::subjects(&mut f.prog, f.first_user_fn) {
            let d = f.prog.cx.fns[fid].clone();
            if d.pos.file != file {
                continue;
            }
            let id = f.prog.cx.inst(fid, vec![]);
            let v = prove::verify(&mut f.prog, &mut known, id);
            let sure = v.keeps() && (!d.is_test || v.never_stops());
            let mut text = if sure { tr("✓ demostrado", "✓ proved").to_string() } else { tr("? sin demostrar", "? not proved").to_string() };
            if sure && !v.never_stops() {
                text += tr(" · podría pararse", " · it could stop");
            }
            for l in &v.found {
                text += &format!(" · {l}");
            }
            lenses.push(Lens { line: d.pos.line as usize, text, open: !(sure && v.never_stops()) });
        }
        self.lenses = lenses;
    }
    fn lens_list(&self, uri: &str) -> Vec<Json> {
        let mut r = vec![];
        for l in &self.lenses {
            let p = Pos { line: l.line as u32, col: 1, file: 0 };
            let c = |title: String, cmd: &str| obj! { "range": range(&self.text, p, 1), "command": obj! { "title": title, "command": cmd, "arguments": vec![uri.into()] } };
            r.push(c(l.text.clone(), ""));
            if l.open {
                r.push(c(tr("buscar un fallo", "look for a failure").into(), "fragua.buscar"));
            }
        }
        r
    }

    /// Lo que se sabe del nombre que hay en una posición.
    fn note(&self, at: &Json) -> Option<(&Note, &Front)> {
        let (line, l, i) = from_editor(&self.text, at);
        let (a, b) = word_at(l, i);
        let (word, col) = (&l[a..b], l[..a].chars().count() as u16 + 1);
        // Con un error de sintaxis se usa la última versión buena, si esta línea no ha cambiado.
        let f = self.good.as_ref()?;
        if self.good_text.lines().nth(line) != Some(l) {
            return None;
        }
        let file = self.file();
        let hit = |n: &&Note| {
            let p = if n.kind == Kind::New { name_pos(&self.good_text, n.pos, n.name) } else { n.pos };
            n.name == word && p.file == file && p.line as usize == line + 1 && p.col == col
        };
        f.prog.cx.notes.as_ref()?.iter().find(hit).map(|n| (n, f))
    }
    /// La función, tipo o constante del programa que se llama así y está declarada en esta línea,
    /// o el tipo que se nombra.
    fn global(&self, at: &Json) -> Option<(String, Pos, &Front)> {
        let (line, l, i) = from_editor(&self.text, at);
        let (a, b) = word_at(l, i);
        let (f, word, file) = (self.good.as_ref()?, &l[a..b], self.file());
        if let Some(d) = f.prog.cx.fns.iter().find(|d| d.name == word && d.pos.file == file && d.pos.line as usize == line + 1) {
            return Some((d.signature(), d.pos, f));
        }
        let d = &f.prog.cx.adts[*f.prog.cx.adt_by_name.get(word)? as usize];
        let g = if d.generics.is_empty() { String::new() } else { format!("<{}>", d.generics.join(", ")) };
        let fields = |v: &[(Name, TypeE)], named: bool| v.iter().map(|(n, t)| if named { format!("{n}: {t}") } else { t.to_string() }).collect::<Vec<_>>().join(", ");
        let std = f.src.names[d.pos.file as usize].starts_with("std/");
        let text = if std {
            format!("{} {}{g}", if d.is_enum { "enum" } else { "struct" }, d.name)
        } else if d.is_enum {
            let v: Vec<_> = d.variants.iter().map(|v| if v.1.is_empty() { v.0.to_string() } else { format!("{}({})", v.0, fields(&v.1, false)) }).collect();
            format!("enum {}{g} {{ {} }}", d.name, v.join(", "))
        } else {
            format!("struct {}{g} {{ {} }}", d.name, fields(&d.variants[0].1, true))
        };
        Some((text, d.pos, f))
    }
    fn hover(&self, at: &Json) -> Option<Json> {
        let (text, doc) = match self.note(at) {
            Some((n, f)) => {
                match (n.kind, n.def.map(|p| (&f.src.texts[p.file as usize], p.line))) {
                    (Kind::Fn(_), Some((t, l))) => (n.text.clone() + &contract(t, l), docs(t, l)),
                    _ => (n.text.clone(), String::new()),
                }
            }
            None => {
                let (t, p, f) = self.global(at)?;
                let text = &f.src.texts[p.file as usize];
                (t + &contract(text, p.line), docs(text, p.line))
            }
        };
        Some(obj! { "contents": obj! { "kind": "markdown", "value": format!("```fragua\n{text}\n```\n{doc}") } })
    }
    fn definition(&self, at: &Json) -> Option<Json> {
        let (p, name, f) = match self.note(at) {
            Some((n, f)) => (n.def?, n.name.to_string(), f),
            None => {
                let (_, l, i) = from_editor(&self.text, at);
                let (a, b) = word_at(l, i);
                let (_, p, f) = self.global(at)?;
                (p, l[a..b].to_string(), f)
            }
        };
        let (file, text) = (&f.src.names[p.file as usize], &f.src.texts[p.file as usize]);
        let path = if file.starts_with("std/") {
            // La biblioteca va dentro del compilador: se deja una copia para poder leerla.
            let d = crate::cache_dir().join(file);
            if std::fs::read_to_string(&d).ok().as_ref() != Some(text) {
                std::fs::create_dir_all(d.parent()?).ok()?;
                std::fs::write(&d, text).ok()?;
            }
            d.to_string_lossy().to_string()
        } else {
            file.clone()
        };
        let p = name_pos(text, p, &name);
        Some(obj! { "uri": to_uri(&path), "range": range(text, p, name.chars().count()) })
    }

    fn symbols(&self) -> Vec<Json> {
        let Ok(m) = parse(&self.text, 0, false) else { return vec![] };
        let item = |name: &str, kind: usize, p: Pos| {
            let p = name_pos(&self.text, p, name);
            let r = range(&self.text, p, name.chars().count());
            obj! { "name": if name.is_empty() { "test" } else { name }, "kind": kind, "range": r.clone(), "selectionRange": r }
        };
        let mut v: Vec<(Pos, Json)> = m.adts.iter().map(|a| (a.pos, item(a.name, if a.is_enum { 10 } else { 23 }, a.pos))).collect();
        for f in m.fns.iter().filter(|f| f.name != LAW) {
            let name = match &f.self_ty {
                Some(TypeE::Name(_, t, _)) => format!("{t}.{}", f.name),
                _ => f.name.to_string(),
            };
            let mut j = item(f.name, if f.is_test { 24 } else if f.self_ty.is_some() { 6 } else { 12 }, f.pos);
            if let (Json::Obj(o), false) = (&mut j, name.is_empty()) {
                o[0].1 = name.into();
            }
            v.push((f.pos, j));
        }
        v.sort_by_key(|x| (x.0.line, x.0.col));
        v.into_iter().map(|x| x.1).collect()
    }

    /// El tipo de cada variable que no lo lleva escrito.
    fn hints(&self) -> Vec<Json> {
        let Some(f) = self.good.as_ref().filter(|_| self.good_text == self.text) else { return vec![] };
        let file = self.file();
        let mut r = vec![];
        let mut seen = vec![];
        for n in f.prog.cx.notes.iter().flatten().filter(|n| n.kind == Kind::New && n.pos.file == file) {
            let p = name_pos(&self.text, n.pos, n.name);
            let l: Vec<char> = self.text.lines().nth(p.line as usize - 1).unwrap_or("").chars().collect();
            let (before, after) = l.split_at((p.col as usize - 1).min(l.len()));
            let before: String = before.iter().collect();
            let bare = ["let", "var", "for"].iter().any(|w| before.trim_end().ends_with(w));
            let typed = after.iter().skip(n.name.chars().count()).find(|c| **c != ' ') == Some(&':');
            let Some(ty) = n.text.split_once(": ").map(|t| t.1).filter(|t| !t.contains('_')) else { continue };
            if bare && !typed && !seen.contains(&p) {
                seen.push(p);
                let end = Pos { col: p.col + n.name.chars().count() as u16, ..p };
                r.push(obj! { "position": to_editor(&self.text, end), "label": format!(": {ty}"), "kind": 1usize });
            }
        }
        r
    }

    fn complete(&self, at: &Json) -> Vec<Json> {
        let (line, l, i) = from_editor(&self.text, at);
        let (a, b) = word_at(l, i);
        if l[..a].contains("//") {
            return vec![];
        }
        let after_dot = l[..a].ends_with('.') && !l[..a].ends_with("..");
        let (members, asked) = self.ask(line, l, a, b).unwrap_or((vec![], None));
        let f = asked.as_ref().or(self.good.as_ref());
        let mut out = vec![];
        let mut add = |name: &str, kind: usize, detail: &str, doc: String| {
            if !out.iter().any(|j: &Json| j.get("label").str() == Some(name)) {
                // Primero lo propio, luego las funciones y al final las palabras del lenguaje.
                let first = match kind {
                    5 | 6 | 20 => 0,
                    14 | 25 => 2,
                    _ => 1,
                };
                out.push(obj! { "label": name, "kind": kind, "detail": detail, "documentation": doc, "sortText": format!("{first}{name}") });
            }
        };
        let doc_of = |f: &Front, d: &FnDecl| docs(&f.src.texts[d.pos.file as usize], d.pos.line);
        for m in &members {
            let kind = if m.fid.is_some() { 2 } else if after_dot { 5 } else { 6 };
            let doc = m.fid.zip(f).map_or(String::new(), |(i, f)| doc_of(f, &f.prog.cx.fns[i]));
            add(m.name, kind, &m.text, doc);
        }
        let Some(f) = f else { return out };
        let cx = &f.prog.cx;
        if after_dot {
            // Tipo.  →  sus variantes y las funciones que no necesitan un valor.
            let (x, y) = word_at(l, a - 1);
            let owner = l[x..y].to_string();
            if let Some(d) = cx.adt_by_name.get(owner.as_str()).map(|i| &cx.adts[*i as usize]).filter(|_| members.is_empty()) {
                if d.is_enum {
                    d.variants.iter().for_each(|v| add(v.0, 20, d.name, String::new()));
                }
                let mut fs: Vec<_> = cx.methods.iter().filter(|(k, _)| k.0 == d.name && !k.1.starts_with("__") && k.1 != LAW).map(|(k, f)| (k.1, *f)).collect();
                fs.sort_unstable();
                for (n, i) in fs {
                    let d = &cx.fns[i];
                    if d.params.first().is_none_or(|p| p.name != "self") {
                        add(n, 3, &d.signature(), doc_of(f, d));
                    }
                }
            }
            return out;
        }
        for w in ["fn", "let", "var", "if", "else", "match", "for", "in", "while", "loop", "return", "break", "continue", "struct", "enum", "impl", "use", "const", "test", "true", "false", "requires", "ensures", "mut", "move", "as", "all", "any", "old"] {
            add(w, 14, "", String::new());
        }
        for (w, t) in [("print", "print(texto)"), ("eprint", "eprint(texto)"), ("write", "write(texto)"), ("panic", "panic(texto)"), ("assert", "assert(condición)")] {
            add(w, 3, t, String::new());
        }
        for w in ["int", "float", "bool", "char", "byte", "str", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64"] {
            add(w, 25, "", String::new());
        }
        let mut names: Vec<_> = cx.adts.iter().map(|d| (d.name, if d.is_enum { 13 } else { 22 }, String::new(), String::new())).collect();
        names.extend(cx.fns.iter().filter(|d| d.self_ty.is_none() && !d.is_test && d.body.is_some() && d.name != "main").map(|d| (d.name, 3, d.signature(), doc_of(f, d))));
        for (n, k, t, d) in names {
            if !n.starts_with("__") {
                add(n, k, &t, d);
            }
        }
        out
    }
    /// Escribe una marca donde está el cursor y deja que el comprobador diga qué cabe ahí.
    fn ask(&self, line: usize, l: &str, a: usize, b: usize) -> Option<(Vec<Item>, Option<Front>)> {
        let open = |c, d| l[..a].matches(c).count().saturating_sub(l[..a].matches(d).count());
        let close = format!("{}{}", "]".repeat(open('[', ']')), ")".repeat(open('(', ')')));
        let rest = &l[b..];
        // Lo que sigue al cursor suele estar a medias: se prueba con ello y sin ello.
        for tail in [rest.to_string(), close.clone(), format!("{close} {{}}"), format!("{close} }}")] {
            let mut t = String::with_capacity(self.text.len() + 40);
            for (i, x) in self.text.lines().enumerate() {
                if i == line {
                    t += &l[..a];
                    t += MARK;
                    t += &tail;
                } else {
                    t += x;
                }
                t.push('\n');
            }
            if let Ok(mut f) = self.load(&HashMap::new(), Some(&t)) {
                f.check_all();
                let v = std::mem::take(&mut f.prog.cx.asked);
                if !v.is_empty() {
                    return Some((v, Some(f)));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places() {
        let t = "let ñ😀x = 1\nfoo(ab, b)";
        let p = Pos { file: 0, line: 1, col: 7 };
        assert_eq!(to_editor(t, p).get("character").int(), Some(7));
        let (_, l, i) = from_editor(t, &obj! { "line": 0usize, "character": 7usize });
        assert_eq!(&l[i..], "x = 1");
        assert_eq!(name_pos(t, Pos { file: 0, line: 2, col: 4 }, "b").col, 9);
        let u = "file:///c%3A/Mis%20cosas/%C3%B1.fra";
        assert_eq!(to_path(u), PathBuf::from("c:/Mis cosas/ñ.fra"));
        assert_eq!(to_uri("c:/Mis cosas/ñ.fra"), u);
    }
}
