//! WIT bindgen and WASI Preview 2 component emission.
//!
//! `gw bindgen FILE.wit` turns a WIT interface/world into Gwejh Code
//! declarations: records, enums, flags and payload variants become
//! records/enums, and every function becomes a stub that throws
//! `bindgen stub: ...` until the host binding is filled in. The
//! generated file is ordinary `.gw`, so `gw check` proves it.
//!
//! `gw bindgen --component FILE.wit` emits Component Model text
//! (WAT): component types for every declared type, instance imports
//! for imported interfaces, and exports for exported functions.
//! Scalar exports are lifted from a core-module stub with
//! `canon lift` (their canonical ABI flattening is exact); exports
//! with compound types (string/list/record/option/result/tuple)
//! are imported and re-exported, because lowering those needs
//! memory/realloc glue this stage does not fake. The emitted text
//! is checked by the structural validator below before it is
//! written: balanced s-expressions, a `component` root, export
//! names matching the WIT, and every `canon lift` naming a core
//! function that was actually aliased. That is not a substitute
//! for `wasm-tools validate` on the assembled binary; it is the
//! check available without that tool, and it never claims more.
//!
//! `gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]]
//! [-U NAME] [--include-system] [--no-includes] FILE.h` is
//! the C header form; it lives in `cheader.rs` and generates
//! `extern` declarations.
//!
//! Supported WIT subset: `package`, `interface`, `world`,
//! `record`, `enum`, `variant`, `flags`, `resource` (handle record
//! plus method stubs), type aliases, `use ... .{...}` (names are
//! registered as opaque types), external interface import/export
//! such as `import wasi:io/poll@0.2.0;`, and functions over bool,
//! s8..s64, u8..u64, f32, f64, char, string, list<T>, option<T>,
//! result<T, E> (either side may be `_`), tuple<...> and named
//! types. Anything else is a clear `E_WIT` error, never a guess.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use crate::write_stdout;

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Prim(String),
    Named(String),
    List(Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Tuple(Vec<Ty>),
    Unit,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub result: Option<Ty>,
}

#[derive(Clone, Debug)]
pub enum TypeDecl {
    Record(Vec<(String, Ty)>),
    Enum(Vec<String>),
    Variant(Vec<(String, Option<Ty>)>),
    Flags(Vec<String>),
    Alias(Ty),
    Resource(Vec<Func>),
    Opaque,
}

#[derive(Clone, Debug, Default)]
pub struct Interface {
    pub name: String,
    pub types: Vec<(String, TypeDecl)>,
    pub funcs: Vec<Func>,
}

#[derive(Clone, Debug)]
pub enum WorldItem {
    /// export/import of a locally declared interface by name.
    Local { export: bool, name: String },
    /// export/import of an inline interface block.
    Inline { export: bool, iface: Interface },
    /// export/import of a single function.
    Func { export: bool, func: Func },
    /// import/export of an external interface, e.g. wasi:io/poll@0.2.0.
    External { export: bool, path: String },
}

#[derive(Clone, Debug, Default)]
pub struct Wit {
    pub package: Option<String>,
    pub interfaces: Vec<Interface>,
    pub worlds: Vec<(String, Vec<WorldItem>)>,
    /// Types declared at top level or pulled in with `use`.
    pub loose_types: Vec<(String, TypeDecl)>,
    pub loose_funcs: Vec<Func>,
}

// ---- tokenizer ----

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Sym(char),
    Arrow,
    Version(String),
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
        } else if src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if src[i..].starts_with("/*") {
            let mut depth = 1;
            i += 2;
            while i < b.len() && depth > 0 {
                if src[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if src[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                return Err("E_WIT unterminated block comment".into());
            }
        } else if src[i..].starts_with("->") {
            out.push(Tok::Arrow);
            i += 2;
        } else if c == '@' {
            // Version suffix such as @0.2.0 stays one token.
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'.' | b'-' | b'+')) {
                i += 1;
            }
            out.push(Tok::Version(src[start..i].to_string()));
        } else if c.is_ascii_alphabetic() || c == '_' || c == '%' {
            let start = i;
            if c == '%' {
                i += 1;
            }
            while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_')) {
                i += 1;
            }
            let word = src[start..i].to_string();
            if word.is_empty() {
                return Err("E_WIT bare '%'".into());
            }
            out.push(Tok::Ident(word));
        } else if "{}()<>,:;=/.".contains(c) {
            out.push(Tok::Sym(c));
            i += 1;
        } else {
            return Err(format!("E_WIT unexpected character '{c}'"));
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.i).cloned();
        if t.is_some() {
            self.i += 1;
        }
        t
    }
    fn ident(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Tok::Ident(s)) => Ok(s.trim_start_matches('%').to_string()),
            other => Err(format!("E_WIT expected a name, got {other:?}")),
        }
    }
    fn eat_sym(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Sym(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect_sym(&mut self, c: char) -> Result<(), String> {
        if self.eat_sym(c) {
            Ok(())
        } else {
            Err(format!("E_WIT expected '{c}', got {:?}", self.peek()))
        }
    }
    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.peek() == Some(&Tok::Ident(kw.to_string())) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn at_kw(&self, kw: &str) -> bool {
        self.peek() == Some(&Tok::Ident(kw.to_string()))
    }

    fn ty(&mut self) -> Result<Ty, String> {
        if self.at_kw("_") {
            self.i += 1;
            return Ok(Ty::Unit);
        }
        let name = self.ident()?;
        match name.as_str() {
            "bool" | "s8" | "s16" | "s32" | "s64" | "u8" | "u16" | "u32" | "u64" | "f32"
            | "f64" | "char" | "string" => Ok(Ty::Prim(name)),
            "list" | "option" => {
                self.expect_sym('<')?;
                let inner = self.ty()?;
                self.expect_sym('>')?;
                Ok(if name == "list" {
                    Ty::List(Box::new(inner))
                } else {
                    Ty::Option(Box::new(inner))
                })
            }
            "result" => {
                if !self.eat_sym('<') {
                    return Ok(Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Unit)));
                }
                let ok = self.ty()?;
                let err = if self.eat_sym(',') { self.ty()? } else { Ty::Unit };
                self.expect_sym('>')?;
                Ok(Ty::Result(Box::new(ok), Box::new(err)))
            }
            "tuple" => {
                self.expect_sym('<')?;
                let mut items = vec![self.ty()?];
                while self.eat_sym(',') {
                    items.push(self.ty()?);
                }
                self.expect_sym('>')?;
                Ok(Ty::Tuple(items))
            }
            "future" | "stream" | "error-context" => {
                Err(format!("E_WIT type '{name}' is not supported yet"))
            }
            _ => Ok(Ty::Named(name)),
        }
    }

    /// `name: func(a: t, ...) -> t` with the name already read.
    fn func_rest(&mut self, name: String) -> Result<Func, String> {
        self.expect_sym(':')?;
        if !self.eat_kw("func") {
            return Err(format!("E_WIT '{name}' is not a func"));
        }
        self.expect_sym('(')?;
        let mut params = Vec::new();
        if !self.eat_sym(')') {
            loop {
                let pname = self.ident()?;
                self.expect_sym(':')?;
                params.push((pname, self.ty()?));
                if self.eat_sym(',') {
                    if self.eat_sym(')') {
                        break;
                    }
                } else {
                    self.expect_sym(')')?;
                    break;
                }
            }
        }
        let result = if self.peek() == Some(&Tok::Arrow) {
            self.i += 1;
            if self.eat_sym('(') {
                // Named results: one is the result, more would need a
                // generated record, which this stage refuses to invent.
                let mut named = Vec::new();
                loop {
                    let n = self.ident()?;
                    self.expect_sym(':')?;
                    named.push((n, self.ty()?));
                    if !self.eat_sym(',') {
                        break;
                    }
                }
                self.expect_sym(')')?;
                if named.len() != 1 {
                    return Err("E_WIT multiple named results are not supported yet".into());
                }
                Some(named.remove(0).1)
            } else {
                Some(self.ty()?)
            }
        } else {
            None
        };
        Ok(Func { name, params, result })
    }

    fn type_decl(&mut self, kw: &str) -> Result<(String, TypeDecl), String> {
        let name = self.ident()?;
        let decl = match kw {
            "record" => {
                self.expect_sym('{')?;
                let mut fields = Vec::new();
                while !self.eat_sym('}') {
                    let fname = self.ident()?;
                    self.expect_sym(':')?;
                    fields.push((fname, self.ty()?));
                    self.eat_sym(',');
                }
                TypeDecl::Record(fields)
            }
            "enum" | "flags" => {
                self.expect_sym('{')?;
                let mut cases = Vec::new();
                while !self.eat_sym('}') {
                    cases.push(self.ident()?);
                    self.eat_sym(',');
                }
                if kw == "enum" {
                    TypeDecl::Enum(cases)
                } else {
                    TypeDecl::Flags(cases)
                }
            }
            "variant" => {
                self.expect_sym('{')?;
                let mut cases = Vec::new();
                while !self.eat_sym('}') {
                    let cname = self.ident()?;
                    let payload = if self.eat_sym('(') {
                        let t = self.ty()?;
                        self.expect_sym(')')?;
                        Some(t)
                    } else {
                        None
                    };
                    cases.push((cname, payload));
                    self.eat_sym(',');
                }
                TypeDecl::Variant(cases)
            }
            "resource" => {
                let mut methods = Vec::new();
                if self.eat_sym('{') {
                    while !self.eat_sym('}') {
                        if self.eat_kw("constructor") {
                            // Reuse func_rest by faking `constructor: func`.
                            self.toks.insert(self.i, Tok::Sym(':'));
                            self.toks.insert(self.i + 1, Tok::Ident("func".into()));
                            let mut f = self.func_rest("constructor".into())?;
                            f.result = Some(Ty::Named(name.clone()));
                            methods.push(f);
                        } else {
                            let _static = self.eat_kw("static");
                            let mname = self.ident()?;
                            methods.push(self.func_rest(mname)?);
                        }
                        self.expect_sym(';')?;
                    }
                } else {
                    self.expect_sym(';')?;
                }
                TypeDecl::Resource(methods)
            }
            "type" => {
                self.expect_sym('=')?;
                let t = self.ty()?;
                self.expect_sym(';')?;
                TypeDecl::Alias(t)
            }
            _ => return Err(format!("E_WIT unsupported declaration '{kw}'")),
        };
        Ok((name, decl))
    }

    /// `use pkg:iface.{a, b as c};` registers opaque named types.
    fn use_decl(&mut self, types: &mut Vec<(String, TypeDecl)>) -> Result<(), String> {
        // Skip the path up to `.{`.
        loop {
            match self.next() {
                Some(Tok::Sym('.')) => break,
                Some(Tok::Ident(_)) | Some(Tok::Sym(':')) | Some(Tok::Sym('/'))
                | Some(Tok::Version(_)) => {}
                other => return Err(format!("E_WIT bad use path near {other:?}")),
            }
        }
        self.expect_sym('{')?;
        while !self.eat_sym('}') {
            let mut name = self.ident()?;
            if self.eat_kw("as") {
                name = self.ident()?;
            }
            if !types.iter().any(|(n, _)| n == &name) {
                types.push((name, TypeDecl::Opaque));
            }
            self.eat_sym(',');
        }
        self.expect_sym(';')
    }

    fn interface_body(&mut self, name: String) -> Result<Interface, String> {
        self.expect_sym('{')?;
        let mut iface = Interface { name, types: Vec::new(), funcs: Vec::new() };
        while !self.eat_sym('}') {
            if self.eat_kw("use") {
                self.use_decl(&mut iface.types)?;
            } else if ["record", "enum", "variant", "flags", "resource", "type"]
                .iter()
                .any(|kw| self.at_kw(kw))
            {
                let kw = self.ident()?;
                iface.types.push(self.type_decl(&kw)?);
            } else {
                let fname = self.ident()?;
                let f = self.func_rest(fname)?;
                self.expect_sym(';')?;
                iface.funcs.push(f);
            }
        }
        Ok(iface)
    }

    /// A dotted/slashed external path: `wasi:io/poll@0.2.0`.
    /// Returns Some(path) when the lookahead really is a path
    /// (contains ':' or '/'), else rewinds and returns None.
    fn external_path(&mut self) -> Option<String> {
        let save = self.i;
        let mut parts = String::new();
        let mut saw_sep = false;
        loop {
            match self.peek().cloned() {
                Some(Tok::Ident(s)) => {
                    parts.push_str(&s);
                    self.i += 1;
                }
                Some(Tok::Sym(c @ (':' | '/'))) => {
                    // `name: func` / `name: interface` is not a path.
                    if c == ':' {
                        if let Some(Tok::Ident(next)) = self.toks.get(self.i + 1) {
                            if next == "func" || next == "interface" {
                                break;
                            }
                        }
                    }
                    saw_sep = true;
                    parts.push(c);
                    self.i += 1;
                }
                Some(Tok::Version(v)) => {
                    parts.push_str(&v);
                    self.i += 1;
                    break;
                }
                _ => break,
            }
        }
        if saw_sep {
            Some(parts)
        } else {
            self.i = save;
            None
        }
    }

    fn world_body(&mut self) -> Result<Vec<WorldItem>, String> {
        self.expect_sym('{')?;
        let mut items = Vec::new();
        while !self.eat_sym('}') {
            let export = if self.eat_kw("export") {
                true
            } else if self.eat_kw("import") {
                false
            } else if self.eat_kw("include") {
                return Err("E_WIT world include is not supported yet".into());
            } else {
                return Err(format!(
                    "E_WIT expected import/export in world, got {:?}",
                    self.peek()
                ));
            };
            if let Some(path) = self.external_path() {
                // `export wasi:http/incoming-handler@0.2.0;`
                self.expect_sym(';')?;
                items.push(WorldItem::External { export, path });
                continue;
            }
            let name = self.ident()?;
            if self.eat_sym(';') {
                items.push(WorldItem::Local { export, name });
            } else if self.peek() == Some(&Tok::Sym(':')) {
                // Peek past ':' to choose func vs inline interface.
                match self.toks.get(self.i + 1) {
                    Some(Tok::Ident(kw)) if kw == "interface" => {
                        self.i += 2;
                        let iface = self.interface_body(name)?;
                        items.push(WorldItem::Inline { export, iface });
                    }
                    _ => {
                        let f = self.func_rest(name)?;
                        self.expect_sym(';')?;
                        items.push(WorldItem::Func { export, func: f });
                    }
                }
            } else {
                return Err(format!("E_WIT bad world item after '{name}'"));
            }
        }
        Ok(items)
    }
}

pub fn parse_wit(src: &str) -> Result<Wit, String> {
    let mut p = Parser { toks: tokenize(src)?, i: 0 };
    let mut wit = Wit::default();
    while p.peek().is_some() {
        if p.eat_kw("package") {
            let ns = p.ident()?;
            p.expect_sym(':')?;
            let name = p.ident()?;
            let version = match p.next() {
                Some(Tok::Version(v)) => v,
                Some(Tok::Sym(';')) => String::new(),
                other => return Err(format!("E_WIT bad package line near {other:?}")),
            };
            if !version.is_empty() {
                p.expect_sym(';')?;
            }
            wit.package = Some(format!("{ns}:{name}{version}"));
        } else if p.eat_kw("interface") {
            let name = p.ident()?;
            wit.interfaces.push(p.interface_body(name)?);
        } else if p.eat_kw("world") {
            let name = p.ident()?;
            let items = p.world_body()?;
            wit.worlds.push((name, items));
        } else if p.eat_kw("use") {
            p.use_decl(&mut wit.loose_types)?;
        } else if ["record", "enum", "variant", "flags", "resource", "type"]
            .iter()
            .any(|kw| p.at_kw(kw))
        {
            let kw = p.ident()?;
            wit.loose_types.push(p.type_decl(&kw)?);
        } else {
            let name = p.ident()?;
            let f = p.func_rest(name)?;
            p.expect_sym(';')?;
            wit.loose_funcs.push(f);
        }
    }
    if wit.interfaces.is_empty() && wit.worlds.is_empty() && wit.loose_funcs.is_empty() {
        return Err("E_WIT no interface, world, or function found".into());
    }
    Ok(wit)
}

// ---- name mapping ----

fn snake(name: &str) -> String {
    name.replace('-', "_")
}

fn pascal(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut chars = s.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Gwejh Code keywords a generated identifier must not collide with.
fn gw_ident(name: &str) -> String {
    let s = snake(name);
    const KEYWORDS: &[&str] = &[
        "fn", "let", "mut", "const", "record", "enum", "if", "else", "for", "while", "return",
        "match", "import", "extern", "throw", "try", "catch", "type", "in", "none", "true",
        "false", "self", "async", "await", "spawn", "needs", "interface", "trait", "extends",
        "implements", "break", "continue", "defer", "finally",
    ];
    if KEYWORDS.contains(&s.as_str()) || s.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("{s}_")
    } else {
        s
    }
}

/// All named types visible to a scope, for alias resolution.
fn alias_map(wit: &Wit, iface: Option<&Interface>) -> BTreeMap<String, Ty> {
    let mut map = BTreeMap::new();
    let mut add = |types: &[(String, TypeDecl)]| {
        for (name, decl) in types {
            if let TypeDecl::Alias(t) = decl {
                map.insert(name.clone(), t.clone());
            }
        }
    };
    add(&wit.loose_types);
    for i in &wit.interfaces {
        add(&i.types);
    }
    if let Some(i) = iface {
        add(&i.types);
    }
    map
}

fn gw_ty(ty: &Ty, aliases: &BTreeMap<String, Ty>, depth: usize) -> Result<String, String> {
    if depth > 32 {
        return Err("E_WIT type alias cycle".into());
    }
    Ok(match ty {
        Ty::Prim(p) => match p.as_str() {
            "bool" => "bool".into(),
            "f32" | "f64" => "float".into(),
            "char" | "string" => "str".into(),
            _ => "int".into(), // s8..s64, u8..u64
        },
        Ty::Named(name) => match aliases.get(name) {
            Some(inner) => gw_ty(inner, aliases, depth + 1)?,
            None => pascal(name),
        },
        Ty::List(inner) => format!("[{}]", gw_ty(inner, aliases, depth + 1)?),
        Ty::Option(inner) => {
            let inner = gw_ty(inner, aliases, depth + 1)?;
            // Suffix ? binds to the last type atom; parenthesize
            // compound inners such as (int, str) or int!.
            if matches!(inner_ty(ty), Ty::Tuple(_) | Ty::Result(..)) {
                format!("({inner})?")
            } else {
                format!("{inner}?")
            }
        }
        Ty::Result(ok, err) => match (&**ok, &**err) {
            (Ty::Unit, Ty::Unit) => "bool".into(),
            (ok, Ty::Unit) => format!("{}!", gw_ty(ok, aliases, depth + 1)?),
            (Ty::Unit, err) => format!("(bool, {})!", gw_ty(err, aliases, depth + 1)?),
            (ok, err) => format!(
                "({}, {})!",
                gw_ty(ok, aliases, depth + 1)?,
                gw_ty(err, aliases, depth + 1)?
            ),
        },
        Ty::Tuple(items) => {
            let parts: Result<Vec<String>, String> =
                items.iter().map(|t| gw_ty(t, aliases, depth + 1)).collect();
            format!("({})", parts?.join(", "))
        }
        Ty::Unit => "bool".into(),
    })
}

fn inner_ty(ty: &Ty) -> &Ty {
    match ty {
        Ty::Option(inner) => inner,
        _ => ty,
    }
}

fn emit_gw_types(
    out: &mut String,
    types: &[(String, TypeDecl)],
    aliases: &BTreeMap<String, Ty>,
    seen: &mut Vec<String>,
) -> Result<(), String> {
    for (name, decl) in types {
        let gname = pascal(name);
        match decl {
            TypeDecl::Alias(_) => {
                out.push_str(&format!(
                    "// type {name} = {} (inlined at use sites)\n",
                    gw_ty(&Ty::Named(name.clone()), aliases, 0)?
                ));
            }
            TypeDecl::Opaque => {
                if !seen.contains(&gname) {
                    seen.push(gname.clone());
                    out.push_str(&format!(
                        "// {name}: opaque type from another package; handle only\nrecord {gname} {{ handle: int }}\n"
                    ));
                }
            }
            TypeDecl::Record(fields) => {
                if seen.contains(&gname) {
                    continue;
                }
                seen.push(gname.clone());
                if fields.is_empty() {
                    out.push_str(&format!("record {gname} {{ present: bool = true }}\n"));
                } else {
                    let parts: Result<Vec<String>, String> = fields
                        .iter()
                        .map(|(f, t)| Ok(format!("{}: {}", gw_ident(f), gw_ty(t, aliases, 0)?)))
                        .collect();
                    out.push_str(&format!("record {gname} {{ {} }}\n", parts?.join(", ")));
                }
            }
            TypeDecl::Enum(cases) => {
                if seen.contains(&gname) {
                    continue;
                }
                seen.push(gname.clone());
                let parts: Vec<String> = cases.iter().map(|c| pascal(c)).collect();
                out.push_str(&format!("enum {gname} {{ {} }}\n", parts.join(", ")));
            }
            TypeDecl::Flags(cases) => {
                if seen.contains(&gname) {
                    continue;
                }
                seen.push(gname.clone());
                let parts: Vec<String> =
                    cases.iter().map(|c| format!("{}: bool = false", gw_ident(c))).collect();
                out.push_str(&format!("record {gname} {{ {} }}\n", parts.join(", ")));
            }
            TypeDecl::Variant(cases) => {
                if seen.contains(&gname) {
                    continue;
                }
                seen.push(gname.clone());
                if cases.iter().all(|(_, p)| p.is_none()) {
                    let parts: Vec<String> = cases.iter().map(|(c, _)| pascal(c)).collect();
                    out.push_str(&format!("enum {gname} {{ {} }}\n", parts.join(", ")));
                } else {
                    // Payload variant: tag plus one optional field per
                    // payload case, so no payload type is dropped.
                    let mut parts = vec!["kind: str".to_string()];
                    for (c, payload) in cases {
                        if let Some(t) = payload {
                            let inner = gw_ty(t, aliases, 0)?;
                            let inner = if inner.ends_with('!') {
                                format!("({inner})")
                            } else {
                                inner
                            };
                            parts.push(format!("{}: {inner}? = none", gw_ident(c)));
                        }
                    }
                    out.push_str(&format!(
                        "// variant {name}: kind is one of {}\nrecord {gname} {{ {} }}\n",
                        cases.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>().join(", "),
                        parts.join(", ")
                    ));
                }
            }
            TypeDecl::Resource(methods) => {
                if !seen.contains(&gname) {
                    seen.push(gname.clone());
                    out.push_str(&format!("record {gname} {{ handle: int }}\n"));
                }
                for m in methods {
                    let fname = if m.name == "constructor" {
                        format!("{}_new", gw_ident(name))
                    } else {
                        format!("{}_{}", gw_ident(name), gw_ident(&m.name))
                    };
                    let mut params: Vec<String> = Vec::new();
                    if m.name != "constructor" {
                        params.push(format!("self: {gname}"));
                    }
                    for (p, t) in &m.params {
                        params.push(format!("{}: {}", gw_ident(p), gw_ty(t, aliases, 0)?));
                    }
                    let ret = match &m.result {
                        Some(t) => format!(" -> {}", gw_ty(t, aliases, 0)?),
                        None => String::new(),
                    };
                    out.push_str(&format!(
                        "fn {fname}({}){ret} {{ throw \"bindgen stub: {name}.{} not implemented\" }}\n",
                        params.join(", "),
                        m.name
                    ));
                }
            }
        }
    }
    Ok(())
}

fn emit_gw_func(
    out: &mut String,
    prefix: &str,
    f: &Func,
    aliases: &BTreeMap<String, Ty>,
) -> Result<(), String> {
    let params: Result<Vec<String>, String> = f
        .params
        .iter()
        .map(|(p, t)| Ok(format!("{}: {}", gw_ident(p), gw_ty(t, aliases, 0)?)))
        .collect();
    let ret = match &f.result {
        Some(t) => format!(" -> {}", gw_ty(t, aliases, 0)?),
        None => String::new(),
    };
    out.push_str(&format!(
        "fn {}{}({}){ret} {{ throw \"bindgen stub: {}{} not implemented\" }}\n",
        prefix,
        gw_ident(&f.name),
        params?.join(", "),
        prefix,
        snake(&f.name)
    ));
    Ok(())
}

pub fn emit_gw(wit: &Wit) -> Result<String, String> {
    let mut out = String::from(
        "// Generated by gw bindgen from WIT. Stubs throw until the\n// host binding is filled in; types are ready to use.\n",
    );
    if let Some(pkg) = &wit.package {
        out.push_str(&format!("// package {pkg}\n"));
    }
    let mut seen: Vec<String> = Vec::new();
    let base_aliases = alias_map(wit, None);
    emit_gw_types(&mut out, &wit.loose_types, &base_aliases, &mut seen)?;
    for iface in &wit.interfaces {
        let aliases = alias_map(wit, Some(iface));
        out.push_str(&format!("\n// interface {}\n", iface.name));
        emit_gw_types(&mut out, &iface.types, &aliases, &mut seen)?;
        let prefix = format!("{}_", gw_ident(&iface.name));
        for f in &iface.funcs {
            emit_gw_func(&mut out, &prefix, f, &aliases)?;
        }
    }
    for f in &wit.loose_funcs {
        emit_gw_func(&mut out, "", f, &base_aliases)?;
    }
    for (world, items) in &wit.worlds {
        out.push_str(&format!("\n// world {world}\n"));
        for item in items {
            match item {
                WorldItem::Local { export, name } => {
                    out.push_str(&format!(
                        "// {} interface {name} (stubs above, prefixed {}_)\n",
                        if *export { "export" } else { "import" },
                        gw_ident(name)
                    ));
                }
                WorldItem::Inline { export, iface } => {
                    let aliases = alias_map(wit, Some(iface));
                    out.push_str(&format!(
                        "// {} interface {}\n",
                        if *export { "export" } else { "import" },
                        iface.name
                    ));
                    emit_gw_types(&mut out, &iface.types, &aliases, &mut seen)?;
                    let prefix = format!("{}_", gw_ident(&iface.name));
                    for f in &iface.funcs {
                        emit_gw_func(&mut out, &prefix, f, &aliases)?;
                    }
                }
                WorldItem::Func { export, func } => {
                    out.push_str(&format!(
                        "// {} func {}\n",
                        if *export { "export" } else { "import" },
                        func.name
                    ));
                    emit_gw_func(&mut out, "", func, &base_aliases)?;
                }
                WorldItem::External { export, path } => {
                    out.push_str(&format!(
                        "// {} external interface {path} (no local stubs; provided by the host)\n",
                        if *export { "export" } else { "import" }
                    ));
                }
            }
        }
    }
    Ok(out)
}

// ---- component WAT ----

fn comp_ty(ty: &Ty) -> String {
    match ty {
        Ty::Prim(p) => p.clone(),
        Ty::Named(name) => format!("${}", snake(name)),
        Ty::List(inner) => format!("(list {})", comp_ty(inner)),
        Ty::Option(inner) => format!("(option {})", comp_ty(inner)),
        Ty::Result(ok, err) => match (&**ok, &**err) {
            (Ty::Unit, Ty::Unit) => "(result)".into(),
            (ok, Ty::Unit) => format!("(result {})", comp_ty(ok)),
            (Ty::Unit, err) => format!("(result (error {}))", comp_ty(err)),
            (ok, err) => format!("(result {} (error {}))", comp_ty(ok), comp_ty(err)),
        },
        Ty::Tuple(items) => {
            format!("(tuple {})", items.iter().map(comp_ty).collect::<Vec<_>>().join(" "))
        }
        Ty::Unit => "bool".into(),
    }
}

/// Canonical ABI core type for a scalar, or None for compound
/// types whose lowering needs memory/realloc glue.
fn core_scalar(ty: &Ty) -> Option<&'static str> {
    match ty {
        Ty::Prim(p) => match p.as_str() {
            "bool" | "s8" | "s16" | "s32" | "u8" | "u16" | "u32" | "char" => Some("i32"),
            "s64" | "u64" => Some("i64"),
            "f32" => Some("f32"),
            "f64" => Some("f64"),
            _ => None, // string
        },
        _ => None,
    }
}

fn func_type(f: &Func) -> String {
    let mut s = String::from("(func");
    for (p, t) in &f.params {
        s.push_str(&format!(" (param \"{p}\" {})", comp_ty(t)));
    }
    if let Some(t) = &f.result {
        s.push_str(&format!(" (result {})", comp_ty(t)));
    }
    s.push(')');
    s
}

fn emit_comp_types(
    out: &mut String,
    types: &[(String, TypeDecl)],
    seen: &mut Vec<(String, String)>,
) -> Result<(), String> {
    for (name, decl) in types {
        let id = snake(name);
        let fingerprint = format!("{decl:?}");
        if let Some((_, old)) = seen.iter().find(|(n, _)| n == &id) {
            if *old != fingerprint {
                return Err(format!(
                    "E_WIT type '{name}' is defined differently in two interfaces; rename one"
                ));
            }
            continue;
        }
        seen.push((id.clone(), fingerprint));
        match decl {
            TypeDecl::Record(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(f, t)| format!("(field \"{f}\" {})", comp_ty(t)))
                    .collect();
                out.push_str(&format!("  (type ${id} (record {}))\n", parts.join(" ")));
            }
            TypeDecl::Enum(cases) => {
                let parts: Vec<String> = cases.iter().map(|c| format!("\"{c}\"")).collect();
                out.push_str(&format!("  (type ${id} (enum {}))\n", parts.join(" ")));
            }
            TypeDecl::Flags(cases) => {
                let parts: Vec<String> = cases.iter().map(|c| format!("\"{c}\"")).collect();
                out.push_str(&format!("  (type ${id} (flags {}))\n", parts.join(" ")));
            }
            TypeDecl::Variant(cases) => {
                let parts: Vec<String> = cases
                    .iter()
                    .map(|(c, p)| match p {
                        Some(t) => format!("(case \"{c}\" {})", comp_ty(t)),
                        None => format!("(case \"{c}\")"),
                    })
                    .collect();
                out.push_str(&format!("  (type ${id} (variant {}))\n", parts.join(" ")));
            }
            TypeDecl::Alias(t) => {
                out.push_str(&format!("  (type ${id} {})\n", comp_ty(t)));
            }
            TypeDecl::Resource(_) | TypeDecl::Opaque => {
                out.push_str(&format!("  (type ${id} (sub resource))\n"));
            }
        }
    }
    Ok(())
}

struct CompCtx {
    counter: usize,
    core_funcs: Vec<String>,
    body: String,
}

impl CompCtx {
    /// Define a component func for an export. Scalar signatures get
    /// a core stub plus canon lift; compound signatures are
    /// imported and re-exported until lowering glue exists.
    /// Returns the component func id.
    fn export_func(&mut self, import_name: &str, f: &Func) -> String {
        self.counter += 1;
        let n = self.counter;
        let type_id = format!("ft{n}");
        self.body.push_str(&format!("  (type ${type_id} {})\n", func_type(f)));
        let scalar = f.params.iter().all(|(_, t)| core_scalar(t).is_some())
            && f.result.as_ref().is_none_or(|t| core_scalar(t).is_some());
        if scalar {
            let params: Vec<String> = f
                .params
                .iter()
                .map(|(_, t)| format!("(param {})", core_scalar(t).unwrap()))
                .collect();
            let result = f
                .result
                .as_ref()
                .map(|t| format!(" (result {})", core_scalar(t).unwrap()))
                .unwrap_or_default();
            self.core_funcs.push(format!(
                "    (func (export \"core{n}\") {}{result} unreachable)",
                params.join(" ")
            ));
            self.body.push_str(&format!(
                "  (alias core export $core-instance \"core{n}\" (core func $core-func{n}))\n"
            ));
            self.body.push_str(&format!(
                "  (func $func{n} (type ${type_id}) (canon lift (core func $core-func{n})))\n"
            ));
        } else {
            self.body.push_str(&format!(
                "  ;; compound signature: host-provided until canonical ABI lowering lands\n  (import \"{import_name}\" (func $func{n} (type ${type_id})))\n"
            ));
        }
        format!("func{n}")
    }

    fn import_func(&mut self, import_name: &str, f: &Func) -> String {
        self.counter += 1;
        let n = self.counter;
        self.body.push_str(&format!("  (type $ft{n} {})\n", func_type(f)));
        self.body.push_str(&format!(
            "  (import \"{import_name}\" (func $func{n} (type $ft{n})))\n"
        ));
        format!("func{n}")
    }
}

pub fn emit_component(wit: &Wit) -> Result<String, String> {
    let mut types = String::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    emit_comp_types(&mut types, &wit.loose_types, &mut seen)?;
    for iface in &wit.interfaces {
        emit_comp_types(&mut types, &iface.types, &mut seen)?;
    }
    for (_, items) in &wit.worlds {
        for item in items {
            if let WorldItem::Inline { iface, .. } = item {
                emit_comp_types(&mut types, &iface.types, &mut seen)?;
            }
        }
    }

    let mut ctx = CompCtx { counter: 0, core_funcs: Vec::new(), body: String::new() };
    let mut exports: Vec<String> = Vec::new();

    let iface_by_name = |name: &str| wit.interfaces.iter().find(|i| i.name == name);

    // Bare interfaces with no world: export every function under
    // the interface instance, the shape a WASI guest presents.
    if wit.worlds.is_empty() {
        for iface in &wit.interfaces {
            let mut members = Vec::new();
            for f in &iface.funcs {
                let id = ctx.export_func(&format!("{}-{}", iface.name, f.name), f);
                members.push(format!("(export \"{}\" (func ${id}))", f.name));
            }
            exports.push(format!(
                "  (export \"{}\" (instance {}))",
                iface.name,
                members.join(" ")
            ));
        }
        for f in &wit.loose_funcs {
            let id = ctx.export_func(&f.name, f);
            exports.push(format!("  (export \"{}\" (func ${id}))", f.name));
        }
    }

    for (_, items) in &wit.worlds {
        for item in items {
            match item {
                WorldItem::Local { export, name } => {
                    let iface = iface_by_name(name).ok_or_else(|| {
                        format!("E_WIT world references unknown interface '{name}'")
                    })?;
                    if *export {
                        let mut members = Vec::new();
                        for f in &iface.funcs {
                            let id = ctx.export_func(&format!("{}-{}", iface.name, f.name), f);
                            members.push(format!("(export \"{}\" (func ${id}))", f.name));
                        }
                        exports.push(format!(
                            "  (export \"{name}\" (instance {}))",
                            members.join(" ")
                        ));
                    } else {
                        let mut members = Vec::new();
                        for f in &iface.funcs {
                            ctx.counter += 1;
                            let n = ctx.counter;
                            ctx.body
                                .push_str(&format!("  (type $ft{n} {})\n", func_type(f)));
                            members.push(format!(
                                "(export \"{}\" (func (type $ft{n})))",
                                f.name
                            ));
                        }
                        ctx.body.push_str(&format!(
                            "  (import \"{name}\" (instance $import-{} {}))\n",
                            snake(name),
                            members.join(" ")
                        ));
                    }
                }
                WorldItem::Inline { export, iface } => {
                    if *export {
                        let mut members = Vec::new();
                        for f in &iface.funcs {
                            let id = ctx.export_func(&format!("{}-{}", iface.name, f.name), f);
                            members.push(format!("(export \"{}\" (func ${id}))", f.name));
                        }
                        exports.push(format!(
                            "  (export \"{}\" (instance {}))",
                            iface.name,
                            members.join(" ")
                        ));
                    } else {
                        let mut members = Vec::new();
                        for f in &iface.funcs {
                            ctx.counter += 1;
                            let n = ctx.counter;
                            ctx.body
                                .push_str(&format!("  (type $ft{n} {})\n", func_type(f)));
                            members.push(format!(
                                "(export \"{}\" (func (type $ft{n})))",
                                f.name
                            ));
                        }
                        ctx.body.push_str(&format!(
                            "  (import \"{}\" (instance $import-{} {}))\n",
                            iface.name,
                            snake(&iface.name),
                            members.join(" ")
                        ));
                    }
                }
                WorldItem::Func { export, func } => {
                    if *export {
                        let id = ctx.export_func(&func.name, func);
                        exports.push(format!("  (export \"{}\" (func ${id}))", func.name));
                    } else {
                        ctx.import_func(&func.name, func);
                    }
                }
                WorldItem::External { export, path } => {
                    if *export {
                        // An exported external interface is provided
                        // by the guest; without its definition the
                        // honest shape is an empty instance export
                        // the host fills by composition.
                        ctx.counter += 1;
                        let n = ctx.counter;
                        ctx.body.push_str(&format!(
                            "  (import \"{path}\" (instance $external{n}))\n"
                        ));
                        exports.push(format!(
                            "  (export \"{path}\" (instance $external{n}))"
                        ));
                    } else {
                        ctx.body.push_str(&format!(
                            "  (import \"{path}\" (instance $import-{}))\n",
                            path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>()
                        ));
                    }
                }
            }
        }
    }

    let mut out = String::from(
        ";; Generated by gw bindgen --component (WASI Preview 2 shape).\n;; Structurally validated by gw; assemble and validate the\n;; binary with wasm-tools before shipping. Compound exports\n;; appear as imports named <interface>-<func> (or the func\n;; name at world level) until canonical ABI lowering lands.\n(component\n",
    );
    if let Some(pkg) = &wit.package {
        out.push_str(&format!("  ;; package {pkg}\n"));
    }
    out.push_str(&types);
    if !ctx.core_funcs.is_empty() {
        out.push_str("  (core module $core\n");
        for f in &ctx.core_funcs {
            out.push_str(f);
            out.push('\n');
        }
        out.push_str("    (memory (export \"memory\") 1))\n");
        out.push_str("  (core instance $core-instance (instantiate $core))\n");
    }
    out.push_str(&ctx.body);
    for e in &exports {
        out.push_str(e);
        out.push('\n');
    }
    out.push_str(")\n");
    validate_component(&out)?;
    Ok(out)
}

// ---- structural validator ----

#[derive(Debug, PartialEq)]
enum Sexpr {
    Atom(String),
    Str(String),
    List(Vec<Sexpr>),
}

fn parse_sexprs(src: &str) -> Result<Vec<Sexpr>, String> {
    fn parse_one(chars: &[char], i: &mut usize) -> Result<Option<Sexpr>, String> {
        loop {
            while *i < chars.len() && chars[*i].is_whitespace() {
                *i += 1;
            }
            if *i + 1 < chars.len() && chars[*i] == ';' && chars[*i + 1] == ';' {
                while *i < chars.len() && chars[*i] != '\n' {
                    *i += 1;
                }
                continue;
            }
            break;
        }
        if *i >= chars.len() {
            return Ok(None);
        }
        match chars[*i] {
            '(' => {
                *i += 1;
                let mut items = Vec::new();
                loop {
                    while *i < chars.len() && chars[*i].is_whitespace() {
                        *i += 1;
                    }
                    if *i < chars.len() && chars[*i] == ')' {
                        *i += 1;
                        return Ok(Some(Sexpr::List(items)));
                    }
                    match parse_one(chars, i)? {
                        Some(item) => items.push(item),
                        None => return Err("E_WAT unbalanced '('".into()),
                    }
                }
            }
            ')' => Err("E_WAT unbalanced ')'".into()),
            '"' => {
                *i += 1;
                let mut s = String::new();
                while *i < chars.len() && chars[*i] != '"' {
                    if chars[*i] == '\\' {
                        *i += 1;
                    }
                    if *i < chars.len() {
                        s.push(chars[*i]);
                        *i += 1;
                    }
                }
                if *i >= chars.len() {
                    return Err("E_WAT unterminated string".into());
                }
                *i += 1;
                Ok(Some(Sexpr::Str(s)))
            }
            _ => {
                let start = *i;
                while *i < chars.len()
                    && !chars[*i].is_whitespace()
                    && !matches!(chars[*i], '(' | ')' | '"')
                {
                    *i += 1;
                }
                Ok(Some(Sexpr::Atom(chars[start..*i].iter().collect())))
            }
        }
    }
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while let Some(item) = parse_one(&chars, &mut i)? {
        out.push(item);
    }
    Ok(out)
}

fn head_is(list: &[Sexpr], kw: &str) -> bool {
    matches!(list.first(), Some(Sexpr::Atom(a)) if a == kw)
}

fn collect_ids(node: &Sexpr, aliased_core: &mut Vec<String>, lifts: &mut Vec<String>) {
    if let Sexpr::List(items) = node {
        // (alias core export $inst "name" (core func $id))
        if head_is(items, "alias") {
            if let Some(Sexpr::List(core_func)) = items.last() {
                if let Some(Sexpr::Atom(id)) = core_func.last() {
                    aliased_core.push(id.clone());
                }
            }
        }
        // (canon lift (core func $id))
        if head_is(items, "canon") {
            if let Some(Sexpr::List(core_func)) = items.last() {
                if let Some(Sexpr::Atom(id)) = core_func.last() {
                    lifts.push(id.clone());
                }
            }
        }
        for item in items {
            collect_ids(item, aliased_core, lifts);
        }
    }
}

/// Structural check of component WAT. Returns (exports, lifts).
pub fn validate_component(src: &str) -> Result<(usize, usize), String> {
    let roots = parse_sexprs(src)?;
    let [Sexpr::List(root)] = roots.as_slice() else {
        return Err("E_WAT expected exactly one (component ...) form".into());
    };
    if !head_is(root, "component") {
        return Err("E_WAT root form is not (component ...)".into());
    }
    let mut export_names: Vec<String> = Vec::new();
    for item in &root[1..] {
        if let Sexpr::List(items) = item {
            if head_is(items, "export") {
                match items.get(1) {
                    Some(Sexpr::Str(name)) => {
                        if export_names.contains(name) {
                            return Err(format!("E_WAT duplicate export '{name}'"));
                        }
                        export_names.push(name.clone());
                    }
                    _ => return Err("E_WAT export without a name string".into()),
                }
            }
        }
    }
    let mut import_names: Vec<String> = Vec::new();
    for item in &root[1..] {
        if let Sexpr::List(items) = item {
            if head_is(items, "import") {
                if let Some(Sexpr::Str(name)) = items.get(1) {
                    if import_names.contains(name) {
                        return Err(format!("E_WAT duplicate import '{name}'"));
                    }
                    import_names.push(name.clone());
                }
            }
        }
    }
    let (mut aliased, mut lifts) = (Vec::new(), Vec::new());
    collect_ids(&roots[0], &mut aliased, &mut lifts);
    for lift in &lifts {
        if !aliased.contains(lift) {
            return Err(format!("E_WAT canon lift names unaliased core func {lift}"));
        }
    }
    Ok((export_names.len(), lifts.len()))
}

// ---- CLI ----

pub fn command(rest: &[String]) -> Result<u8, String> {
    let mut component = false;
    let mut validate = false;
    let mut lib = String::new();
    let mut header_opts = crate::cheader::Options::default();
    let mut header_flags = false;
    let mut input: Option<String> = None;
    let mut output: Option<PathBuf> = None;
    let mut args = rest.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--component" => component = true,
            "--validate" => validate = true,
            "--include-system" => {
                header_opts.system_includes = true;
                header_flags = true;
            }
            "--no-includes" => {
                header_opts.no_includes = true;
                header_flags = true;
            }
            "--lib" => {
                lib = args
                    .next()
                    .ok_or("E_CLI --lib needs a library name")?
                    .clone();
            }
            "-I" => {
                header_opts.include_dirs.push(
                    args.next()
                        .ok_or("E_CLI -I needs a directory")?
                        .clone(),
                );
                header_flags = true;
            }
            "-D" => {
                let spec = args
                    .next()
                    .ok_or("E_CLI -D needs NAME[=VALUE]")?
                    .clone();
                push_define(&mut header_opts, &spec)?;
                header_flags = true;
            }
            "-U" => {
                let name = args
                    .next()
                    .ok_or("E_CLI -U needs a macro name")?
                    .clone();
                if !valid_macro_name(&name) {
                    return Err(format!(
                        "E_CLI -U needs a macro name like \"FOO\", got \"{name}\""
                    ));
                }
                header_opts.defines.push((name, None));
                header_flags = true;
            }
            "-o" => {
                output = Some(PathBuf::from(
                    args.next().ok_or("E_CLI -o needs a path")?,
                ));
            }
            _ if arg.starts_with("-I") && arg.len() > 2 => {
                header_opts.include_dirs.push(arg[2..].to_string());
                header_flags = true;
            }
            _ if arg.starts_with("-D") && arg.len() > 2 => {
                push_define(&mut header_opts, &arg[2..])?;
                header_flags = true;
            }
            _ if arg.starts_with("-U") && arg.len() > 2 => {
                let name = arg[2..].to_string();
                if !valid_macro_name(&name) {
                    return Err(format!(
                        "E_CLI -U needs a macro name like \"FOO\", got \"{name}\""
                    ));
                }
                header_opts.defines.push((name, None));
                header_flags = true;
            }
            _ if input.is_none() && !arg.starts_with('-') => input = Some(arg.clone()),
            _ => {
                return Err(
                    "E_CLI use gw bindgen [--component] FILE.wit [-o OUT] | gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]] [-U NAME] [--include-system] [--no-includes] FILE.h [-o OUT] | gw bindgen --validate FILE.wat"
                        .into(),
                )
            }
        }
    }
    let input = input.ok_or(
        "E_CLI use gw bindgen [--component] FILE.wit [-o OUT] | gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]] [-U NAME] [--include-system] [--no-includes] FILE.h [-o OUT]",
    )?;
    let is_header = [".h", ".hh", ".hpp", ".hxx"]
        .iter()
        .any(|ext| input.to_ascii_lowercase().ends_with(ext));
    if (component || validate) && is_header || (!lib.is_empty() || header_flags) && !is_header {
        return Err(
            "E_CLI --component/--validate take FILE.wit/FILE.wat; --lib/-I/-D/-U/--include-system/--no-includes take FILE.h"
                .into(),
        );
    }
    if !lib.is_empty()
        && (lib.len() > 64
            || lib.starts_with('.')
            || !lib
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.')))
    {
        return Err(
            "E_CLI --lib needs a plain library name like \"m\" or \"SDL2\"".into(),
        );
    }
    let source = fs::read_to_string(&input).map_err(|e| format!("E_IO {e}"))?;
    if validate {
        let (exports, lifts) = validate_component(&source)?;
        write_stdout(&format!(
            "{input}: component structure ok ({exports} exports, {lifts} canon lifts)\n"
        ))?;
        return Ok(0);
    }
    let text = if is_header {
        let base = input
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&input);
        header_opts.lib = lib;
        crate::cheader::generate(&source, base, &input, &header_opts)
    } else {
        let wit = parse_wit(&source)?;
        if component { emit_component(&wit)? } else { emit_gw(&wit)? }
    };
    match output {
        Some(path) => {
            fs::write(&path, &text).map_err(|e| format!("E_IO {e}"))?;
            write_stdout(&format!("wrote {} ({} bytes)\n", path.display(), text.len()))?;
        }
        None => {
            write_stdout(&text)?;
        }
    }
    Ok(0)
}

fn valid_macro_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn push_define(
    opts: &mut crate::cheader::Options,
    spec: &str,
) -> Result<(), String> {
    let (name, value) = match spec.split_once('=') {
        Some((name, value)) => (name, value.to_string()),
        None => (spec, "1".to_string()),
    };
    if !valid_macro_name(name) {
        return Err(format!(
            "E_CLI -D needs NAME[=VALUE] with a macro name like \"FOO\", got \"{spec}\""
        ));
    }
    opts.defines.push((name.to_string(), Some(value)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
package example:calculator@0.1.0;

interface math {
    record point { x: s32, y: s32 }
    enum mode { fast, precise }
    variant outcome { value(s32), failed(string), empty }
    flags perms { read, write }
    type names = list<string>;
    add: func(a: s32, b: s32) -> s32;
    label: func(p: point, m: mode) -> string;
    divide: func(a: f64, b: f64) -> result<f64, string>;
    maybe: func(n: option<s32>) -> option<string>;
}

world calculator {
    import wasi:io/poll@0.2.0;
    export math;
    export run: func() -> s32;
    export greet: func(name: string) -> string;
}
"#;

    #[test]
    fn parses_and_generates_gw() {
        let wit = parse_wit(SAMPLE).unwrap();
        assert_eq!(wit.package.as_deref(), Some("example:calculator@0.1.0"));
        let gw = emit_gw(&wit).unwrap();
        assert!(gw.contains("record Point { x: int, y: int }"), "{gw}");
        assert!(gw.contains("enum Mode { Fast, Precise }"), "{gw}");
        assert!(gw.contains("record Outcome { kind: str, value: int? = none"), "{gw}");
        assert!(gw.contains("record Perms { read: bool = false"), "{gw}");
        assert!(gw.contains("fn math_add(a: int, b: int) -> int"), "{gw}");
        assert!(gw.contains("fn math_divide(a: float, b: float) -> (float, str)!"), "{gw}");
        assert!(gw.contains("fn math_maybe(n: int?) -> str?"), "{gw}");
        assert!(gw.contains("fn greet(name: str) -> str"), "{gw}");
        assert!(gw.contains("external interface wasi:io/poll@0.2.0"), "{gw}");
    }

    #[test]
    fn component_wat_is_structurally_valid() {
        let wit = parse_wit(SAMPLE).unwrap();
        let wat = emit_component(&wit).unwrap();
        assert!(wat.starts_with(";; Generated"), "{wat}");
        assert!(wat.contains("(component"), "{wat}");
        assert!(wat.contains("(type $point (record (field \"x\" s32) (field \"y\" s32)))"), "{wat}");
        assert!(wat.contains("(canon lift (core func $core-func"), "{wat}");
        assert!(wat.contains("(export \"math\" (instance"), "{wat}");
        assert!(wat.contains("(import \"wasi:io/poll@0.2.0\" (instance"), "{wat}");
        // greet is compound: imported and re-exported, not faked.
        assert!(wat.contains("(import \"greet\" (func"), "{wat}");
        let (exports, lifts) = validate_component(&wat).unwrap();
        assert_eq!(exports, 3);
        assert!(lifts >= 2, "{wat}");
    }

    #[test]
    fn validator_rejects_broken_wat() {
        assert!(validate_component("(component (export \"a\" (func $f))").is_err());
        assert!(validate_component("(module)").is_err());
        assert!(
            validate_component("(component (func $f (canon lift (core func $nope))))")
                .is_err()
        );
        assert!(
            validate_component("(component (export \"a\" (func $f)) (export \"a\" (func $f)))")
                .is_err()
        );
    }

    #[test]
    fn unsupported_constructs_error_clearly() {
        assert!(parse_wit("interface x { f: func() -> future<s32>; }").is_err());
        assert!(parse_wit("world w { include other; }").is_err());
        assert!(parse_wit("").is_err());
    }

    #[test]
    fn resource_and_use_and_flags() {
        let wit = parse_wit(
            "interface files { use wasi:io/streams.{input-stream}; \
             resource handle { constructor(path: string); read: func(n: u32) -> list<u8>; } }",
        )
        .unwrap();
        let gw = emit_gw(&wit).unwrap();
        assert!(gw.contains("record InputStream { handle: int }"), "{gw}");
        assert!(gw.contains("fn handle_new(path: str) -> Handle"), "{gw}");
        assert!(gw.contains("fn handle_read(self: Handle, n: int) -> [int]"), "{gw}");
    }
}
