//! C header bindgen: `gw bindgen [--lib NAME] [-I DIR]
//! [-D NAME[=VALUE]] [-U NAME] [--include-system]
//! [--no-includes] FILE.h` turns a practical subset of a C
//! header into Gwejh Code `extern` declarations, records,
//! and constants, targeting the LP64 (Linux x86-64/aarch64)
//! ABI the FFI already assumes.
//!
//! Stage 2 preprocessing is a real (bounded) preprocessor:
//! `#include "..."` resolves relative to the including file
//! then the `-I` dirs, `#include <...>` via the `-I` dirs
//! plus, with `--include-system`, the usual system dirs
//! (compiler-internal, /usr/local/include, multiarch,
//! /usr/include); `#pragma once`, include guards, and
//! `#if`/`#ifdef`/`#elif` conditionals evaluate with LP64
//! Linux predefined macros (`__STDC__`, `__LP64__`,
//! `__x86_64__`, `__linux__`, ...) adjusted by `-D`/`-U`;
//! object-like and function-like macros expand in
//! declarations and constant expressions (stringify and
//! token paste included, recursion blue-painted, expansion
//! capped). Externs from system includes carry no `--lib`
//! tag; everything else does.
//!
//! Supported subset: function prototypes (including varargs
//! and function-pointer parameters), typedefs (scalar,
//! pointer, array, struct/enum/union, and function-pointer
//! aliases), enums (values become `const`s, fixed underlying
//! types and wide enumerators sized), `#define` constants
//! (integer expressions with casts, `sizeof`/`alignof`,
//! comparisons and ternary, float/string/char literals),
//! and struct/union definitions with a computed LP64 layout
//! (field offsets, bitfields, arrays, flexible members,
//! nested and anonymous members, `packed`/`aligned`
//! attributes and `#pragma pack`). A struct whose fields
//! all occupy exact 8-byte Gwejh slots (8-byte integers,
//! `double`, pointers, `const char *`, nested exact
//! records) becomes a `record` usable by value; any other
//! sized struct/union gets `// layout:` text, `NAME_SIZE` /
//! `NAME_ALIGN` / `NAME_field_OFFSET` consts, and
//! `NAME_field` / `NAME_set_field` accessors over `ptr`
//! (scalar and bitfield fields; f32/long-double/complex
//! fields keep their offset const and a skipped-accessor
//! comment). Comments, `extern "C"` blocks, attributes, and
//! calling-convention / export macros are skipped over,
//! except layout attributes and `__asm__` symbol labels,
//! which are honoured or reported.
//!
//! Anything outside the subset -- variables, function
//! definitions, `static`/`inline` functions, C `float`
//! (f32) by value, unions and inexact structs by value,
//! unknown types by value, K&R `()` prototypes, missing
//! includes -- is emitted as a `// skipped:` comment naming
//! the reason, never a guess. The generated file is
//! ordinary `.gw`, so `gw check --lib` proves it. The ABI
//! mapping is the one the FFI already has: `int` parameter
//! = C `long long`, `int` return = C `int`, `float` = C
//! `double`, `bool` = C `int`, `str` = `const char *`,
//! `ptr` = `void *`. Returns wider than C `int` (or
//! unsigned) carry a `// note:` line, because the value is
//! narrowed / read as signed.
//!
//! `selfhost/tools/bindgen-header.gw` mirrors this file so
//! `gwc bindgen FILE.h` produces byte-identical output.

use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
struct Tok {
    kind: &'static str, // "id" | "num" | "str" | "chr" | "pun"
    text: String,
}

fn is_pun(t: &Tok, text: &str) -> bool {
    t.kind == "pun" && t.text == text
}

fn tok(kind: &'static str, text: &str) -> Tok {
    Tok { kind, text: text.to_string() }
}

#[derive(Clone, Debug)]
struct Decl {
    toks: Vec<Tok>,
    definition: bool,
    /// True when externs from this declaration take --lib
    /// (root file and non-system includes).
    lib_ok: bool,
    /// Include display name as written, "" for the root file.
    origin: String,
    /// #pragma pack cap in force (0 = none).
    pack: i64,
    /// A ready-made comment line (skipped include, #error);
    /// toks is empty then.
    marker: String,
    /// Start token index in the flattened stream.
    start: usize,
}

impl Decl {
    fn plain(toks: Vec<Tok>, definition: bool) -> Decl {
        Decl {
            toks,
            definition,
            lib_ok: true,
            origin: String::new(),
            pack: 0,
            marker: String::new(),
            start: 0,
        }
    }
}

/// A resolved C type as a code string: `void`, `int`, `float`,
/// `bool`, `str`, `ptr`, `record:Name`, `fn(T,...)->R`,
/// `unknown:Name`, `opaque:Name`, `union:Name`, `array`, or
/// `bad:reason`. `note` is a return-narrowing note kind
/// (`narrow:<c type>` / `unsigned:<c type>` / ""), `is_char`
/// a plain C `char`.
/// `size`/`align` are the LP64 byte size/alignment (-1 when
/// unknown), `sign` is "s"/"u"/"" for integer kinds.
#[derive(Clone, Debug)]
struct Res {
    code: String,
    note: String,
    is_char: bool,
    size: i64,
    align: i64,
    sign: String,
}

fn res(code: &str) -> Res {
    Res {
        code: code.to_string(),
        note: String::new(),
        is_char: false,
        size: -1,
        align: -1,
        sign: String::new(),
    }
}

/// An integer-kind Res with LP64 size/alignment/sign.
fn res_int(size: i64, sign: &str, note: &str) -> Res {
    Res {
        note: note.to_string(),
        size,
        align: size,
        sign: sign.to_string(),
        ..res("int")
    }
}

fn bad(reason: &str) -> Res {
    res(&format!("bad:{reason}"))
}

/// One laid-out field of a struct/union.
#[derive(Clone, Debug)]
struct FieldInfo {
    name: String,
    gw_name: String,
    offset: i64,
    size: i64,
    /// "int" | "bool" | "double" | "float" | "ptr" | "str" |
    /// "fn" | "record" | "union" | "array" | "flex" | "other"
    kind: String,
    sign: String,
    /// Bit offset within the byte at `offset`, -1 when the
    /// field is not a bitfield; `bit_width` its width.
    bit_off: i64,
    bit_width: i64,
    /// Nested record/union gw name for kind record/union.
    nested: String,
}

#[derive(Clone, Debug)]
struct RecDef {
    gw_name: String,
    /// C tag or typedef alias that named it.
    c_name: String,
    /// "struct" | "union"
    kind: String,
    /// Field declaration segments (tokens between `;`s).
    fields: Vec<Vec<Tok>>,
    /// "pending" | "exact" | "sized" | "opaque"
    state: String,
    field_text: String,
    reason: String,
    size: i64,
    align: i64,
    infos: Vec<FieldInfo>,
    /// #pragma pack cap from the declaration (0 = none).
    pack: i64,
    /// packed attribute cap (0 = none, else max alignment).
    attr_packed: i64,
    /// aligned attribute / _Alignas value (0 = none).
    attr_aligned: i64,
}

#[derive(Default)]
struct Gen {
    /// Typedef name -> resolved type.
    aliases: HashMap<String, Res>,
    /// Struct/enum tag or typedef name -> type code
    /// (`record:Name`, `pending:Name`, `opaque:Name`,
    /// `union:Name`, `int` for enums).
    tags: HashMap<String, String>,
    records: Vec<RecDef>,
    record_names: HashSet<String>,
    /// Emitted constants in order: (C name, gw literal).
    consts: Vec<(String, String)>,
    const_vals: HashMap<String, i64>,
    const_names: HashSet<String>,
    /// Rendered extern lines and skipped comments, in order,
    /// each with its include origin ("" = root file).
    items: Vec<(String, String)>,
    extern_names: HashSet<String>,
    lib: String,
    /// Enum tag/alias -> (size, sign) once the body or a
    /// fixed underlying type is known.
    enum_info: HashMap<String, (i64, String)>,
    /// Origin/lib/pack of the declaration being handled.
    cur_origin: String,
    cur_lib_ok: bool,
    cur_pack: i64,
}

// ---- name rules ----

const KEYWORDS: &[&str] = &[
    "fn", "let", "const", "extern", "if", "else", "while", "for", "in", "return", "true",
    "false", "import", "break", "continue", "match", "case", "record", "enum", "async",
    "needs", "void", "int", "float", "bool", "str", "bytes", "ptr", "main",
];

/// Names the checker reserves for builtins (mirrors check.rs);
/// a generated const/record/parameter with one of these names
/// is renamed with a trailing `_`. Externs may shadow the
/// math subset, as in check.rs.
fn is_builtin(name: &str) -> bool {
    matches!(
        name,
        "print" | "len" | "sum" | "min" | "max" | "cumsum" | "range" | "str" | "int"
            | "float" | "bytes" | "hex" | "unhex" | "slice" | "append" | "args" | "input"
            | "env" | "exit" | "now" | "sleep_ms" | "yield_now" | "read_file" | "write_file"
            | "append_file" | "read_bytes" | "write_bytes" | "exists" | "rand_bytes"
            | "sha256" | "sha512" | "hmac_sha256" | "hkdf_sha256" | "aes_gcm_encrypt"
            | "aes_gcm_decrypt" | "aes_cbc_encrypt" | "aes_cbc_decrypt" | "x25519_secret"
            | "x25519_public" | "x25519_shared" | "tcp_connect" | "tcp_listen"
            | "tcp_accept" | "tcp_send" | "tcp_recv" | "tcp_close" | "contains"
            | "starts_with" | "ends_with" | "index_of" | "substr" | "map_has" | "map_get"
            | "map_keys" | "map_values" | "map_del" | "aes_gcm_decrypt_try"
            | "aes_cbc_decrypt_try" | "chmod_file" | "rename_file" | "delete_file"
            | "file_mode" | "make_dir" | "write_file_atomic" | "write_bytes_atomic"
            | "now_ms" | "tcp_connect_timeout" | "tcp_poll" | "fd_poll" | "fd_poll_write"
            | "tcp_recv_timeout" | "tcp_send_nb" | "tcp_set_nonblocking" | "tcp_port"
            | "tcp_reactor_new" | "tcp_reactor_add" | "tcp_reactor_mod" | "tcp_reactor_del"
            | "tcp_reactor_wait" | "tcp_reactor_close" | "tcp_recv_nb" | "zlib_compress"
            | "zlib_decompress" | "gzip_compress" | "gzip_decompress" | "arena_mark"
            | "arena_reset" | "arena_used" | "gc_collect" | "gc_stats"
            | "gc_set_threshold" | "https_request" | "ptr_null" | "ptr_alloc" | "ptr_free"
            | "ptr_from_int" | "ptr_to_int" | "ptr_read_int" | "ptr_write_int"
            | "ptr_read_byte" | "ptr_write_byte" | "ptr_read_ptr" | "ptr_write_ptr"
            | "ptr_read_float" | "ptr_write_float" | "str_ptr" | "ptr_str" | "ptr_is_null"
            | "chr" | "ord" | "term_raw" | "read_key" | "write_str" | "regex_match"
            | "regex_find" | "regex_find_all" | "regex_replace" | "regex_split"
            | "regex_valid" | "split" | "join" | "trim" | "trim_start" | "trim_end"
            | "lower" | "upper" | "replace" | "repeat" | "pad_start" | "pad_end" | "sort"
            | "reverse" | "array_contains" | "array_index" | "unique" | "concat"
            | "first_opt" | "last_opt" | "get_or" | "map_clear" | "map_merge" | "floor"
            | "ceil" | "round" | "trunc" | "sqrt" | "pow" | "abs" | "sign" | "clamp"
            | "log" | "exp" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2"
            | "pi" | "e" | "rand_int" | "rand_float" | "choice" | "shuffle" | "wall_ms"
            | "format_wib" | "format_utc7" | "date_parts" | "parse_date" | "json_valid"
            | "json_get_str" | "json_get_int" | "json_get_float" | "json_get_bool"
            | "json_keys" | "json_len" | "json_stringify" | "json_escape" | "base64_encode"
            | "base64_decode" | "url_encode" | "url_decode" | "crc32" | "sha1" | "md5"
            | "path_join" | "path_basename" | "path_dirname" | "path_extname" | "list_dir"
            | "is_dir" | "is_file" | "file_size" | "copy_file" | "cwd" | "home_dir"
            | "temp_dir" | "env_get" | "env_has" | "env_set" | "run_cmd" | "run_cmd_input"
            | "assert" | "assert_eq" | "format" | "bool" | "type_name" | "is_none"
            | "unwrap_or" | "json_parse" | "json_null" | "json_bool" | "json_int"
            | "json_float" | "json_str" | "json_array" | "json_object" | "json_push"
            | "json_set" | "json_kind" | "json_get" | "json_at" | "json_as_str_or"
            | "json_as_int_or" | "json_as_float_or" | "json_as_bool_or" | "log10"
            | "hypot" | "is_nan" | "is_inf" | "is_finite" | "gcd" | "count_substr"
            | "split_ws" | "parse_int_try" | "parse_float_try" | "path_stem" | "path_clean"
            | "path_is_absolute" | "path_is_within" | "test_new" | "test_check" | "test_done"
            | "duration_str" | "epoch_from_parts" | "iso8601" | "spawn" | "channel"
            | "select_recv"
    )
}

fn extern_may_shadow(name: &str) -> bool {
    matches!(
        name,
        "sqrt" | "pow" | "floor" | "ceil" | "round" | "trunc" | "log" | "exp" | "sin"
            | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "abs"
    )
}

/// A name usable as a generated const/record/parameter:
/// `$` becomes `_`, keywords and builtins gain a trailing `_`.
fn gw_ident(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c == '$' { '_' } else { c }).collect();
    if KEYWORDS.contains(&out.as_str()) || is_builtin(&out) {
        out.push('_');
    }
    out
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '$'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

// ---- preprocessing: comments, directives, tokenizer ----

/// Remove // and /* */ comments, respecting string and char
/// literals. Newlines inside block comments are kept so line
/// based directive handling still works.
fn strip_comments(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            out.push(c);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                } else if chars[i] == c {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.push(' ');
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            out.push(' ');
            while i < chars.len() {
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    i += 2;
                    break;
                }
                if chars[i] == '\n' {
                    out.push('\n');
                }
                i += 1;
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

enum Directive {
    Define(String, Vec<Tok>, String),
    Undef(String),
}

/// Bindgen options from the CLI.
#[derive(Default, Clone)]
pub struct Options {
    pub lib: String,
    pub include_dirs: Vec<String>,
    /// `-D`/`-U` operations in argv order: (name, value);
    /// value None is `-U`.
    pub defines: Vec<(String, Option<String>)>,
    pub system_includes: bool,
    pub no_includes: bool,
}

#[derive(Clone)]
struct Macro {
    /// None = object-like; Some(params) = function-like.
    /// A trailing "..." param marks a variadic macro; a
    /// named variadic `args...` keeps the name in params
    /// and sets `variadic`.
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<Tok>,
}

/// The flattened translation unit: directives and
/// declarations in source order across all followed
/// includes, macros already expanded.
struct Flat {
    directives: Vec<Directive>,
    decls: Vec<Decl>,
}

struct Flattener {
    macros: HashMap<String, Macro>,
    directives: Vec<Directive>,
    toks: Vec<Tok>,
    tok_lib: Vec<bool>,
    tok_origin: Vec<String>,
    tok_pack: Vec<i64>,
    markers: Vec<(usize, Decl)>,
    once: HashSet<String>,
    pack: i64,
    pack_stack: Vec<i64>,
    budget: i64,
    budget_hit: bool,
    opts: Options,
    system_dirs: Vec<String>,
}

fn join_path(dir: &str, name: &str) -> String {
    if name.starts_with('/') || dir.is_empty() {
        name.to_string()
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn dir_of(path: &str) -> String {
    match path.rfind('/') {
        Some(at) => path[..at].to_string(),
        None => String::new(),
    }
}

/// Lexical path normalization for include-cycle / pragma
/// once keys: collapse `.`, `..`, and duplicate slashes
/// without touching the filesystem (both compilers agree).
fn normalize_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push(part);
                }
            }
            _ => parts.push(part),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// System include dirs in cc search order, discovered the
/// same way in both compilers: compiler-internal dirs under
/// /usr/lib/gcc/<triple>/<version>/include (newest version
/// first), then the fixed dirs.
fn system_include_dirs() -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    for triple in ["x86_64-linux-gnu", "aarch64-linux-gnu"] {
        let base = format!("/usr/lib/gcc/{triple}");
        let mut versions: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                versions.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        versions.sort();
        versions.reverse();
        for version in versions {
            let dir = format!("{base}/{version}/include");
            if std::path::Path::new(&dir).is_dir() {
                dirs.push(dir);
            }
        }
    }
    for dir in [
        "/usr/local/include",
        "/usr/include/x86_64-linux-gnu",
        "/usr/include/aarch64-linux-gnu",
        "/usr/include",
    ] {
        dirs.push(dir.to_string());
    }
    dirs
}

impl Flattener {
    fn marker(&mut self, text: String, origin: &str) {
        let mut decl = Decl::plain(Vec::new(), false);
        decl.origin = origin.to_string();
        decl.marker = text;
        self.markers.push((self.toks.len(), decl));
    }

    fn expand(&mut self, toks: &[Tok]) -> Vec<Tok> {
        let mut out = Vec::new();
        self.expand_into(toks, &[], &mut out);
        out
    }

    fn expand_into(&mut self, toks: &[Tok], disabled: &[String], out: &mut Vec<Tok>) {
        let mut i = 0;
        while i < toks.len() {
            let t = &toks[i];
            if self.budget <= 0 {
                if !self.budget_hit {
                    self.budget_hit = true;
                    let at = self.toks.len() + out.len();
                    let mut decl = Decl::plain(Vec::new(), false);
                    decl.marker =
                        "// skipped: macro expansion limit reached; later macros left unexpanded"
                            .to_string();
                    self.markers.push((at, decl));
                }
                out.push(t.clone());
                i += 1;
                continue;
            }
            if t.kind == "id"
                && !disabled.iter().any(|d| d == &t.text)
                && self.macros.contains_key(&t.text)
            {
                let mac = self.macros[&t.text].clone();
                let mut next_disabled: Vec<String> = disabled.to_vec();
                next_disabled.push(t.text.clone());
                match &mac.params {
                    None => {
                        self.budget -= mac.body.len() as i64;
                        let body = mac.body.clone();
                        self.expand_into(&body, &next_disabled, out);
                        i += 1;
                        continue;
                    }
                    Some(params) => {
                        if i + 1 < toks.len() && is_pun(&toks[i + 1], "(") {
                            if let Some((args, after)) = parse_macro_args(toks, i + 1) {
                                if let Some(sub) =
                                    substitute_macro(&mac, params, &args, self, disabled)
                                {
                                    self.budget -= sub.len() as i64;
                                    self.expand_into(&sub, &next_disabled, out);
                                    i = after;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
            out.push(t.clone());
            i += 1;
        }
    }

    /// Evaluate a #if expression: `defined` first, then macro
    /// expansion, remaining identifiers are 0 (C rules).
    fn eval_pp(&mut self, toks: &[Tok], dir: &str) -> i64 {
        let mut stage: Vec<Tok> = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            let t = &toks[i];
            if t.kind == "id" && (t.text == "defined" || t.text == "__has_include") {
                let is_defined = t.text == "defined";
                let mut name = String::new();
                let mut after = i + 1;
                if after < toks.len() && is_pun(&toks[after], "(") {
                    let close = skip_balanced(toks, after, "(", ")");
                    let inner = &toks[after + 1..close.saturating_sub(1)];
                    if is_defined {
                        if inner.len() == 1 && inner[0].kind == "id" {
                            name = inner[0].text.clone();
                        }
                    } else {
                        name = include_name_of(inner);
                    }
                    after = close;
                } else if is_defined && after < toks.len() && toks[after].kind == "id" {
                    name = toks[after].text.clone();
                    after += 1;
                }
                if !name.is_empty() {
                    let value = if is_defined {
                        self.macros.contains_key(&name)
                    } else {
                        self.resolve_include(&name, true, dir).is_some()
                            || self.resolve_include(&name, false, dir).is_some()
                    };
                    stage.push(tok("num", if value { "1" } else { "0" }));
                    i = after;
                    continue;
                }
            }
            if t.kind == "id"
                && matches!(
                    t.text.as_str(),
                    "__has_include_next" | "__has_builtin" | "__has_attribute"
                        | "__has_feature" | "__has_extension" | "__has_warning"
                )
            {
                // Unsupported feature probes read as 0.
                let mut after = i + 1;
                if after < toks.len() && is_pun(&toks[after], "(") {
                    after = skip_balanced(toks, after, "(", ")");
                }
                stage.push(tok("num", "0"));
                i = after;
                continue;
            }
            stage.push(t.clone());
            i += 1;
        }
        let expanded = self.expand(&stage);
        let zeroed: Vec<Tok> = expanded
            .into_iter()
            .map(|t| if t.kind == "id" { tok("num", "0") } else { t })
            .collect();
        eval_int_expr(&zeroed, &HashMap::new(), None).unwrap_or(0)
    }

    /// Candidate paths for an include, in search order, each
    /// with whether its externs take --lib.
    fn include_candidates(
        &self,
        name: &str,
        quoted: bool,
        dir: &str,
    ) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        if name.starts_with('/') {
            let system = self
                .system_dirs
                .iter()
                .any(|d| name.starts_with(&format!("{d}/")));
            out.push((name.to_string(), !system));
            return out;
        }
        if quoted {
            out.push((join_path(dir, name), true));
        }
        for inc in &self.opts.include_dirs {
            out.push((join_path(inc, name), true));
        }
        if !quoted && self.opts.system_includes {
            for sys in &self.system_dirs {
                out.push((join_path(sys, name), false));
            }
        }
        out
    }

    fn resolve_include(
        &self,
        name: &str,
        quoted: bool,
        dir: &str,
    ) -> Option<(String, bool)> {
        for (path, lib_ok) in self.include_candidates(name, quoted, dir) {
            if std::path::Path::new(&path).is_file() {
                return Some((path, lib_ok));
            }
        }
        None
    }

    fn handle_include(
        &mut self,
        rest: &str,
        dir: &str,
        origin: &str,
        depth: usize,
        next: bool,
    ) {
        let rest = rest.trim();
        let (name, quoted) = if let Some(after) = rest.strip_prefix('"') {
            match after.find('"') {
                Some(end) => (after[..end].to_string(), true),
                None => (String::new(), true),
            }
        } else if let Some(after) = rest.strip_prefix('<') {
            match after.find('>') {
                Some(end) => (after[..end].to_string(), false),
                None => (String::new(), false),
            }
        } else {
            // Macro include: expand, then read the name.
            let expanded = self.expand(&tokenize(rest));
            if expanded.len() == 1 && expanded[0].kind == "str" {
                (expanded[0].text.clone(), true)
            } else if expanded.len() >= 2
                && is_pun(&expanded[0], "<")
                && is_pun(&expanded[expanded.len() - 1], ">")
            {
                let inner: String = expanded[1..expanded.len() - 1]
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect();
                (inner, false)
            } else {
                self.marker(
                    format!(
                        "// skipped: #include with unresolvable name: {}",
                        snippet(&tokenize(rest))
                    ),
                    origin,
                );
                return;
            }
        };
        if name.is_empty() {
            self.marker(
                format!("// skipped: #include with unresolvable name: {rest}"),
                origin,
            );
            return;
        }
        let shown = if quoted {
            format!("\"{name}\"")
        } else {
            format!("<{name}>")
        };
        if self.opts.no_includes {
            self.marker(
                format!("// skipped: #include {shown} not followed (--no-includes)"),
                origin,
            );
            return;
        }
        if depth >= 64 {
            self.marker(
                format!("// skipped: #include {shown} past the include depth limit"),
                origin,
            );
            return;
        }
        // #include_next searches like <...> but skips the
        // directory of the current file.
        let found = if next {
            self.include_candidates(&name, false, dir)
                .into_iter()
                .find(|(path, _)| {
                    dir_of(path) != dir && std::path::Path::new(path).is_file()
                })
        } else {
            self.resolve_include(&name, quoted, dir)
        };
        let Some((path, lib_ok)) = found else {
            self.marker(format!("// skipped: #include {shown} not found"), origin);
            return;
        };
        let key = normalize_path(&path);
        if self.once.contains(&key) {
            self.marker(
                format!("// ---- include {shown} skipped by #pragma once ----"),
                origin,
            );
            return;
        }
        let source = match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    self.marker(
                        format!("// skipped: #include {shown} not readable (invalid UTF-8)"),
                        origin,
                    );
                    return;
                }
            },
            Err(_) => {
                self.marker(
                    format!("// skipped: #include {shown} not readable"),
                    origin,
                );
                return;
            }
        };
        self.process_file(&source, &path, &name, lib_ok, depth + 1);
    }

    fn flush_body(&mut self, chunk: &str, origin: &str, lib_ok: bool) {
        if chunk.trim().is_empty() {
            return;
        }
        let expanded = self.expand(&tokenize(chunk));
        let cleaned = clean_tokens(&expanded);
        for t in cleaned {
            self.toks.push(t);
            self.tok_lib.push(lib_ok);
            self.tok_origin.push(origin.to_string());
            self.tok_pack.push(self.pack);
        }
    }

    /// Process one file: conditionals, defines, includes,
    /// and body token chunks in order. `origin` is the
    /// include display name ("" for the root file).
    fn process_file(
        &mut self,
        source: &str,
        path: &str,
        origin: &str,
        lib_ok: bool,
        depth: usize,
    ) {
        let dir = dir_of(path);
        let key = normalize_path(path);
        let joined = source.replace("\\\r\n", "").replace("\\\n", "");
        let clean = strip_comments(&joined);
        // Conditional stack frames:
        // (parent_active, branch_taken, active, seen_else)
        let mut cond: Vec<(bool, bool, bool, bool)> = Vec::new();
        let active = |cond: &Vec<(bool, bool, bool, bool)>| {
            cond.last().map(|f| f.2).unwrap_or(true)
        };
        let mut chunk = String::new();
        for line in clean.lines() {
            let trimmed = line.trim_start();
            let Some(rest) = trimmed.strip_prefix('#') else {
                if active(&cond) {
                    chunk.push_str(line);
                    chunk.push('\n');
                }
                continue;
            };
            let rest = rest.trim_start();
            let word_len = rest
                .chars()
                .take_while(|&c| is_ident_char(c))
                .map(|c| c.len_utf8())
                .sum::<usize>();
            let word = &rest[..word_len];
            let after = rest[word_len..].trim_start();
            match word {
                "if" | "ifdef" | "ifndef" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    let parent = active(&cond);
                    let value = parent
                        && match word {
                            "ifdef" => {
                                let name: String = after
                                    .chars()
                                    .take_while(|&c| is_ident_char(c))
                                    .collect();
                                self.macros.contains_key(&name)
                            }
                            "ifndef" => {
                                let name: String = after
                                    .chars()
                                    .take_while(|&c| is_ident_char(c))
                                    .collect();
                                !self.macros.contains_key(&name)
                            }
                            _ => self.eval_pp(&tokenize(after), &dir) != 0,
                        };
                    cond.push((parent, value, value, false));
                }
                "elif" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    if let Some(frame) = cond.last_mut() {
                        if frame.3 || frame.1 || !frame.0 {
                            frame.2 = false;
                        } else {
                            let value = self.eval_pp(&tokenize(after), &dir) != 0;
                            frame.2 = value;
                            frame.1 = value;
                        }
                    }
                }
                "else" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    if let Some(frame) = cond.last_mut() {
                        frame.2 = frame.0 && !frame.1;
                        frame.1 = true;
                        frame.3 = true;
                    }
                }
                "endif" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    cond.pop();
                }
                _ if !active(&cond) => {}
                "define" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    self.handle_define_directive(after, origin);
                }
                "undef" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    let name: String =
                        after.chars().take_while(|&c| is_ident_char(c)).collect();
                    if !name.is_empty() {
                        self.macros.remove(&name);
                        self.directives
                            .push(Directive::Undef(name));
                    }
                }
                "include" | "include_next" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    self.handle_include(after, &dir, origin, depth, word == "include_next");
                }
                "pragma" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    if after == "once" || after.starts_with("once ") || after.starts_with("once\t") {
                        self.once.insert(key.clone());
                    } else if let Some(pack) = after.strip_prefix("pack") {
                        self.handle_pragma_pack(pack.trim());
                    }
                }
                "error" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    self.marker(
                        format!("// skipped: #error {}", cap_text(after)),
                        origin,
                    );
                }
                "warning" => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                    self.marker(format!("// note: #warning {}", cap_text(after)), origin);
                }
                _ => {
                    self.flush_body(&chunk, origin, lib_ok);
                    chunk.clear();
                }
            }
        }
        self.flush_body(&chunk, origin, lib_ok);
    }

    fn handle_pragma_pack(&mut self, rest: &str) {
        let inner = rest
            .strip_prefix('(')
            .and_then(|r| r.strip_suffix(')'))
            .unwrap_or("")
            .trim();
        if inner.is_empty() {
            self.pack = 0;
            return;
        }
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        match parts[0] {
            "push" => {
                self.pack_stack.push(self.pack);
                if parts.len() > 1 {
                    if let Ok(n) = parts[1].parse::<i64>() {
                        self.pack = n;
                    }
                }
            }
            "pop" => {
                self.pack = self.pack_stack.pop().unwrap_or(0);
            }
            other => {
                if let Ok(n) = other.parse::<i64>() {
                    self.pack = n;
                }
            }
        }
        if !(1..=16).contains(&self.pack) {
            self.pack = 0;
        }
    }

    fn handle_define_directive(&mut self, after: &str, origin: &str) {
        let name_len = after
            .chars()
            .take_while(|&c| is_ident_char(c))
            .map(|c| c.len_utf8())
            .sum::<usize>();
        if name_len == 0 {
            return;
        }
        let name = after[..name_len].to_string();
        let rest = &after[name_len..];
        if let Some(params_text) = rest.strip_prefix('(') {
            // Function-like: '(' touches the name.
            let Some(close) = params_text.find(')') else {
                return;
            };
            let params_raw = &params_text[..close];
            let body = tokenize(params_text[close + 1..].trim());
            let mut params: Vec<String> = Vec::new();
            let mut variadic = false;
            if !params_raw.trim().is_empty() {
                for part in params_raw.split(',') {
                    let part = part.trim();
                    if part == "..." {
                        params.push("...".to_string());
                        variadic = true;
                    } else if let Some(named) = part.strip_suffix("...") {
                        params.push(named.trim().to_string());
                        variadic = true;
                    } else if !part.is_empty() {
                        params.push(part.to_string());
                    }
                }
            }
            if params.is_empty() && !variadic {
                // Zero-argument macro: also a constant
                // candidate, value expanded at define time.
                let value = self.expand(&body);
                self.directives
                    .push(Directive::Define(name.clone(), value, origin.to_string()));
            }
            self.macros.insert(
                name,
                Macro { params: Some(params), variadic, body },
            );
        } else {
            let body = tokenize(rest.trim());
            // The constant value is the body expanded with
            // the macro table at the define point.
            let value = self.expand(&body);
            self.directives
                .push(Directive::Define(name.clone(), value, origin.to_string()));
            self.macros
                .insert(name, Macro { params: None, variadic: false, body });
        }
    }
}

fn cap_text(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() > 72 {
        let cut: String = text.chars().take(72).collect();
        format!("{cut}...")
    } else {
        text.to_string()
    }
}

/// The include name inside __has_include(...) tokens.
fn include_name_of(inner: &[Tok]) -> String {
    if inner.len() == 1 && inner[0].kind == "str" {
        return inner[0].text.clone();
    }
    if inner.len() >= 2 && is_pun(&inner[0], "<") && is_pun(&inner[inner.len() - 1], ">") {
        return inner[1..inner.len() - 1]
            .iter()
            .map(|t| t.text.as_str())
            .collect();
    }
    String::new()
}

/// Parse macro invocation arguments starting at the '('.
/// Returns (args, index past ')'), or None when unbalanced.
fn parse_macro_args(toks: &[Tok], open: usize) -> Option<(Vec<Vec<Tok>>, usize)> {
    let close = skip_balanced(toks, open, "(", ")");
    if close == 0 || close > toks.len() || !is_pun(&toks[close - 1], ")") {
        return None;
    }
    let inner = &toks[open + 1..close - 1];
    if inner.is_empty() {
        return Some((Vec::new(), close));
    }
    Some((split_commas(inner), close))
}

/// Substitute a function-like macro invocation. Returns
/// None on arity mismatch (the invocation is then left
/// unexpanded, and the declaration is skipped downstream).
fn substitute_macro(
    mac: &Macro,
    params: &[String],
    args: &[Vec<Tok>],
    flat: &mut Flattener,
    disabled: &[String],
) -> Option<Vec<Tok>> {
    let fixed = if mac.variadic { params.len() - 1 } else { params.len() };
    // One empty argument list `()` counts as one empty arg
    // for a one-parameter macro, and zero args otherwise.
    let mut args: Vec<Vec<Tok>> = args.to_vec();
    if args.is_empty() && fixed == 1 && !mac.variadic {
        args.push(Vec::new());
    }
    if mac.variadic {
        if args.len() < fixed {
            return None;
        }
    } else if args.len() != fixed {
        return None;
    }
    let param_at = |name: &str| params.iter().position(|p| p == name);
    // Pre-expand arguments (C: unless # or ## operand).
    let mut expanded_args: Vec<Vec<Tok>> = Vec::new();
    for arg in &args {
        let mut out = Vec::new();
        flat.expand_into(arg, disabled, &mut out);
        expanded_args.push(out);
    }
    let variadic_args = |raw: bool, flat: &Flattener| -> Vec<Tok> {
        let _ = flat;
        let mut out: Vec<Tok> = Vec::new();
        let source = if raw { &args } else { &expanded_args };
        for (n, arg) in source.iter().skip(fixed).enumerate() {
            if n > 0 {
                out.push(tok("pun", ","));
            }
            out.extend(arg.iter().cloned());
        }
        out
    };
    let mut out: Vec<Tok> = Vec::new();
    let body = &mac.body;
    let mut i = 0;
    while i < body.len() {
        let t = &body[i];
        // Stringify: #param
        if is_pun(t, "#")
            && i + 1 < body.len()
            && body[i + 1].kind == "id"
            && param_at(&body[i + 1].text).is_some()
        {
            let at = param_at(&body[i + 1].text).unwrap();
            let empty: Vec<Tok> = Vec::new();
            let raw = if at < args.len() { &args[at] } else { &empty };
            out.push(tok("str", &stringify(raw)));
            i += 2;
            continue;
        }
        if t.kind == "id" {
            let near_paste = (i > 0 && is_pun(&body[i - 1], "##"))
                || (i + 1 < body.len() && is_pun(&body[i + 1], "##"));
            if t.text == "__VA_ARGS__" && mac.variadic {
                out.extend(variadic_args(near_paste, flat));
                i += 1;
                continue;
            }
            if let Some(at) = param_at(&t.text) {
                if mac.variadic && at == params.len() - 1 && t.text != "..." {
                    out.extend(variadic_args(near_paste, flat));
                } else if at < args.len() {
                    if near_paste {
                        out.extend(args[at].iter().cloned());
                    } else {
                        out.extend(expanded_args[at].iter().cloned());
                    }
                }
                i += 1;
                continue;
            }
        }
        out.push(t.clone());
        i += 1;
    }
    // Token paste pass.
    let mut pasted: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < out.len() {
        if is_pun(&out[i], "##") {
            // An empty operand pastes to the other side.
            match (pasted.pop(), out.get(i + 1)) {
                (Some(left), Some(right)) => {
                    pasted.push(paste_tokens(&left, right));
                    i += 2;
                }
                (Some(left), None) => {
                    pasted.push(left);
                    i += 1;
                }
                (None, Some(right)) => {
                    let right = right.clone();
                    pasted.push(right);
                    i += 2;
                }
                (None, None) => {
                    i += 1;
                }
            }
            continue;
        }
        pasted.push(out[i].clone());
        i += 1;
    }
    Some(pasted)
}

fn stringify(toks: &[Tok]) -> String {
    let mut out = String::new();
    for t in toks {
        if !out.is_empty() {
            out.push(' ');
        }
        match t.kind {
            "str" => out.push_str(&format!("\"{}\"", t.text.replace('\u{1}', ""))),
            "chr" => out.push_str(&format!("'{}'", t.text.replace('\u{1}', ""))),
            _ => out.push_str(&t.text),
        }
    }
    out.replace('\\', "\\\\").replace('"', "\\\"")
}

fn paste_tokens(left: &Tok, right: &Tok) -> Tok {
    let text = format!("{}{}", left.text, right.text);
    let mut chars = text.chars();
    match chars.next() {
        Some(c) if is_ident_start(c) && text.chars().all(is_ident_char) => tok("id", &text),
        Some(c) if c.is_ascii_digit()
            && text.chars().all(|d| d.is_ascii_alphanumeric() || d == '.' || d == '_') =>
        {
            tok("num", &text)
        }
        _ => tok("pun", &text),
    }
}

/// LP64 Linux predefined macros (documented in the module
/// header); -D/-U adjust them.
const PREDEFINED: &[(&str, &str)] = &[
    ("__STDC__", "1"),
    ("__STDC_VERSION__", "201112L"),
    ("__STDC_HOSTED__", "1"),
    ("__LP64__", "1"),
    ("_LP64", "1"),
    ("__x86_64__", "1"),
    ("__x86_64", "1"),
    ("__linux__", "1"),
    ("__linux", "1"),
    ("__unix__", "1"),
    ("__unix", "1"),
    ("__ELF__", "1"),
    ("__SIZEOF_POINTER__", "8"),
    ("__SIZEOF_LONG__", "8"),
    ("__SIZEOF_INT__", "4"),
    ("__SIZEOF_LONG_LONG__", "8"),
    ("__SIZEOF_SHORT__", "2"),
    ("__SIZEOF_FLOAT__", "4"),
    ("__SIZEOF_DOUBLE__", "8"),
    ("__SIZEOF_LONG_DOUBLE__", "16"),
    ("__SIZEOF_SIZE_T__", "8"),
    ("__SIZEOF_PTRDIFF_T__", "8"),
    ("__SIZEOF_WCHAR_T__", "4"),
    ("__SIZEOF_WINT_T__", "4"),
];

/// Flatten the root header plus followed includes into
/// directives and declarations in source order.
fn flatten(source: &str, source_path: &str, opts: &Options) -> Flat {
    let mut flat = Flattener {
        macros: HashMap::new(),
        directives: Vec::new(),
        toks: Vec::new(),
        tok_lib: Vec::new(),
        tok_origin: Vec::new(),
        tok_pack: Vec::new(),
        markers: Vec::new(),
        once: HashSet::new(),
        pack: 0,
        pack_stack: Vec::new(),
        budget: 4_000_000,
        budget_hit: false,
        opts: opts.clone(),
        system_dirs: if opts.system_includes {
            system_include_dirs()
        } else {
            Vec::new()
        },
    };
    for (name, value) in PREDEFINED {
        flat.macros.insert(
            name.to_string(),
            Macro { params: None, variadic: false, body: tokenize(value) },
        );
    }
    for (name, value) in &opts.defines {
        match value {
            Some(value) => {
                let body = tokenize(value);
                let expanded = flat.expand(&body);
                flat.directives
                    .push(Directive::Define(name.clone(), expanded, String::new()));
                flat.macros.insert(
                    name.clone(),
                    Macro { params: None, variadic: false, body },
                );
            }
            None => {
                flat.macros.remove(name);
                flat.directives
                    .push(Directive::Undef(name.clone()));
            }
        }
    }
    flat.process_file(source, source_path, "", true, 0);
    let mut decls = split_decls(&flat.toks);
    for decl in &mut decls {
        if decl.start < flat.toks.len() {
            decl.lib_ok = flat.tok_lib[decl.start];
            decl.origin = flat.tok_origin[decl.start].clone();
            decl.pack = flat.tok_pack[decl.start];
        }
    }
    // Merge markers at their token positions.
    let mut merged: Vec<Decl> = Vec::new();
    let mut markers = flat.markers.into_iter().peekable();
    for decl in decls {
        while markers.peek().is_some_and(|(at, _)| *at <= decl.start) {
            merged.push(markers.next().unwrap().1);
        }
        merged.push(decl);
    }
    for (_, marker) in markers {
        merged.push(marker);
    }
    Flat { directives: flat.directives, decls: merged }
}

fn tokenize(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if is_ident_start(c) {
            let start = i;
            while i < chars.len() && is_ident_char(chars[i]) {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            // String/char literal prefixes: L"...", u8'...', R"(...)".
            if matches!(word.as_str(), "L" | "u" | "U" | "u8" | "R")
                && i < chars.len()
                && (chars[i] == '"' || chars[i] == '\'')
            {
                let (text, next) = read_literal(&chars, i);
                let kind = if chars[i] == '"' { "str" } else { "chr" };
                // Wide/raw literals are marked so constants using
                // them are skipped instead of misread.
                if word == "u8" {
                    out.push(tok(kind, &text));
                } else {
                    out.push(tok(kind, &format!("{word}\u{1}{text}")));
                }
                i = next;
            } else {
                out.push(tok("id", &word));
            }
        } else if c.is_ascii_digit()
            || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let start = i;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_alphanumeric() || d == '.' || d == '_' {
                    i += 1;
                    // Exponent sign: 1e-3, 0x1p+4.
                    if matches!(d, 'e' | 'E' | 'p' | 'P')
                        && i < chars.len()
                        && matches!(chars[i], '+' | '-')
                    {
                        i += 1;
                    }
                } else if d == '\''
                    && i + 1 < chars.len()
                    && chars[i + 1].is_ascii_alphanumeric()
                {
                    i += 1; // C23 digit separator
                } else {
                    break;
                }
            }
            out.push(tok("num", &chars[start..i].iter().collect::<String>()));
        } else if c == '"' || c == '\'' {
            let (text, next) = read_literal(&chars, i);
            out.push(tok(if c == '"' { "str" } else { "chr" }, &text));
            i = next;
        } else {
            let rest: String = chars[i..].iter().take(3).collect();
            let mut matched = "";
            for cand in [
                "...", "<<=", ">>=", "->*", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||",
                "->", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "::", "##",
            ] {
                if rest.starts_with(cand) {
                    matched = cand;
                    break;
                }
            }
            if matched.is_empty() {
                if "(){}[],:;?=!<>+-*/%&|^~.#".contains(c) {
                    out.push(tok("pun", &c.to_string()));
                }
                i += 1;
            } else {
                out.push(tok("pun", matched));
                i += matched.len();
            }
        }
    }
    out
}

/// Read a string/char literal starting at the quote; returns
/// the raw inner text and the index past the closing quote.
fn read_literal(chars: &[char], start: usize) -> (String, usize) {
    let quote = chars[start];
    let mut i = start + 1;
    let mut text = String::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            text.push(c);
            text.push(chars[i + 1]);
            i += 2;
        } else if c == quote {
            return (text, i + 1);
        } else if c == '\n' {
            return (text, i);
        } else {
            text.push(c);
            i += 1;
        }
    }
    (text, i)
}

/// Drop attribute / declspec / asm groups and normalize a
/// few GNU spellings, so the declaration parser sees plain
/// C. Layout-relevant attributes survive as one `attr`
/// token whose text is the inner token texts joined by
/// spaces (packed / aligned / vector_size / mode /
/// transparent_union); an `__asm__` symbol label survives
/// as an `asm` token carrying the label, because calling
/// the C name would reach the wrong symbol.
fn clean_tokens(toks: &[Tok]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if t.kind == "id"
            && matches!(
                t.text.as_str(),
                "__attribute__" | "__attribute" | "__declspec" | "_Pragma" | "__asm__"
                    | "__asm" | "__based"
            )
        {
            let kind = t.text.clone();
            i += 1;
            if i < toks.len() && is_pun(&toks[i], "(") {
                let end = skip_balanced(toks, i, "(", ")");
                let inner = &toks[i + 1..end.saturating_sub(1)];
                if kind == "__asm__" || kind == "__asm" {
                    if let Some(label) = inner.iter().find(|x| x.kind == "str") {
                        out.push(tok("asm", &label.text));
                    }
                } else if kind != "_Pragma" && kind != "__based" {
                    let text: Vec<&str> =
                        inner.iter().map(|x| x.text.as_str()).collect();
                    let joined = text.join(" ");
                    if joined.contains("packed")
                        || joined.contains("aligned")
                        || joined.contains("vector_size")
                        || joined.contains("transparent_union")
                        || joined.contains("mode")
                    {
                        out.push(tok("attr", &joined));
                    }
                }
                i = end;
            } else if i < toks.len() && is_pun(&toks[i], "{") {
                i = skip_balanced(toks, i, "{", "}");
            }
        } else if t.kind == "id"
            && matches!(
                t.text.as_str(),
                "__extension__" | "__restrict" | "__restrict__" | "__unaligned"
                    | "__ptr32" | "__ptr64" | "_Noreturn" | "__cdecl" | "__stdcall"
                    | "__fastcall" | "__thiscall" | "__vectorcall" | "__clrcall"
            )
        {
            i += 1;
        } else if t.kind == "id" {
            let text = match t.text.as_str() {
                "__inline__" | "__inline" | "__forceinline" => "inline",
                "__const" | "__const__" => "const",
                "__signed__" => "signed",
                "__volatile__" => "volatile",
                other => other,
            };
            out.push(tok("id", text));
            i += 1;
        } else {
            out.push(t.clone());
            i += 1;
        }
    }
    out
}

/// Index just past the balanced group opening at `i`.
fn skip_balanced(toks: &[Tok], mut i: usize, open: &str, close: &str) -> usize {
    let mut depth = 0;
    while i < toks.len() {
        if is_pun(&toks[i], open) {
            depth += 1;
        } else if is_pun(&toks[i], close) {
            depth -= 1;
            i += 1;
            if depth == 0 {
                break;
            }
            continue;
        }
        i += 1;
    }
    i
}

/// Split tokens into top-level declarations. A `{` after
/// `extern "C"` / `namespace X` is discarded so the inner
/// declarations parse normally; a struct/enum/union body or
/// an `= { ... }` initializer joins its declaration; any
/// other `{` makes the declaration a definition.
fn split_decls(toks: &[Tok]) -> Vec<Decl> {
    let mut decls = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut cur_start = 0usize;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if t.kind == "pun" {
            match t.text.as_str() {
                "(" => paren += 1,
                ")" => paren -= 1,
                "[" => bracket += 1,
                "]" => bracket -= 1,
                _ => {}
            }
        }
        if is_pun(t, ";") && paren <= 0 && bracket <= 0 {
            if !cur.is_empty() {
                let mut decl = Decl::plain(std::mem::take(&mut cur), false);
                decl.start = cur_start;
                decls.push(decl);
            }
            i += 1;
            continue;
        }
        if is_pun(t, "}") && cur.is_empty() && paren <= 0 {
            i += 1; // stray close of extern "C" / namespace
            continue;
        }
        if is_pun(t, "{") && paren <= 0 && bracket <= 0 {
            if cur.is_empty() {
                cur_start = i;
            }
            let is_linkage = cur.len() >= 2
                && cur[0].text == "extern"
                && cur[1].kind == "str";
            let is_namespace = !cur.is_empty() && cur[0].text == "namespace";
            if is_linkage || is_namespace {
                cur.clear();
                i += 1;
                continue;
            }
            let has_eq = cur.iter().any(|x| is_pun(x, "="));
            let has_paren = cur.iter().any(|x| is_pun(x, "("));
            let tag_body = !has_eq
                && !has_paren
                && (matches!(cur.last().map(|x| x.text.as_str()),
                        Some("struct" | "enum" | "union"))
                    || (cur.len() >= 2
                        && matches!(cur[cur.len() - 2].text.as_str(),
                            "struct" | "enum" | "union")));
            let end = skip_balanced(toks, i, "{", "}");
            cur.extend_from_slice(&toks[i..end]);
            i = end;
            if !tag_body && !has_eq {
                // Function/class definition: the decl ends here.
                if i < toks.len() && is_pun(&toks[i], ";") {
                    i += 1;
                }
                let mut decl = Decl::plain(std::mem::take(&mut cur), true);
                decl.start = cur_start;
                decls.push(decl);
            }
            continue;
        }
        if cur.is_empty() {
            cur_start = i;
        }
        cur.push(t.clone());
        i += 1;
    }
    if !cur.is_empty() {
        let mut decl = Decl::plain(cur, false);
        decl.start = cur_start;
        decls.push(decl);
    }
    decls
}

/// Split at top-level commas (paren/bracket/brace depth 0).
fn split_commas(toks: &[Tok]) -> Vec<Vec<Tok>> {
    let mut parts = Vec::new();
    let mut cur = Vec::new();
    let mut depth = 0i32;
    for t in toks {
        match if t.kind == "pun" { t.text.as_str() } else { "" } {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "," if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(t.clone());
    }
    parts.push(cur);
    parts
}

/// Split a record body into field segments at top-level
/// semicolons (nested bodies keep their own semicolons).
fn split_fields(body: &[Tok]) -> Vec<Vec<Tok>> {
    let mut parts: Vec<Vec<Tok>> = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut depth = 0i32;
    for t in body {
        match if t.kind == "pun" { t.text.as_str() } else { "" } {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            ";" if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(t.clone());
    }
    parts.push(cur);
    parts
}

fn snippet(toks: &[Tok]) -> String {
    let mut out = String::new();
    for t in toks {
        if !out.is_empty() {
            out.push(' ');
        }
        match t.kind {
            "str" => out.push_str(&format!("\"{}\"", t.text.replace('\u{1}', ""))),
            "chr" => out.push_str(&format!("'{}'", t.text.replace('\u{1}', ""))),
            "attr" => out.push_str(&format!("__attribute__(({}))", t.text)),
            "asm" => out.push_str(&format!("__asm__(\"{}\")", t.text)),
            _ => out.push_str(&t.text),
        }
        if out.chars().count() > 72 {
            break;
        }
    }
    let mut text: String = out.chars().take(72).collect();
    if out.chars().count() > 72 {
        text.push_str("...");
    }
    text.replace('\n', " ")
}

// ---- constant expressions ----

fn parse_int_literal(text: &str) -> Option<i64> {
    let mut s: String = text.chars().filter(|&c| c != '\'').collect();
    while s.ends_with(['u', 'U', 'l', 'L']) {
        s.pop();
    }
    if s.is_empty() {
        return None;
    }
    let (digits, radix) = if let Some(hex) = s.strip_prefix("0x").or(s.strip_prefix("0X")) {
        (hex.to_string(), 16)
    } else if let Some(bin) = s.strip_prefix("0b").or(s.strip_prefix("0B")) {
        (bin.to_string(), 2)
    } else if let Some(oct) = s.strip_prefix("0o").or(s.strip_prefix("0O")) {
        (oct.to_string(), 8)
    } else if s.len() > 1 && s.starts_with('0') {
        (s[1..].to_string(), 8)
    } else {
        (s.clone(), 10)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let mut value: i64 = 0;
    for c in digits.chars() {
        value = value
            .wrapping_mul(radix as i64)
            .wrapping_add(c.to_digit(radix)? as i64);
    }
    Some(value)
}

fn is_float_literal(text: &str) -> bool {
    let s = text.trim_end_matches(['f', 'F', 'l', 'L']);
    if s.starts_with("0x") || s.starts_with("0X") {
        return s.contains(['p', 'P']);
    }
    s.contains('.')
        || (s.contains(['e', 'E'])
            && s.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

/// Normalize a C float literal to a gw float literal.
fn float_literal(text: &str) -> Option<String> {
    if text.starts_with("0x") || text.starts_with("0X") {
        return None; // hex float: outside the subset
    }
    let mut s = text.trim_end_matches(['f', 'F', 'l', 'L']).to_string();
    if let Some(rest) = s.strip_prefix('+') {
        s = rest.to_string();
    }
    if s.starts_with('.') {
        s = format!("0{s}");
    }
    if s.ends_with('.') {
        s.push('0');
    }
    // Validate shape: digits, optional fraction, optional exponent.
    let valid = {
        let mut seen_digit = false;
        let mut seen_dot = false;
        let mut seen_exp = false;
        let chars: Vec<char> = s.chars().collect();
        let mut ok = !chars.is_empty();
        for (idx, &c) in chars.iter().enumerate() {
            match c {
                '0'..='9' => seen_digit = true,
                '.' if !seen_dot && !seen_exp => seen_dot = true,
                'e' | 'E' if seen_digit && !seen_exp => seen_exp = true,
                '+' | '-' if idx > 0 && matches!(chars[idx - 1], 'e' | 'E') => {}
                _ => ok = false,
            }
        }
        ok && seen_digit
    };
    if valid && (s.contains('.') || s.contains(['e', 'E'])) {
        // Out-of-range literals (HUGE_VAL's 1e10000) are not
        // gw float literals; skip the constant instead.
        match s.parse::<f64>() {
            Ok(value) if value.is_finite() => Some(s),
            _ => None,
        }
    } else {
        None
    }
}

/// Decode a C char literal's raw inner text to a codepoint.
fn char_literal(text: &str) -> Option<i64> {
    if text.contains('\u{1}') {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() == 1 {
        return Some(chars[0] as i64);
    }
    if chars.len() > 1 && !text.contains('\\') {
        // Multi-character literal: GCC packs big-endian.
        let mut value: i64 = 0;
        for &c in &chars {
            value = value.wrapping_mul(256).wrapping_add(c as i64);
        }
        return Some(value);
    }
    if chars.len() >= 2 && chars[0] == '\\' {
        let simple = match chars[1] {
            'n' => Some(10),
            't' => Some(9),
            'r' => Some(13),
            '0'..='7' => {
                let mut value = 0i64;
                for &c in &chars[1..] {
                    if !('0'..='7').contains(&c) {
                        return None;
                    }
                    value = value * 8 + (c as i64 - '0' as i64);
                }
                return Some(value);
            }
            '\\' => Some(92),
            '\'' => Some(39),
            '"' => Some(34),
            'a' => Some(7),
            'b' => Some(8),
            'f' => Some(12),
            'v' => Some(11),
            'e' => Some(27),
            'x' => {
                let mut value = 0i64;
                if chars.len() == 2 {
                    return None;
                }
                for &c in &chars[2..] {
                    value = value * 16 + c.to_digit(16)? as i64;
                }
                return Some(value);
            }
            _ => None,
        };
        if chars.len() == 2 {
            return simple;
        }
    }
    None
}

/// Decode a C string literal to a gw string literal, or None
/// when it uses escapes gw strings do not have.
fn string_literal(text: &str) -> Option<String> {
    if text.contains('\u{1}') {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::from("\"");
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            if i + 1 >= chars.len() {
                return None;
            }
            match chars[i + 1] {
                'n' => out.push_str("\\n"),
                'r' => out.push_str("\\r"),
                't' => out.push_str("\\t"),
                '0' => out.push_str("\\0"),
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\'' => out.push('\''),
                _ => return None,
            }
            i += 2;
        } else if (c as u32) < 32 {
            return None;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out.push('"');
    Some(out)
}

struct Expr<'a> {
    toks: &'a [Tok],
    pos: usize,
    vals: &'a HashMap<String, i64>,
    gen: Option<&'a Gen>,
}

impl Expr<'_> {
    fn peek(&self) -> &str {
        self.toks.get(self.pos).map(|t| t.text.as_str()).unwrap_or("")
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.toks.get(self.pos).is_some_and(|t| t.kind == "pun")
            && self.peek() == text
        {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse(&mut self) -> Option<i64> {
        let value = self.ternary()?;
        if self.pos == self.toks.len() {
            Some(value)
        } else {
            None
        }
    }

    fn ternary(&mut self) -> Option<i64> {
        let cond = self.logic_or()?;
        if self.eat("?") {
            let yes = self.ternary()?;
            if !self.eat(":") {
                return None;
            }
            let no = self.ternary()?;
            Some(if cond != 0 { yes } else { no })
        } else {
            Some(cond)
        }
    }

    fn logic_or(&mut self) -> Option<i64> {
        let mut value = self.logic_and()?;
        while self.eat("||") {
            let rhs = self.logic_and()?;
            value = if value != 0 || rhs != 0 { 1 } else { 0 };
        }
        Some(value)
    }

    fn logic_and(&mut self) -> Option<i64> {
        let mut value = self.or()?;
        while self.eat("&&") {
            let rhs = self.or()?;
            value = if value != 0 && rhs != 0 { 1 } else { 0 };
        }
        Some(value)
    }

    fn or(&mut self) -> Option<i64> {
        let mut value = self.xor()?;
        while self.eat("|") {
            value |= self.xor()?;
        }
        Some(value)
    }

    fn xor(&mut self) -> Option<i64> {
        let mut value = self.and()?;
        while self.eat("^") {
            value ^= self.and()?;
        }
        Some(value)
    }

    fn and(&mut self) -> Option<i64> {
        let mut value = self.equality()?;
        while self.eat("&") {
            value &= self.equality()?;
        }
        Some(value)
    }

    fn equality(&mut self) -> Option<i64> {
        let mut value = self.relational()?;
        loop {
            if self.eat("==") {
                value = if value == self.relational()? { 1 } else { 0 };
            } else if self.eat("!=") {
                value = if value != self.relational()? { 1 } else { 0 };
            } else {
                return Some(value);
            }
        }
    }

    fn relational(&mut self) -> Option<i64> {
        let mut value = self.shift()?;
        loop {
            if self.eat("<=") {
                value = if value <= self.shift()? { 1 } else { 0 };
            } else if self.eat(">=") {
                value = if value >= self.shift()? { 1 } else { 0 };
            } else if self.eat("<") {
                value = if value < self.shift()? { 1 } else { 0 };
            } else if self.eat(">") {
                value = if value > self.shift()? { 1 } else { 0 };
            } else {
                return Some(value);
            }
        }
    }

    fn shift(&mut self) -> Option<i64> {
        let mut value = self.add()?;
        loop {
            if self.eat("<<") {
                let n = self.add()?;
                if !(0..64).contains(&n) {
                    return None;
                }
                value = value.wrapping_shl(n as u32);
            } else if self.eat(">>") {
                let n = self.add()?;
                if !(0..64).contains(&n) {
                    return None;
                }
                value = value.wrapping_shr(n as u32);
            } else {
                return Some(value);
            }
        }
    }

    fn add(&mut self) -> Option<i64> {
        let mut value = self.mul()?;
        loop {
            if self.eat("+") {
                value = value.wrapping_add(self.mul()?);
            } else if self.eat("-") {
                value = value.wrapping_sub(self.mul()?);
            } else {
                return Some(value);
            }
        }
    }

    fn mul(&mut self) -> Option<i64> {
        let mut value = self.unary()?;
        loop {
            if self.eat("*") {
                value = value.wrapping_mul(self.unary()?);
            } else if self.eat("/") {
                let rhs = self.unary()?;
                if rhs == 0 {
                    return None;
                }
                value = value.wrapping_div(rhs);
            } else if self.eat("%") {
                let rhs = self.unary()?;
                if rhs == 0 {
                    return None;
                }
                value = value.wrapping_rem(rhs);
            } else {
                return Some(value);
            }
        }
    }

    fn unary(&mut self) -> Option<i64> {
        if self.eat("-") {
            Some(self.unary()?.wrapping_neg())
        } else if self.eat("+") {
            self.unary()
        } else if self.eat("~") {
            Some(!self.unary()?)
        } else if self.eat("!") {
            Some(if self.unary()? == 0 { 1 } else { 0 })
        } else {
            self.primary()
        }
    }

    fn primary(&mut self) -> Option<i64> {
        let t = self.toks.get(self.pos)?.clone();
        match t.kind {
            "num" => {
                self.pos += 1;
                if is_float_literal(&t.text) {
                    None
                } else {
                    parse_int_literal(&t.text)
                }
            }
            "chr" => {
                self.pos += 1;
                char_literal(&t.text)
            }
            "str" => {
                // sizeof("...") is handled below; a bare
                // string is not an integer constant.
                None
            }
            "id" => {
                // sizeof / alignof of a type or string.
                if matches!(
                    t.text.as_str(),
                    "sizeof" | "_Alignof" | "alignof" | "__alignof__" | "__alignof"
                ) {
                    let align = t.text != "sizeof";
                    let mut at = self.pos + 1;
                    if at < self.toks.len() && is_pun(&self.toks[at], "(") {
                        let close = skip_balanced(self.toks, at, "(", ")");
                        let inner = &self.toks[at + 1..close.saturating_sub(1)];
                        if inner.len() == 1 && inner[0].kind == "str" && !align {
                            self.pos = close;
                            return Some(inner[0].text.chars().count() as i64 + 1);
                        }
                        let gen = self.gen?;
                        let (size, alignment) = gen.type_size_tokens(inner)?;
                        self.pos = close;
                        return Some(if align { alignment } else { size });
                    }
                    if at < self.toks.len() && self.toks[at].kind == "str" && !align {
                        let text = self.toks[at].text.clone();
                        at += 1;
                        self.pos = at;
                        return Some(text.chars().count() as i64 + 1);
                    }
                    return None;
                }
                self.pos += 1;
                self.vals.get(&t.text).copied()
            }
            "pun" if t.text == "(" => {
                // Cast: '(' type-words/stars/brackets ')'
                // unary. A parenthesized expression has an
                // operator or literal inside instead.
                let close = skip_balanced(self.toks, self.pos, "(", ")");
                if close == 0 || close > self.toks.len() {
                    return None;
                }
                let inner = &self.toks[self.pos + 1..close - 1];
                let is_cast = !inner.is_empty()
                    && inner.iter().all(|x| {
                        x.kind == "id"
                            || x.kind == "attr"
                            || (x.kind == "pun"
                                && matches!(x.text.as_str(), "*" | "[" | "]"))
                            || x.kind == "num"
                    })
                    && inner.iter().any(|x| x.kind == "id")
                    && close < self.toks.len();
                if is_cast {
                    self.pos = close;
                    return self.unary();
                }
                self.pos += 1;
                let value = self.ternary()?;
                if self.eat(")") {
                    Some(value)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

fn eval_int_expr(
    toks: &[Tok],
    vals: &HashMap<String, i64>,
    gen: Option<&Gen>,
) -> Option<i64> {
    if toks.is_empty() {
        return None;
    }
    Expr { toks, pos: 0, vals, gen }.parse()
}

fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "0 - 9223372036854775807 - 1".to_string()
    } else {
        value.to_string()
    }
}

// ---- type resolution ----

const TYPE_WORDS: &[&str] = &[
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned",
    "_Bool", "bool", "_Complex", "complex", "__int128", "_Float16", "_Float32", "_Float64",
    "_Float128", "struct", "enum", "union",
];

const QUALIFIERS: &[&str] = &[
    "const", "volatile", "restrict", "_Atomic", "_Noreturn", "register", "mutable",
    "_Thread_local", "__thread", "constexpr", "noexcept",
];

const STORAGE: &[&str] = &["extern", "static", "inline", "typedef", "virtual", "friend"];

fn is_all_caps_macro(word: &str) -> bool {
    word.len() >= 2
        && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && word.chars().any(|c| c.is_ascii_uppercase())
}

impl Gen {
    fn add_const(&mut self, name: &str, literal: String, value: Option<i64>) {
        if self.const_names.contains(name) {
            return;
        }
        self.const_names.insert(name.to_string());
        if let Some(v) = value {
            self.const_vals.insert(name.to_string(), v);
        }
        self.consts.push((name.to_string(), literal));
    }

    fn skipped(&mut self, reason: &str, toks: &[Tok]) {
        self.items.push((
            format!("// skipped: {reason}: {}", snippet(toks)),
            self.cur_origin.clone(),
        ));
    }

    fn record_by_gw(&self, gw_name: &str) -> Option<&RecDef> {
        self.records.iter().find(|r| r.gw_name == gw_name)
    }

    fn record_by_c(&self, kind: &str, c_name: &str) -> Option<&RecDef> {
        self.records
            .iter()
            .find(|r| r.kind == kind && r.c_name == c_name)
    }

    /// Resolve the base type words of a declarator (no stars,
    /// no name). `words` are identifier tokens only, except a
    /// leading struct/enum/union plus its tag.
    fn resolve_base(&self, words: &[String]) -> Res {
        let mut words: Vec<String> = words
            .iter()
            .filter(|w| !QUALIFIERS.contains(&w.as_str()) && !STORAGE.contains(&w.as_str()))
            .cloned()
            .collect();
        // Drop export/calling macros (SDL_API, WINAPI, ...) when
        // a real type remains beside them.
        if words.len() > 1 {
            let kept: Vec<String> = words
                .iter()
                .filter(|w| {
                    !(is_all_caps_macro(w)
                        && !self.aliases.contains_key(w.as_str())
                        && !self.tags.contains_key(w.as_str()))
                })
                .cloned()
                .collect();
            if !kept.is_empty() {
                words = kept;
            }
        }
        if words.is_empty() {
            return bad("missing type");
        }
        if matches!(words[0].as_str(), "struct" | "union" | "enum") {
            let kind = words[0].clone();
            if words.len() == 1 {
                return bad(&format!("anonymous {kind} by value"));
            }
            if words.len() > 2 {
                return bad(&format!("unsupported type `{}`", words.join(" ")));
            }
            let tag = &words[1];
            if kind == "enum" {
                return match self.enum_info.get(tag) {
                    Some((size, sign)) => Res {
                        size: *size,
                        align: *size,
                        sign: sign.clone(),
                        ..res("int")
                    },
                    None => res("int"),
                };
            }
            if kind == "union" {
                let mut out = res(&format!("union:{tag}"));
                if let Some(record) = self.record_by_c("union", tag) {
                    if record.state == "exact" || record.state == "sized" {
                        out.size = record.size;
                        out.align = record.align;
                    }
                }
                return out;
            }
            return match self.tags.get(tag) {
                Some(code) => {
                    let mut out = res(code);
                    if let Some(name) = code
                        .strip_prefix("record:")
                        .or_else(|| code.strip_prefix("pending:"))
                        .or_else(|| code.strip_prefix("opaque:"))
                    {
                        if let Some(record) = self.record_by_gw(name) {
                            if record.state == "exact" || record.state == "sized" {
                                out.size = record.size;
                                out.align = record.align;
                            }
                        }
                    }
                    out
                }
                None => res(&format!("unknown:{tag}")),
            };
        }
        if words.len() == 1 {
            let word = words[0].as_str();
            let builtin: Option<Res> = match word {
                "void" => Some(res("void")),
                "bool" | "_Bool" => Some(Res {
                    size: 1,
                    align: 1,
                    ..res("bool")
                }),
                "char" => Some(Res { is_char: true, ..res_int(1, "s", "") }),
                "short" => Some(res_int(2, "s", "")),
                "int" | "signed" => Some(res_int(4, "s", "")),
                "unsigned" => Some(res_int(4, "u", "unsigned:unsigned int")),
                "u_char" | "uchar" => Some(res_int(1, "u", "")),
                "u_short" | "ushort" => Some(res_int(2, "u", "")),
                "u_int" | "uint" => Some(res_int(4, "u", "")),
                "u_long" | "ulong" => {
                    Some(res_int(8, "u", &format!("narrow:{word}")))
                }
                "long" => Some(res_int(8, "s", "narrow:long")),
                "float" | "_Float32" => Some(Res {
                    size: 4,
                    align: 4,
                    ..bad("C float (f32) by value")
                }),
                "_Float16" => Some(Res {
                    size: 2,
                    align: 2,
                    ..bad("C _Float16 by value")
                }),
                "double" | "_Float64" => Some(Res {
                    size: 8,
                    align: 8,
                    ..res("float")
                }),
                "_Float128" | "__float128" => Some(Res {
                    size: 16,
                    align: 16,
                    ..bad("C _Float128 by value")
                }),
                "__int128" => Some(Res {
                    size: 16,
                    align: 16,
                    sign: "s".into(),
                    ..bad("C __int128 by value")
                }),
                "int8_t" => Some(res_int(1, "s", "")),
                "uint8_t" => Some(res_int(1, "u", "")),
                "int16_t" => Some(res_int(2, "s", "")),
                "uint16_t" | "char16_t" => Some(res_int(2, "u", "")),
                "int32_t" | "wchar_t" | "pid_t" | "mode_t" => {
                    Some(res_int(4, "s", ""))
                }
                "char32_t" => Some(res_int(4, "u", "")),
                "uint32_t" | "socklen_t" => {
                    Some(res_int(4, "u", &format!("unsigned:{word}")))
                }
                "int64_t" | "ssize_t" | "ptrdiff_t" | "intptr_t" | "intmax_t"
                | "off_t" | "time_t" | "clock_t" => {
                    Some(res_int(8, "s", &format!("narrow:{word}")))
                }
                "uint64_t" | "size_t" | "uintptr_t" | "uintmax_t" => {
                    Some(res_int(8, "u", &format!("narrow:{word}")))
                }
                // va_list is an array of one struct on SysV:
                // 24 bytes as a field, decays to ptr as a
                // parameter (apply_declarator keeps ptr).
                "va_list" | "__builtin_va_list" | "__gnuc_va_list" => Some(Res {
                    size: 24,
                    align: 8,
                    ..res("ptr")
                }),
                _ => None,
            };
            if let Some(found) = builtin {
                return found;
            }
            if let Some(alias) = self.aliases.get(word) {
                let mut out = alias.clone();
                if out.size < 0 {
                    if let Some(name) = out
                        .code
                        .strip_prefix("record:")
                        .or_else(|| out.code.strip_prefix("pending:"))
                        .or_else(|| out.code.strip_prefix("opaque:"))
                        .or_else(|| out.code.strip_prefix("union:"))
                    {
                        if let Some(record) = self.record_by_gw(name) {
                            if record.state == "exact" || record.state == "sized" {
                                out.size = record.size;
                                out.align = record.align;
                            }
                        }
                    }
                }
                return out;
            }
            if let Some(code) = self.tags.get(word) {
                let mut out = res(code);
                if let Some(name) = code
                    .strip_prefix("record:")
                    .or_else(|| code.strip_prefix("pending:"))
                    .or_else(|| code.strip_prefix("opaque:"))
                    .or_else(|| code.strip_prefix("union:"))
                {
                    if let Some(record) = self.record_by_gw(name) {
                        if record.state == "exact" || record.state == "sized" {
                            out.size = record.size;
                            out.align = record.align;
                        }
                    }
                }
                return out;
            }
            return res(&format!("unknown:{word}"));
        }
        // Multi-word arithmetic types.
        let unsigned = words.iter().any(|w| w == "unsigned");
        let longs = words.iter().filter(|w| *w == "long").count();
        let rest: Vec<&str> = words
            .iter()
            .map(|w| w.as_str())
            .filter(|w| !matches!(*w, "unsigned" | "signed" | "long" | "int"))
            .collect();
        let joined = words.join(" ");
        if words.iter().any(|w| w == "_Complex" || w == "complex") {
            let (size, align) = if words.iter().any(|w| w == "double") {
                if longs == 1 { (32, 16) } else { (16, 8) }
            } else if words.iter().any(|w| w == "float") {
                (8, 4)
            } else {
                (8, 4)
            };
            return Res { size, align, ..bad("C complex by value") };
        }
        if rest.is_empty() {
            if longs == 0 {
                // unsigned [int]
                return res_int(4, "u", "unsigned:unsigned int");
            }
            return res_int(
                8,
                if unsigned { "u" } else { "s" },
                &format!("narrow:{joined}"),
            );
        }
        if rest == ["char"] && longs == 0 {
            return Res {
                is_char: true,
                ..res_int(1, if unsigned { "u" } else { "s" }, "")
            };
        }
        if rest == ["short"] && longs == 0 {
            return res_int(2, if unsigned { "u" } else { "s" }, "");
        }
        if rest == ["double"] && longs == 1 {
            return Res {
                size: 16,
                align: 16,
                ..bad("C long double by value")
            };
        }
        if rest == ["__int128"] {
            return Res {
                size: 16,
                align: 16,
                sign: if unsigned { "u".into() } else { "s".into() },
                ..bad("C __int128 by value")
            };
        }
        let _ = unsigned;
        bad(&format!("unsupported type `{joined}`"))
    }

    /// Substitute unknown/opaque/pending codes with the final
    /// tables; anything unresolvable becomes `bad:reason`.
    fn finalize(&self, code: &str) -> String {
        self.finalize_depth(code, 0)
    }

    fn finalize_depth(&self, code: &str, depth: usize) -> String {
        if depth > 16 {
            return "bad:cyclic typedef".to_string();
        }
        if let Some(name) = code.strip_prefix("unknown:") {
            if let Some(alias) = self.aliases.get(name) {
                return self.finalize_depth(&alias.code, depth + 1);
            }
            if let Some(tag) = self.tags.get(name) {
                return self.finalize_depth(tag, depth + 1);
            }
            return format!("bad:unknown type {name} by value");
        }
        if let Some(name) = code.strip_prefix("opaque:") {
            // A forward declaration may have gained a definition.
            if let Some(tag) = self.tags.get(name) {
                if tag.starts_with("record:") {
                    return tag.clone();
                }
            }
            if let Some(record) = self.record_by_gw(name) {
                if record.state == "sized" {
                    return format!(
                        "bad:struct {name} has no exact gw layout (size {}, align {}); use ptr + {name}_* accessors",
                        record.size, record.align
                    );
                }
                if record.state == "exact" {
                    return format!("record:{name}");
                }
            }
            return format!("bad:opaque struct {name} by value");
        }
        if let Some(name) = code.strip_prefix("union:") {
            if let Some(record) = self.record_by_gw(name) {
                if record.state == "sized" {
                    return format!(
                        "bad:union {name} by value (size {}, align {}); use ptr + {name}_* accessors",
                        record.size, record.align
                    );
                }
            }
            return format!("bad:union {name} by value");
        }
        if let Some(name) = code.strip_prefix("pending:") {
            // The tag table carries the decided state.
            if self.tags.values().any(|v| v == &format!("record:{name}")) {
                return format!("record:{name}");
            }
            if let Some(record) = self.record_by_gw(name) {
                if record.state == "sized" {
                    return format!(
                        "bad:struct {name} has no exact gw layout (size {}, align {}); use ptr + {name}_* accessors",
                        record.size, record.align
                    );
                }
            }
            return format!("bad:struct {name} has no exact gw layout");
        }
        if code.starts_with("fn(") {
            // Substitute inside the callback signature text.
            let mut out = code.to_string();
            for prefix in ["unknown:", "opaque:", "union:", "pending:"] {
                loop {
                    let Some(at) = out.find(prefix) else { break };
                    let rest = &out[at + prefix.len()..];
                    let name_len = rest
                        .chars()
                        .take_while(|&c| is_ident_char(c))
                        .map(|c| c.len_utf8())
                        .sum::<usize>();
                    let name = &rest[..name_len];
                    let replacement = self.finalize_depth(&format!("{prefix}{name}"), depth + 1);
                    if replacement.starts_with("bad:") {
                        return replacement;
                    }
                    out = format!(
                        "{}{}{}",
                        &out[..at],
                        replacement,
                        &out[at + prefix.len() + name_len..]
                    );
                }
            }
            return out;
        }
        code.to_string()
    }
}

/// One parsed declarator segment: base type, pointer stars,
/// array suffix, declared name, and a ready function type
/// when the declarator itself is a function / function
/// pointer.
struct Segment {
    base: Res,
    stars: usize,
    is_array: bool,
    /// Array dimension count expressions in order; an
    /// empty entry is a flexible/unspecified dimension.
    array_counts: Vec<Vec<Tok>>,
    is_const: bool,
    name: String,
    func: Option<Res>,
    bitfield: bool,
    /// Bitfield width expression (empty when not a
    /// bitfield).
    bit_width: Vec<Tok>,
    /// packed attribute cap on this field (0 = none).
    attr_packed: i64,
    /// aligned attribute / _Alignas on this field.
    attr_aligned: i64,
    has_vector: bool,
}

/// Parse layout attributes from `attr` token texts:
/// (packed cap, aligned value, has vector_size).
fn parse_attrs(toks: &[Tok]) -> (i64, i64, bool) {
    let mut packed = 0i64;
    let mut aligned = 0i64;
    let mut vector = false;
    for t in toks {
        if t.kind != "attr" {
            continue;
        }
        let words: Vec<&str> = t.text.split_whitespace().collect();
        for (i, word) in words.iter().enumerate() {
            match *word {
                "packed" | "__packed__" => packed = 1,
                "aligned" | "__aligned__" => {
                    // aligned ( N ) in the joined text.
                    for next in words.iter().skip(i + 1).take(3) {
                        if let Ok(n) = next.parse::<i64>() {
                            aligned = n;
                            break;
                        }
                    }
                }
                "vector_size" => vector = true,
                "transparent_union" => {}
                _ => {}
            }
        }
    }
    (packed, aligned, vector)
}

impl Gen {
    /// Parse a parameter list into gw parameter types (names
    /// dropped), for callback types. Err(reason) on anything
    /// outside the subset.
    fn callback_params(&self, toks: &[Tok]) -> Result<Vec<String>, String> {
        if toks.is_empty() {
            return Err("unspecified callback parameters".into());
        }
        if toks.len() == 1 && toks[0].kind == "id" && toks[0].text == "void" {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for part in split_commas(toks) {
            if part.len() == 1 && is_pun(&part[0], "...") {
                return Err("variadic callback".into());
            }
            let seg = self.parse_segment(&part, false);
            let resolved = self.apply_declarator(&seg, "param");
            let code = self.finalize(&resolved.code);
            if let Some(reason) = code.strip_prefix("bad:") {
                return Err(reason.to_string());
            }
            if code == "void" {
                return Err("void callback parameter".into());
            }
            out.push(code);
        }
        Ok(out)
    }

    fn make_func(&self, ret: &Res, params: &[Tok]) -> Res {
        let ret_code = self.finalize(&ret.code);
        if let Some(reason) = ret_code.strip_prefix("bad:") {
            return bad(reason);
        }
        match self.callback_params(params) {
            Ok(list) => Res {
                size: 8,
                align: 8,
                ..res(&format!("fn({})->{}", list.join(", "), ret_code))
            },
            Err(reason) => bad(&reason),
        }
    }

    /// Apply stars/array to a segment's base type.
    /// `ctx` is "param", "field", "typedef", or "return".
    fn apply_declarator(&self, seg: &Segment, ctx: &str) -> Res {
        if let Some(func) = &seg.func {
            if seg.stars <= 1 && !seg.is_array {
                return func.clone();
            }
            return Res { size: 8, align: 8, ..res("ptr") };
        }
        if seg.has_vector {
            return Res {
                size: -1,
                align: -1,
                ..bad("vector type by value")
            };
        }
        if seg.bitfield {
            return Res { size: seg.base.size, align: seg.base.align, ..bad("bitfield") };
        }
        if seg.is_array {
            if ctx == "param" {
                if seg.base.is_char && seg.is_const && seg.stars == 0 {
                    return Res { size: 8, align: 8, ..res("str") };
                }
                return Res { size: 8, align: 8, ..res("ptr") };
            }
            // Array of the base (or of pointers when stars).
            let (elem_size, elem_align) = if seg.stars >= 1 {
                (8, 8)
            } else {
                (seg.base.size, seg.base.align)
            };
            let mut size = elem_size;
            for count in &seg.array_counts {
                if count.is_empty() {
                    size = -1;
                    break;
                }
                match eval_int_expr(count, &self.const_vals, Some(self)) {
                    Some(n) if size >= 0 && n >= 0 => size *= n,
                    _ => {
                        size = -1;
                        break;
                    }
                }
            }
            if ctx == "typedef" {
                return Res { size, align: elem_align, ..res("array") };
            }
            return Res { size, align: elem_align, ..bad("array by value") };
        }
        if seg.stars >= 1 {
            if seg.stars == 1 && seg.base.code.starts_with("fn(") {
                // Pointer to a typedef'd function type keeps
                // the callback signature.
                return seg.base.clone();
            }
            if seg.stars == 1 && seg.base.is_char && seg.is_const {
                return Res { size: 8, align: 8, ..res("str") };
            }
            return Res { size: 8, align: 8, ..res("ptr") };
        }
        seg.base.clone()
    }

    /// Parse one declarator segment such as `const char *name`,
    /// `unsigned long`, `int (*cmp)(const void *, const void *)`,
    /// `char buf[64]`, or `Foo`.
    fn parse_segment(&self, toks: &[Tok], name_required: bool) -> Segment {
        // Layout attributes and _Alignas ride along in the
        // token stream; lift them out first.
        if toks.iter().any(|t| {
            t.kind == "attr"
                || t.kind == "asm"
                || (t.kind == "id" && matches!(t.text.as_str(), "_Alignas" | "alignas"))
        }) {
            let (packed, mut aligned, vector) = parse_attrs(toks);
            let mut kept: Vec<Tok> = Vec::new();
            let mut i = 0;
            while i < toks.len() {
                let t = &toks[i];
                if t.kind == "attr" || t.kind == "asm" {
                    i += 1;
                } else if t.kind == "id"
                    && matches!(t.text.as_str(), "_Alignas" | "alignas")
                    && i + 1 < toks.len()
                    && is_pun(&toks[i + 1], "(")
                {
                    let end = skip_balanced(toks, i + 1, "(", ")");
                    let inner = &toks[i + 2..end.saturating_sub(1)];
                    if inner.len() == 1 && inner[0].kind == "num" {
                        if let Some(n) = parse_int_literal(&inner[0].text) {
                            aligned = n;
                        }
                    } else if let Some((_, alignment)) =
                        self.type_size_tokens(inner)
                    {
                        aligned = alignment;
                    }
                    i = end;
                } else {
                    kept.push(t.clone());
                    i += 1;
                }
            }
            let mut seg = self.parse_segment(&kept, name_required);
            seg.attr_packed = packed;
            seg.attr_aligned = aligned;
            seg.has_vector = vector;
            return seg;
        }
        let mut seg = Segment {
            base: bad("missing type"),
            stars: 0,
            is_array: false,
            array_counts: Vec::new(),
            is_const: false,
            name: String::new(),
            func: None,
            bitfield: false,
            bit_width: Vec::new(),
            attr_packed: 0,
            attr_aligned: 0,
            has_vector: false,
        };
        if toks.is_empty() {
            return seg;
        }
        // Function pointer: base (*name)(params) / base (*)(params)
        // / base (*name[N])(params) is an array of pointers.
        for i in 0..toks.len() {
            if is_pun(&toks[i], "(")
                && i + 1 < toks.len()
                && toks[i + 1].text == "*"
            {
                let close = skip_balanced(toks, i, "(", ")");
                if close < toks.len() && is_pun(&toks[close], "(") {
                    let inner = &toks[i + 2..close - 1];
                    seg.name = inner
                        .iter()
                        .find(|t| t.kind == "id")
                        .map(|t| t.text.clone())
                        .unwrap_or_default();
                    seg.is_array = inner.iter().any(|t| is_pun(t, "["));
                    let ret = self.parse_segment(&toks[..i], false);
                    let ret_res = self.apply_declarator(&ret, "return");
                    let params_end = skip_balanced(toks, close, "(", ")");
                    seg.func = Some(self.make_func(
                        &ret_res,
                        &toks[close + 1..params_end.saturating_sub(1)],
                    ));
                    seg.stars = 1;
                    return seg;
                }
            }
        }
        // Plain function declarator: base name(params), used by
        // typedefs and function-typed parameters.
        if toks.len() >= 3 && is_pun(&toks[toks.len() - 1], ")") {
            // Find the '(' matching the final ')'.
            let mut depth = 0i32;
            let mut open = None;
            for i in (0..toks.len()).rev() {
                match if toks[i].kind == "pun" { toks[i].text.as_str() } else { "" } {
                    ")" => depth += 1,
                    "(" => {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(open) = open {
                if open >= 2 && toks[open - 1].kind == "id" {
                    let name = toks[open - 1].text.clone();
                    if !TYPE_WORDS.contains(&name.as_str()) {
                        let ret = self.parse_segment(&toks[..open - 1], false);
                        if ret.name.is_empty() {
                            let ret_res = self.apply_declarator(&ret, "return");
                            seg.name = name;
                            seg.func = Some(self.make_func(
                                &ret_res,
                                &toks[open + 1..toks.len() - 1],
                            ));
                            return seg;
                        }
                    }
                }
            }
        }
        // Ordinary declarator. Strip an initializer / default
        // and split off a bitfield width.
        let mut end = toks.len();
        let mut colon: Option<usize> = None;
        let mut depth = 0i32;
        for (i, t) in toks.iter().enumerate() {
            match if t.kind == "pun" { t.text.as_str() } else { "" } {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "=" if depth == 0 => {
                    end = i;
                    break;
                }
                ":" if depth == 0 && colon.is_none() => colon = Some(i),
                _ => {}
            }
        }
        if let Some(at) = colon {
            seg.bitfield = true;
            seg.bit_width = toks[at + 1..end].to_vec();
            end = at;
        }
        let toks = &toks[..end];
        // Array suffixes, with their count expressions.
        let mut core_end = toks.len();
        let mut counts: Vec<Vec<Tok>> = Vec::new();
        while core_end >= 2 && is_pun(&toks[core_end - 1], "]") {
            let mut depth = 0i32;
            let mut open = None;
            for i in (0..core_end).rev() {
                match if toks[i].kind == "pun" { toks[i].text.as_str() } else { "" } {
                    "]" => depth += 1,
                    "[" => {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match open {
                Some(open) => {
                    seg.is_array = true;
                    // [static const 4] / [const 4]: drop
                    // qualifier words from the count.
                    let count: Vec<Tok> = toks[open + 1..core_end - 1]
                        .iter()
                        .filter(|t| {
                            !(t.kind == "id"
                                && matches!(
                                    t.text.as_str(),
                                    "static" | "const" | "volatile" | "restrict"
                                ))
                        })
                        .cloned()
                        .collect();
                    counts.push(count);
                    core_end = open;
                }
                None => break,
            }
        }
        counts.reverse();
        seg.array_counts = counts;
        let core = &toks[..core_end];
        seg.stars = core.iter().filter(|t| is_pun(t, "*")).count();
        // const before the first star qualifies the pointee.
        let first_star = core.iter().position(|t| is_pun(t, "*")).unwrap_or(core.len());
        seg.is_const = core[..first_star].iter().any(|t| t.kind == "id" && t.text == "const");
        // Candidate declared name: last identifier that is not
        // a type word, qualifier, storage, or struct tag.
        let mut name_at: Option<usize> = None;
        for (i, t) in core.iter().enumerate() {
            if t.kind != "id"
                || TYPE_WORDS.contains(&t.text.as_str())
                || QUALIFIERS.contains(&t.text.as_str())
                || STORAGE.contains(&t.text.as_str())
            {
                continue;
            }
            if i > 0 && core[i - 1].kind == "id" && matches!(core[i - 1].text.as_str(), "struct" | "enum" | "union") {
                continue;
            }
            name_at = Some(i);
        }
        let mut words: Vec<String> = Vec::new();
        for (i, t) in core.iter().enumerate() {
            if t.kind == "id" && Some(i) != name_at {
                words.push(t.text.clone());
            }
        }
        // A lone candidate with no base beside it is the type
        // itself (unnamed parameter), not a name.
        let base_words: Vec<String> = words
            .iter()
            .filter(|w| {
                !QUALIFIERS.contains(&w.as_str()) && !STORAGE.contains(&w.as_str())
            })
            .cloned()
            .collect();
        if let Some(at) = name_at {
            if base_words.is_empty() && !name_required {
                // Unnamed parameter/return of a named type:
                // `SampleWindow *`, `const Foo`.
                words.push(core[at].text.clone());
            } else {
                seg.name = core[at].text.clone();
            }
        }
        seg.base = self.resolve_base(&words);
        seg
    }
}

// ---- declaration handling ----

fn strip_linkage(toks: &[Tok]) -> &[Tok] {
    if toks.len() >= 2 && toks[0].text == "extern" && toks[1].kind == "str" {
        &toks[2..]
    } else {
        toks
    }
}

/// Index of the `{` opening a struct/enum/union body, and the
/// index just past its `}`.
fn body_span(toks: &[Tok]) -> Option<(usize, usize)> {
    let open = toks.iter().position(|t| is_pun(t, "{"))?;
    Some((open, skip_balanced(toks, open, "{", "}")))
}

impl Gen {
    fn register_record(
        &mut self,
        kind: &str,
        tag: &str,
        alias: &str,
        fields: Vec<Vec<Tok>>,
        pack: i64,
        attr_packed: i64,
        attr_aligned: i64,
    ) -> String {
        // First definition wins; later ones are conditional
        // branches of the same declaration.
        if !tag.is_empty() {
            if let Some(existing) = self.record_by_c(kind, tag) {
                return existing.gw_name.clone();
            }
        }
        let key = if !alias.is_empty() { alias } else { tag };
        if key.is_empty() {
            return String::new();
        }
        if let Some(existing) = self
            .records
            .iter()
            .find(|r| r.kind == kind && r.c_name == key)
        {
            return existing.gw_name.clone();
        }
        let mut gw_name = gw_ident(key);
        while self.record_names.contains(&gw_name) {
            gw_name.push('_');
        }
        self.record_names.insert(gw_name.clone());
        let code = if kind == "union" {
            format!("union:{gw_name}")
        } else {
            format!("pending:{gw_name}")
        };
        if !tag.is_empty() {
            // A forward declaration may already hold an
            // opaque/union entry; the definition replaces it.
            self.tags.insert(tag.to_string(), code.clone());
        }
        if !alias.is_empty() {
            self.tags.insert(alias.to_string(), code);
        }
        self.records.push(RecDef {
            gw_name: gw_name.clone(),
            c_name: if tag.is_empty() {
                alias.to_string()
            } else {
                tag.to_string()
            },
            kind: kind.to_string(),
            fields,
            state: "pending".into(),
            field_text: String::new(),
            reason: String::new(),
            size: -1,
            align: -1,
            infos: Vec::new(),
            pack,
            attr_packed,
            attr_aligned,
        });
        gw_name
    }

    /// Register struct/union definitions nested inside a
    /// record body (`struct Inner { ... } inner;`) so later
    /// `struct Inner` uses resolve.
    fn scan_nested_records(&mut self, fields: &[Vec<Tok>], pack: i64, depth: usize) {
        if depth > 8 {
            return;
        }
        for field in fields {
            let Some(open) = field.iter().position(|t| is_pun(t, "{")) else {
                continue;
            };
            let head = &field[..open];
            let Some(kw) = head
                .iter()
                .position(|t| matches!(t.text.as_str(), "struct" | "union"))
            else {
                continue;
            };
            let kind = head[kw].text.clone();
            let tag = head
                .get(kw + 1)
                .filter(|t| t.kind == "id")
                .map(|t| t.text.clone())
                .unwrap_or_default();
            if tag.is_empty() {
                continue;
            }
            let end = skip_balanced(field, open, "{", "}");
            let body = &field[open + 1..end.saturating_sub(1)];
            let inner = split_fields(body);
            let (packed, aligned, _) = parse_attrs(field);
            self.scan_nested_records(&inner, pack, depth + 1);
            self.register_record(&kind, &tag, "", inner, pack, packed, aligned);
        }
    }

    /// Decide every pending record: exact layout, sized
    /// layout with accessors, or opaque. Iterates because a
    /// record may nest a later record.
    fn decide_records(&mut self) {
        for _ in 0..=self.records.len() {
            let mut progressed = false;
            for idx in 0..self.records.len() {
                if self.records[idx].state != "pending" {
                    continue;
                }
                let record = self.records[idx].clone();
                if record.fields.iter().all(|f| f.is_empty()) {
                    self.records[idx].state = "opaque".into();
                    self.records[idx].reason = format!("empty {}", record.kind);
                    progressed = true;
                    continue;
                }
                let cap = effective_cap(record.pack, record.attr_packed);
                match self.layout_fields(
                    &record.kind,
                    &record.fields,
                    cap,
                    record.attr_aligned,
                    0,
                ) {
                    Ok(out) => {
                        self.records[idx].size = out.size;
                        self.records[idx].align = out.align;
                        self.records[idx].infos = out.infos;
                        if out.exact && record.kind == "struct" {
                            self.records[idx].state = "exact".into();
                            self.records[idx].field_text = out.parts.join(", ");
                        } else {
                            self.records[idx].state = "sized".into();
                            self.records[idx].reason = if record.kind == "union" {
                                "union by value".into()
                            } else {
                                out.reason
                            };
                        }
                        progressed = true;
                    }
                    Err(LayoutErr::Waiting) => {}
                    Err(LayoutErr::Unknown(reason)) => {
                        self.records[idx].state = "opaque".into();
                        self.records[idx].reason = reason;
                        progressed = true;
                    }
                }
            }
            // Publish decided states into the tag table.
            let decided: Vec<(String, String)> = self
                .records
                .iter()
                .filter(|r| r.state != "pending")
                .map(|r| {
                    (
                        format!("pending:{}", r.gw_name),
                        if r.state == "exact" {
                            format!("record:{}", r.gw_name)
                        } else {
                            format!("opaque:{}", r.gw_name)
                        },
                    )
                })
                .collect();
            for code in self.tags.values_mut() {
                for (from, to) in &decided {
                    if code == from {
                        *code = to.clone();
                    }
                }
            }
            // Aliases of decided records follow the tag code.
            for alias in self.aliases.values_mut() {
                for (from, to) in &decided {
                    if alias.code == *from {
                        alias.code = to.clone();
                    }
                }
            }
            if !progressed {
                break;
            }
        }
        // Anything still pending nests itself by value or a
        // cycle: opaque.
        for record in &mut self.records {
            if record.state == "pending" {
                record.state = "opaque".into();
                record.reason = "recursive by-value nesting".into();
            }
        }
        let decided: Vec<(String, String)> = self
            .records
            .iter()
            .map(|r| {
                (
                    format!("pending:{}", r.gw_name),
                    if r.state == "exact" {
                        format!("record:{}", r.gw_name)
                    } else {
                        format!("opaque:{}", r.gw_name)
                    },
                )
            })
            .collect();
        for code in self.tags.values_mut() {
            for (from, to) in &decided {
                if code == from {
                    *code = to.clone();
                }
            }
        }
        for alias in self.aliases.values_mut() {
            for (from, to) in &decided {
                if alias.code == *from {
                    alias.code = to.clone();
                }
            }
        }
    }

    /// LP64 size/alignment of a type written as tokens
    /// (for sizeof/alignof), or None when unknown.
    fn type_size_tokens(&self, toks: &[Tok]) -> Option<(i64, i64)> {
        if toks.is_empty() {
            return None;
        }
        let seg = self.parse_segment(toks, false);
        if seg.bitfield {
            return None;
        }
        let resolved = self.apply_declarator(&seg, "typedef");
        if resolved.size >= 0 && resolved.align > 0 {
            Some((resolved.size, resolved.align))
        } else {
            None
        }
    }

    /// Compute the LP64 layout of a struct/union body.
    /// `cap` is the packed/#pragma pack alignment cap
    /// (0 = none); `record_aligned` an aligned attribute on
    /// the record itself. Bitfield placement follows the
    /// SysV rule verified against cc: a bitfield sits at
    /// the bit cursor unless it would cross its declared
    /// type's container boundary, packed structs bit-pack.
    fn layout_fields(
        &self,
        kind: &str,
        fields: &[Vec<Tok>],
        cap: i64,
        record_aligned: i64,
        depth: usize,
    ) -> Result<LayoutOut, LayoutErr> {
        if depth > 16 {
            return Err(LayoutErr::Unknown("nested record too deep".into()));
        }
        let mut out = LayoutOut {
            size: 0,
            align: 1,
            infos: Vec::new(),
            parts: Vec::new(),
            exact: true,
            reason: String::new(),
        };
        let mut cursor_bits: i64 = 0;
        let mut max_end_bits: i64 = 0;
        let mut struct_align: i64 = 1;
        let mut used: HashSet<String> = HashSet::new();
        let mut member_count = 0usize;
        for field in fields {
            if field.is_empty() {
                continue;
            }
            // Nested definition member, anonymous or named.
            if field.iter().any(|t| is_pun(t, "{")) {
                let placed = self.layout_nested_member(
                    field,
                    kind,
                    cap,
                    &mut cursor_bits,
                    &mut max_end_bits,
                    &mut struct_align,
                    &mut used,
                    depth,
                )?;
                member_count += placed.members;
                out.infos.extend(placed.infos);
                out.parts.extend(placed.parts);
                if !placed.exact && out.exact {
                    out.exact = false;
                    out.reason = placed.reason;
                }
                continue;
            }
            let segments = split_commas(field);
            let first = self.parse_segment(&segments[0], false);
            for (n, segment) in segments.iter().enumerate() {
                let seg = if n == 0 {
                    clone_segment(&first)
                } else {
                    let mut later = self.parse_segment(segment, true);
                    later.base = first.base.clone();
                    later.is_const = first.is_const;
                    if later.name.is_empty() && !later.bitfield {
                        later.name = segment
                            .iter()
                            .rev()
                            .find(|t| t.kind == "id")
                            .map(|t| t.text.clone())
                            .unwrap_or_default();
                    }
                    later
                };
                if seg.name.is_empty() && !seg.bitfield {
                    return Err(LayoutErr::Unknown("unnamed field".into()));
                }
                member_count += 1;
                if seg.bitfield {
                    self.layout_bitfield(
                        &seg,
                        kind,
                        cap,
                        &mut cursor_bits,
                        &mut max_end_bits,
                        &mut struct_align,
                        &mut used,
                        &mut out,
                    )?;
                    continue;
                }
                let info = self.field_type(&seg)?;
                let mut field_align = info.align;
                if cap > 0 {
                    field_align = field_align.min(cap);
                }
                if seg.attr_packed > 0 {
                    field_align = field_align.min(seg.attr_packed);
                }
                let mut align_contrib = field_align;
                if seg.attr_aligned > 0 {
                    field_align = field_align.max(seg.attr_aligned);
                    align_contrib = align_contrib.max(seg.attr_aligned);
                }
                struct_align = struct_align.max(align_contrib);
                let offset = if kind == "union" {
                    0
                } else {
                    align_up(ceil_div(cursor_bits, 8), field_align)
                };
                if kind == "union" {
                    max_end_bits = max_end_bits.max(info.size * 8);
                } else {
                    cursor_bits = (offset + info.size) * 8;
                    max_end_bits = max_end_bits.max(cursor_bits);
                }
                let mut gw_name = gw_ident(&seg.name);
                while used.contains(&gw_name) {
                    gw_name.push('_');
                }
                used.insert(gw_name.clone());
                if out.exact {
                    match exact_field(&info, offset) {
                        Some(gw_ty) => {
                            out.parts.push(format!("{gw_name}: {gw_ty}"));
                        }
                        None => {
                            out.exact = false;
                            out.reason = info.inexact_reason(&seg.name);
                        }
                    }
                }
                out.infos.push(FieldInfo {
                    name: seg.name.clone(),
                    gw_name,
                    offset,
                    size: info.size,
                    kind: info.kind.clone(),
                    sign: info.sign.clone(),
                    bit_off: -1,
                    bit_width: 0,
                    nested: info.nested.clone(),
                });
            }
        }
        if member_count == 0 {
            return Err(LayoutErr::Unknown(format!("empty {kind}")));
        }
        if record_aligned > 0 {
            struct_align = struct_align.max(record_aligned);
        }
        out.align = struct_align;
        out.size = align_up(ceil_div(max_end_bits, 8), struct_align);
        if kind == "union" {
            out.exact = false;
        }
        Ok(out)
    }

    fn layout_bitfield(
        &self,
        seg: &Segment,
        kind: &str,
        cap: i64,
        cursor_bits: &mut i64,
        max_end_bits: &mut i64,
        struct_align: &mut i64,
        used: &mut HashSet<String>,
        out: &mut LayoutOut,
    ) -> Result<(), LayoutErr> {
        let label = if seg.name.is_empty() { "(unnamed)" } else { &seg.name };
        let width = eval_int_expr(&seg.bit_width, &self.const_vals, Some(self))
            .ok_or_else(|| {
                LayoutErr::Unknown(format!(
                    "field {label} (bitfield width not a constant expression)"
                ))
            })?;
        let container = seg.base.size;
        if container <= 0
            || !(seg.base.code == "int" || seg.base.code == "bool")
            || seg.stars > 0
            || seg.is_array
        {
            return Err(LayoutErr::Unknown(format!(
                "field {label} (bitfield of unsupported type)"
            )));
        }
        if width < 0 || width > container * 8 || (seg.base.code == "bool" && width > 1)
        {
            return Err(LayoutErr::Unknown(format!(
                "field {label} (bitfield width out of range)"
            )));
        }
        if kind == "union" {
            // A union bitfield member occupies its container.
            *max_end_bits = (*max_end_bits).max(container * 8);
            let align = if cap > 0 { container.min(cap) } else { container };
            if !seg.name.is_empty() {
                *struct_align = (*struct_align).max(align);
            }
            if width > 0 && !seg.name.is_empty() {
                let mut gw_name = gw_ident(&seg.name);
                while used.contains(&gw_name) {
                    gw_name.push('_');
                }
                used.insert(gw_name.clone());
                out.infos.push(FieldInfo {
                    name: seg.name.clone(),
                    gw_name,
                    offset: 0,
                    size: container,
                    kind: "int".into(),
                    sign: seg.base.sign.clone(),
                    bit_off: 0,
                    bit_width: width,
                    nested: String::new(),
                });
            }
            if out.exact {
                out.exact = false;
                out.reason = format!("field {label} (bitfield)");
            }
            return Ok(());
        }
        if width == 0 {
            // Zero-width: align the cursor to the container
            // boundary; struct alignment does not rise.
            let unit = if cap > 0 {
                (container * 8).min(cap * 8)
            } else {
                container * 8
            };
            *cursor_bits = align_up(*cursor_bits, unit);
            *max_end_bits = (*max_end_bits).max(*cursor_bits);
            return Ok(());
        }
        let bit_offset = if cap > 0 {
            *cursor_bits
        } else {
            let unit = container * 8;
            if *cursor_bits % unit + width > unit {
                *cursor_bits = align_up(*cursor_bits, unit);
            }
            *cursor_bits
        };
        *cursor_bits = bit_offset + width;
        *max_end_bits = (*max_end_bits).max(*cursor_bits);
        if !seg.name.is_empty() {
            let align = if cap > 0 { container.min(cap) } else { container };
            *struct_align = (*struct_align).max(align);
            let mut gw_name = gw_ident(&seg.name);
            while used.contains(&gw_name) {
                gw_name.push('_');
            }
            used.insert(gw_name.clone());
            out.infos.push(FieldInfo {
                name: seg.name.clone(),
                gw_name,
                offset: bit_offset / 8,
                size: container,
                kind: "int".into(),
                sign: seg.base.sign.clone(),
                bit_off: bit_offset % 8,
                bit_width: width,
                nested: String::new(),
            });
        }
        if out.exact {
            out.exact = false;
            out.reason = format!("field {label} (bitfield)");
        }
        Ok(())
    }

    /// Layout one nested-definition member. Returns the
    /// placed infos/parts and advances the cursor.
    #[allow(clippy::too_many_arguments)]
    fn layout_nested_member(
        &self,
        field: &[Tok],
        kind: &str,
        cap: i64,
        cursor_bits: &mut i64,
        max_end_bits: &mut i64,
        struct_align: &mut i64,
        used: &mut HashSet<String>,
        depth: usize,
    ) -> Result<PlacedMember, LayoutErr> {
        let open = field
            .iter()
            .position(|t| is_pun(t, "{"))
            .ok_or_else(|| LayoutErr::Unknown("nested member".into()))?;
        let head = &field[..open];
        let kw = head
            .iter()
            .position(|t| matches!(t.text.as_str(), "struct" | "union" | "enum"))
            .ok_or_else(|| LayoutErr::Unknown("nested struct/union member".into()))?;
        let inner_kind = head[kw].text.clone();
        let tag = head
            .get(kw + 1)
            .filter(|t| t.kind == "id")
            .map(|t| t.text.clone())
            .unwrap_or_default();
        let end = skip_balanced(field, open, "{", "}");
        let body = &field[open + 1..end.saturating_sub(1)];
        let after = &field[end..];
        let (packed, aligned, _) = parse_attrs(field);
        if inner_kind == "enum" {
            // Enum definition as a field type: int-sized
            // unless the tag is already known.
            let (size, sign) = self
                .enum_info
                .get(&tag)
                .cloned()
                .unwrap_or((4, "s".to_string()));
            let mut placed = PlacedMember {
                infos: Vec::new(),
                parts: Vec::new(),
                exact: true,
                reason: String::new(),
                members: 0,
            };
            for segment in split_commas(after) {
                if segment.is_empty() {
                    continue;
                }
                let seg = self.parse_segment(&segment, true);
                if seg.name.is_empty() {
                    continue;
                }
                placed.members += 1;
                let offset = if kind == "union" {
                    0
                } else {
                    align_up(ceil_div(*cursor_bits, 8), size.min(if cap > 0 { cap } else { size }))
                };
                *struct_align = (*struct_align).max(if cap > 0 { size.min(cap) } else { size });
                if kind == "union" {
                    *max_end_bits = (*max_end_bits).max(size * 8);
                } else {
                    *cursor_bits = (offset + size) * 8;
                    *max_end_bits = (*max_end_bits).max(*cursor_bits);
                }
                let mut gw_name = gw_ident(&seg.name);
                while used.contains(&gw_name) {
                    gw_name.push('_');
                }
                used.insert(gw_name.clone());
                if placed.exact && size == 8 && offset % 8 == 0 {
                    placed.parts.push(format!("{gw_name}: int"));
                } else if placed.exact {
                    placed.exact = false;
                    placed.reason =
                        format!("field {} (field narrower than 8 bytes)", seg.name);
                }
                placed.infos.push(FieldInfo {
                    name: seg.name.clone(),
                    gw_name,
                    offset,
                    size,
                    kind: "int".into(),
                    sign: sign.clone(),
                    bit_off: -1,
                    bit_width: 0,
                    nested: String::new(),
                });
            }
            return Ok(placed);
        }
        let inner_fields = split_fields(body);
        // Anonymous members inherit the outer pack cap; a
        // named nested type keeps its own attributes.
        let declarators: Vec<Vec<Tok>> = split_commas(after)
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let anonymous = declarators.is_empty()
            || (declarators.len() == 1
                && self.parse_segment(&declarators[0], true).name.is_empty()
                && !declarators[0].iter().any(|t| is_pun(t, "*") || is_pun(t, "[")));
        let inner_cap = if anonymous {
            effective_cap(cap, packed)
        } else {
            packed
        };
        let inner = self.layout_fields(&inner_kind, &inner_fields, inner_cap, aligned, depth + 1)?;
        let mut placed = PlacedMember {
            infos: Vec::new(),
            parts: Vec::new(),
            exact: true,
            reason: String::new(),
            members: 0,
        };
        if anonymous {
            let mut field_align = inner.align;
            if cap > 0 {
                field_align = field_align.min(cap);
            }
            *struct_align = (*struct_align).max(field_align);
            let offset = if kind == "union" {
                0
            } else {
                align_up(ceil_div(*cursor_bits, 8), field_align)
            };
            if kind == "union" {
                *max_end_bits = (*max_end_bits).max(inner.size * 8);
            } else {
                *cursor_bits = (offset + inner.size) * 8;
                *max_end_bits = (*max_end_bits).max(*cursor_bits);
            }
            placed.members = 1;
            for mut info in inner.infos {
                info.offset += offset;
                let mut gw_name = info.gw_name.clone();
                while used.contains(&gw_name) {
                    gw_name.push('_');
                }
                used.insert(gw_name.clone());
                info.gw_name = gw_name;
                placed.infos.push(info);
            }
            if inner.exact && inner_kind == "struct" && offset % 8 == 0 {
                // Flattened exact fields keep their names;
                // collisions were renamed above in infos but
                // parts were built with inner names, so only
                // flatten when no rename happened.
                let renamed = placed
                    .infos
                    .iter()
                    .any(|info| info.gw_name != gw_ident(&info.name));
                if renamed {
                    placed.exact = false;
                    placed.reason = "anonymous member field name collision".into();
                } else {
                    placed.parts = inner.parts;
                }
            } else {
                placed.exact = false;
                placed.reason = if inner_kind == "union" {
                    "anonymous union member".into()
                } else if !inner.reason.is_empty() {
                    inner.reason
                } else {
                    "nested struct/union member".into()
                };
            }
            return Ok(placed);
        }
        // Named nested field(s): struct Inner { ... } inner;
        for segment in &declarators {
            let seg = self.parse_segment(segment, true);
            if seg.name.is_empty() {
                continue;
            }
            placed.members += 1;
            let nested_name = if tag.is_empty() {
                String::new()
            } else {
                self.record_by_c(&inner_kind, &tag)
                    .map(|r| r.gw_name.clone())
                    .unwrap_or_else(|| gw_ident(&tag))
            };
            let (size, align, field_kind) = if seg.stars >= 1 {
                (8, 8, "ptr".to_string())
            } else if seg.is_array {
                let mut size = inner.size;
                for count in &seg.array_counts {
                    if count.is_empty() {
                        size = -1;
                        break;
                    }
                    match eval_int_expr(count, &self.const_vals, Some(self)) {
                        Some(n) if size >= 0 && n >= 0 => size *= n,
                        _ => {
                            size = -1;
                            break;
                        }
                    }
                }
                if size < 0 {
                    return Err(LayoutErr::Unknown(format!(
                        "field {} (array size not a constant expression)",
                        seg.name
                    )));
                }
                (size, inner.align, "array".to_string())
            } else {
                (inner.size, inner.align, inner_kind.clone())
            };
            let mut field_align = align;
            if cap > 0 {
                field_align = field_align.min(cap);
            }
            *struct_align = (*struct_align).max(field_align);
            let offset = if kind == "union" {
                0
            } else {
                align_up(ceil_div(*cursor_bits, 8), field_align)
            };
            if kind == "union" {
                *max_end_bits = (*max_end_bits).max(size * 8);
            } else {
                *cursor_bits = (offset + size) * 8;
                *max_end_bits = (*max_end_bits).max(*cursor_bits);
            }
            let mut gw_name = gw_ident(&seg.name);
            while used.contains(&gw_name) {
                gw_name.push('_');
            }
            used.insert(gw_name.clone());
            if placed.exact {
                if field_kind == "ptr" && offset % 8 == 0 {
                    placed.parts.push(format!("{gw_name}: ptr"));
                } else if field_kind == "struct"
                    && inner.exact
                    && offset % 8 == 0
                    && !nested_name.is_empty()
                {
                    placed.parts.push(format!("{gw_name}: {nested_name}"));
                } else {
                    placed.exact = false;
                    placed.reason = if field_kind == "union" {
                        format!("field {} (union {} by value)", seg.name, nested_name)
                    } else if field_kind == "array" {
                        format!("field {} (array by value)", seg.name)
                    } else {
                        format!(
                            "field {} (struct {} has no exact gw layout)",
                            seg.name, nested_name
                        )
                    };
                }
            }
            placed.infos.push(FieldInfo {
                name: seg.name.clone(),
                gw_name,
                offset,
                size,
                kind: field_kind,
                sign: String::new(),
                bit_off: -1,
                bit_width: 0,
                nested: nested_name,
            });
        }
        Ok(placed)
    }

    /// Size/alignment/kind of one non-bitfield field.
    fn field_type(&self, seg: &Segment) -> Result<FieldType, LayoutErr> {
        if let Some(func) = &seg.func {
            let _ = func;
            return Ok(FieldType {
                size: 8,
                align: 8,
                kind: "fn".into(),
                sign: String::new(),
                nested: String::new(),
                nested_exact: false,
                code: func.code.clone(),
            });
        }
        if seg.has_vector {
            return Err(LayoutErr::Unknown(format!(
                "field {} (vector type by value)",
                seg.name
            )));
        }
        if seg.stars >= 1 && !seg.is_array {
            let kind = if seg.stars == 1 && seg.base.is_char && seg.is_const {
                "str"
            } else {
                "ptr"
            };
            return Ok(FieldType {
                size: 8,
                align: 8,
                kind: kind.into(),
                sign: String::new(),
                nested: String::new(),
                nested_exact: false,
                code: kind.into(),
            });
        }
        let base = &seg.base;
        if let Some(name) = base.code.strip_prefix("pending:") {
            let _ = name;
            return Err(LayoutErr::Waiting);
        }
        if seg.is_array {
            let (elem_size, elem_align) = if seg.stars >= 1 {
                (8, 8)
            } else if base.size >= 0 {
                (base.size, base.align)
            } else {
                return Err(self.unknown_field(seg));
            };
            let flexible = seg.array_counts.iter().any(|c| c.is_empty());
            let mut size = elem_size;
            for count in &seg.array_counts {
                if count.is_empty() {
                    size = 0;
                    break;
                }
                match eval_int_expr(count, &self.const_vals, Some(self)) {
                    Some(n) if n >= 0 => size *= n,
                    _ => {
                        return Err(LayoutErr::Unknown(format!(
                            "field {} (array size not a constant expression)",
                            seg.name
                        )))
                    }
                }
            }
            return Ok(FieldType {
                size,
                align: elem_align,
                kind: if flexible { "flex".into() } else { "array".into() },
                sign: String::new(),
                nested: String::new(),
                nested_exact: false,
                code: "array".into(),
            });
        }
        if base.size < 0 {
            return Err(self.unknown_field(seg));
        }
        let (kind, nested) = if base.code == "int" {
            ("int".to_string(), String::new())
        } else if base.code == "bool" {
            ("bool".to_string(), String::new())
        } else if base.code == "float" {
            ("double".to_string(), String::new())
        } else if base.code == "ptr" || base.code == "str" {
            (base.code.clone(), String::new())
        } else if let Some(name) = base
            .code
            .strip_prefix("record:")
            .or_else(|| base.code.strip_prefix("opaque:"))
        {
            ("record".to_string(), name.to_string())
        } else if let Some(name) = base.code.strip_prefix("union:") {
            ("union".to_string(), name.to_string())
        } else if base.code == "array" {
            ("array".to_string(), String::new())
        } else if base.code.starts_with("fn(") {
            ("fn".to_string(), String::new())
        } else if base.code.starts_with("bad:") {
            // Sized but not representable: f32, long double,
            // complex, __int128.
            let kind = if base.code.contains("float (f32)") {
                "float"
            } else {
                "other"
            };
            (kind.to_string(), String::new())
        } else {
            return Err(self.unknown_field(seg));
        };
        let nested_exact = base
            .code
            .strip_prefix("record:")
            .and_then(|name| self.record_by_gw(name))
            .is_some_and(|record| record.state == "exact");
        Ok(FieldType {
            size: base.size,
            align: base.align,
            kind,
            sign: base.sign.clone(),
            nested,
            nested_exact,
            code: base.code.clone(),
        })
    }

    fn unknown_field(&self, seg: &Segment) -> LayoutErr {
        let code = &seg.base.code;
        if code.starts_with("pending:") {
            return LayoutErr::Waiting;
        }
        if let Some(name) = code
            .strip_prefix("record:")
            .or_else(|| code.strip_prefix("union:"))
        {
            if let Some(record) = self.record_by_gw(name) {
                if record.state == "pending" {
                    return LayoutErr::Waiting;
                }
            }
        }
        let reason = if let Some(reason) = code.strip_prefix("bad:") {
            reason.to_string()
        } else if let Some(name) = code.strip_prefix("unknown:") {
            format!("unknown type {name} by value")
        } else if let Some(name) = code.strip_prefix("opaque:") {
            format!("opaque struct {name} by value")
        } else {
            format!("field type {code}")
        };
        LayoutErr::Unknown(format!("field {} ({reason})", seg.name))
    }
}

enum LayoutErr {
    Waiting,
    Unknown(String),
}

struct LayoutOut {
    size: i64,
    align: i64,
    infos: Vec<FieldInfo>,
    parts: Vec<String>,
    exact: bool,
    reason: String,
}

struct PlacedMember {
    infos: Vec<FieldInfo>,
    parts: Vec<String>,
    exact: bool,
    reason: String,
    members: usize,
}

struct FieldType {
    size: i64,
    align: i64,
    kind: String,
    sign: String,
    nested: String,
    nested_exact: bool,
    code: String,
}

impl FieldType {
    fn inexact_reason(&self, name: &str) -> String {
        match self.kind.as_str() {
            "int" => format!("field {name} (field narrower than 8 bytes)"),
            "array" | "flex" => format!("field {name} (array by value)"),
            "union" => format!("field {name} (union {} by value)", self.nested),
            "record" => {
                format!("field {name} (struct {} has no exact gw layout)", self.nested)
            }
            "float" => format!("field {name} (C float (f32) by value)"),
            "other" => {
                let reason = self.code.strip_prefix("bad:").unwrap_or(&self.code);
                format!("field {name} ({reason})")
            }
            _ => format!("field {name} (field type {})", self.code),
        }
    }
}

/// The gw field type when this field occupies exact 8-byte
/// slots at an 8-aligned offset, else None.
fn exact_field(info: &FieldType, offset: i64) -> Option<String> {
    if offset % 8 != 0 {
        return None;
    }
    match info.kind.as_str() {
        "int" if info.size == 8 => Some("int".into()),
        "double" if info.size == 8 => Some("float".into()),
        "ptr" if info.size == 8 => Some("ptr".into()),
        "str" if info.size == 8 => Some("str".into()),
        "record" if info.nested_exact && info.size % 8 == 0 && info.size > 0 => {
            Some(info.nested.clone())
        }
        _ => None,
    }
}

fn clone_segment(seg: &Segment) -> Segment {
    Segment {
        base: seg.base.clone(),
        stars: seg.stars,
        is_array: seg.is_array,
        array_counts: seg.array_counts.clone(),
        is_const: seg.is_const,
        name: seg.name.clone(),
        func: seg.func.clone(),
        bitfield: seg.bitfield,
        bit_width: seg.bit_width.clone(),
        attr_packed: seg.attr_packed,
        attr_aligned: seg.attr_aligned,
        has_vector: seg.has_vector,
    }
}

fn align_up(value: i64, align: i64) -> i64 {
    if align <= 1 {
        value
    } else {
        value.div_euclid(align) * align
            + if value.rem_euclid(align) == 0 { 0 } else { align }
    }
}

fn ceil_div(value: i64, divisor: i64) -> i64 {
    value.div_euclid(divisor) + if value.rem_euclid(divisor) == 0 { 0 } else { 1 }
}

/// The tighter of two alignment caps (0 = none).
fn effective_cap(a: i64, b: i64) -> i64 {
    match (a, b) {
        (0, x) => x,
        (x, 0) => x,
        (x, y) => x.min(y),
    }
}

impl Gen {
    /// Enum body: constants become consts; returns the
    /// (size, sign) the LP64 ABI gives the enum, or
    /// (-1, "") when a value is not a constant expression.
    fn handle_enum_body(&mut self, body: &[Tok]) -> (i64, String) {
        let mut next: i64 = 0;
        let mut known = true;
        let mut min: i64 = 0;
        let mut max: i64 = 0;
        let mut seen = false;
        for part in split_commas(body) {
            if part.is_empty() {
                continue;
            }
            // Attribute tokens after an enumerator are noise.
            let part: Vec<Tok> = part
                .into_iter()
                .filter(|t| t.kind != "attr" && t.kind != "asm")
                .collect();
            let Some(name_tok) = part.first().filter(|t| t.kind == "id") else {
                known = false;
                continue;
            };
            let name = name_tok.text.clone();
            let value = if part.len() >= 2 && is_pun(&part[1], "=") {
                eval_int_expr(&part[2..], &self.const_vals, Some(self))
            } else if part.len() == 1 && known {
                Some(next)
            } else {
                None
            };
            match value {
                Some(value) => {
                    self.add_const(&name, int_literal(value), Some(value));
                    next = value.wrapping_add(1);
                    known = true;
                    if seen {
                        min = min.min(value);
                        max = max.max(value);
                    } else {
                        min = value;
                        max = value;
                        seen = true;
                    }
                }
                None => {
                    self.items.push((
                        format!(
                            "// skipped: enum value not a constant expression: {}",
                            snippet(&part)
                        ),
                        self.cur_origin.clone(),
                    ));
                    known = false;
                }
            }
        }
        if !seen || !known {
            return (-1, String::new());
        }
        // GCC picks int, then unsigned int, then long /
        // unsigned long for the enum type.
        if min >= -2147483648 && max <= 2147483647 {
            (4, "s".to_string())
        } else if min >= 0 && max <= 4294967295 {
            (4, "u".to_string())
        } else if min >= 0 {
            (8, "u".to_string())
        } else {
            (8, "s".to_string())
        }
    }

    /// Register a struct/enum/union definition or forward
    /// declaration. `toks` starts at the struct/enum/union
    /// keyword; `typedef` says an alias follows the body;
    /// `decl_attrs` are layout attributes from before the
    /// keyword. Returns declarator tokens after the body
    /// (variables) for the caller to report.
    fn handle_tag_decl(
        &mut self,
        toks: &[Tok],
        typedef: bool,
        decl_attrs: (i64, i64, bool),
    ) -> Vec<Tok> {
        let kind = toks[0].text.clone();
        let mut i = 1;
        // Attributes may sit between keyword and tag:
        // struct __attribute__((packed)) S { ... }
        let mut head_attrs = decl_attrs;
        while i < toks.len() && toks[i].kind == "attr" {
            let (p, a, v) = parse_attrs(&toks[i..i + 1]);
            head_attrs.0 = effective_cap(head_attrs.0, p);
            head_attrs.1 = head_attrs.1.max(a);
            head_attrs.2 = head_attrs.2 || v;
            i += 1;
        }
        let mut tag = String::new();
        if i < toks.len() && toks[i].kind == "id" {
            tag = toks[i].text.clone();
            i += 1;
        }
        while i < toks.len() && toks[i].kind == "attr" {
            let (p, a, v) = parse_attrs(&toks[i..i + 1]);
            head_attrs.0 = effective_cap(head_attrs.0, p);
            head_attrs.1 = head_attrs.1.max(a);
            head_attrs.2 = head_attrs.2 || v;
            i += 1;
        }
        // Fixed underlying type: enum E : unsigned long { }
        let mut underlying: Option<(i64, String)> = None;
        if kind == "enum" && i < toks.len() && is_pun(&toks[i], ":") {
            let mut words: Vec<String> = Vec::new();
            i += 1;
            while i < toks.len() && toks[i].kind == "id" {
                words.push(toks[i].text.clone());
                i += 1;
            }
            let base = self.resolve_base(&words);
            if base.size > 0 {
                underlying = Some((base.size, base.sign.clone()));
            }
        }
        if i < toks.len() && is_pun(&toks[i], "{") {
            let end = skip_balanced(toks, i, "{", "}");
            let body = &toks[i + 1..end.saturating_sub(1)];
            let after = toks[end..].to_vec();
            match kind.as_str() {
                "enum" => {
                    let (mut size, mut sign) = self.handle_enum_body(body);
                    if let Some((u_size, u_sign)) = underlying {
                        size = u_size;
                        sign = u_sign;
                    }
                    if !tag.is_empty() {
                        self.tags
                            .entry(tag.clone())
                            .or_insert_with(|| "int".into());
                        if size > 0 {
                            self.enum_info.insert(tag.clone(), (size, sign.clone()));
                        }
                    }
                    if typedef {
                        let base = if size > 0 {
                            Res {
                                size,
                                align: size,
                                sign: sign.clone(),
                                note: if size == 8 {
                                    format!("narrow:enum {tag}")
                                } else {
                                    String::new()
                                },
                                ..res("int")
                            }
                        } else {
                            res("int")
                        };
                        self.register_typedef_aliases(&after, &base);
                        if size > 0 {
                            for segment in split_commas(&after) {
                                let seg = self.parse_segment(&segment, true);
                                if seg.stars == 0 && !seg.is_array && !seg.name.is_empty() {
                                    self.enum_info
                                        .insert(seg.name.clone(), (size, sign.clone()));
                                }
                            }
                        }
                    }
                }
                _ => {
                    // struct or union definition.
                    let fields = split_fields(body);
                    let (after_packed, after_aligned, _) = parse_attrs(&after);
                    let packed = effective_cap(head_attrs.0, after_packed);
                    let aligned = head_attrs.1.max(after_aligned);
                    self.scan_nested_records(&fields, self.cur_pack, 0);
                    if typedef {
                        let aliases = split_commas(&after);
                        let mut first_alias = String::new();
                        for segment in &aliases {
                            let seg = self.parse_segment(segment, true);
                            if seg.stars == 0 && !seg.is_array && !seg.name.is_empty() {
                                first_alias = seg.name.clone();
                                break;
                            }
                        }
                        let gw_name = self.register_record(
                            &kind,
                            &tag,
                            &first_alias,
                            fields,
                            self.cur_pack,
                            packed,
                            aligned,
                        );
                        let base = if gw_name.is_empty() {
                            res("ptr")
                        } else if kind == "union" {
                            res(&format!("union:{gw_name}"))
                        } else {
                            res(&format!("pending:{gw_name}"))
                        };
                        self.register_typedef_aliases(&after, &base);
                    } else {
                        self.register_record(
                            &kind,
                            &tag,
                            "",
                            fields,
                            self.cur_pack,
                            packed,
                            aligned,
                        );
                    }
                }
            }
            if typedef {
                Vec::new()
            } else {
                after
            }
        } else {
            // Forward declaration / elaborated type use.
            if !tag.is_empty() {
                match kind.as_str() {
                    "enum" => {
                        self.tags.entry(tag.clone()).or_insert_with(|| "int".into());
                        if let Some(info) = underlying.clone() {
                            self.enum_info.insert(tag.clone(), info);
                        }
                    }
                    "union" => {
                        self.tags
                            .entry(tag.clone())
                            .or_insert_with(|| format!("union:{}", gw_ident(&tag)));
                    }
                    _ => {
                        self.tags
                            .entry(tag.clone())
                            .or_insert_with(|| format!("opaque:{tag}"));
                    }
                }
            }
            let after = toks[i..].to_vec();
            if typedef {
                let base = if tag.is_empty() {
                    bad("anonymous type by value")
                } else if kind == "enum" {
                    match self.enum_info.get(&tag) {
                        Some((size, sign)) => Res {
                            size: *size,
                            align: *size,
                            sign: sign.clone(),
                            ..res("int")
                        },
                        None => res("int"),
                    }
                } else if kind == "union" {
                    self.tags
                        .get(&tag)
                        .map(|code| res(code))
                        .unwrap_or_else(|| res(&format!("union:{}", gw_ident(&tag))))
                } else {
                    self.tags
                        .get(&tag)
                        .map(|code| res(code))
                        .unwrap_or_else(|| res(&format!("opaque:{tag}")))
                };
                self.register_typedef_aliases(&after, &base);
                Vec::new()
            } else {
                after
            }
        }
    }

    /// Register `typedef <base> A, *B, C[N];` aliases.
    fn register_typedef_aliases(&mut self, after: &[Tok], base: &Res) {
        if after.is_empty() {
            return;
        }
        for segment in split_commas(after) {
            if segment.is_empty() {
                continue;
            }
            let mut seg = self.parse_segment(&segment, true);
            // The segment is only a declarator; its "base" is
            // whatever words it carried, so rebuild from the
            // shared base unless it is a function declarator.
            if seg.func.is_none() {
                let name = if seg.name.is_empty() {
                    segment
                        .iter()
                        .rev()
                        .find(|t| t.kind == "id")
                        .map(|t| t.text.clone())
                        .unwrap_or_default()
                } else {
                    seg.name.clone()
                };
                seg.name = name;
                seg.base = base.clone();
                let resolved = self.apply_declarator(&seg, "typedef");
                if !seg.name.is_empty() {
                    self.aliases.entry(seg.name.clone()).or_insert(resolved);
                    // A plain alias of a record/enum also answers
                    // to `struct Alias` style lookups via tags.
                    if seg.stars == 0 && !seg.is_array {
                        if base.code.starts_with("pending:")
                            || base.code.starts_with("record:")
                            || base.code.starts_with("opaque:")
                            || base.code.starts_with("union:")
                            || base.code == "int"
                        {
                            self.tags
                                .entry(seg.name.clone())
                                .or_insert_with(|| base.code.clone());
                        }
                    }
                }
            }
        }
    }

    fn handle_typedef(&mut self, toks: &[Tok]) {
        let toks = strip_linkage(toks);
        // toks[0] == "typedef"
        let rest = &toks[1..];
        if rest.is_empty() {
            return;
        }
        // Layout attributes may precede the type:
        // typedef __attribute__((packed)) struct { } S;
        let mut at = 0;
        while at < rest.len() && rest[at].kind == "attr" {
            at += 1;
        }
        let decl_attrs = parse_attrs(&rest[..at]);
        let rest = &rest[at..];
        if rest.is_empty() {
            return;
        }
        if matches!(rest[0].text.as_str(), "struct" | "enum" | "union") {
            // A body, or a plain tag alias: typedef struct Foo Bar;
            if body_span(rest).is_some()
                || (rest.len() >= 3 && rest[1].kind == "id")
            {
                let after = self.handle_tag_decl(rest, true, decl_attrs);
                let _ = after;
                return;
            }
        }
        let segments = split_commas(rest);
        let first = self.parse_segment(&segments[0], false);
        for (n, segment) in segments.iter().enumerate() {
            if n == 0 {
                if !first.name.is_empty() {
                    let resolved = self.apply_declarator(&first, "typedef");
                    self.aliases.entry(first.name.clone()).or_insert(resolved);
                }
            } else {
                let mut seg = self.parse_segment(segment, true);
                if seg.func.is_none() {
                    seg.base = first.base.clone();
                    seg.is_const = first.is_const;
                    if seg.name.is_empty() {
                        seg.name = segment
                            .iter()
                            .rev()
                            .find(|t| t.kind == "id")
                            .map(|t| t.text.clone())
                            .unwrap_or_default();
                    }
                    if !seg.name.is_empty() {
                        let resolved = self.apply_declarator(&seg, "typedef");
                        self.aliases.entry(seg.name.clone()).or_insert(resolved);
                    }
                }
            }
        }
    }

    fn handle_function(&mut self, decl: &Decl) {
        let toks = strip_linkage(&decl.toks);
        let is_static = toks.iter().any(|t| t.kind == "id" && t.text == "static");
        let is_inline = toks.iter().any(|t| t.kind == "id" && t.text == "inline");
        // Declarator: first identifier directly before '('.
        let mut name_at = None;
        for i in 0..toks.len().saturating_sub(1) {
            if toks[i].kind == "id"
                && is_pun(&toks[i + 1], "(")
                && !TYPE_WORDS.contains(&toks[i].text.as_str())
                && !QUALIFIERS.contains(&toks[i].text.as_str())
                && !STORAGE.contains(&toks[i].text.as_str())
                && !(i > 0
                    && toks[i - 1].kind == "id" && matches!(toks[i - 1].text.as_str(), "struct" | "enum" | "union"))
            {
                name_at = Some(i);
                break;
            }
        }
        let Some(name_at) = name_at else {
            self.skipped("unsupported declaration", toks);
            return;
        };
        let name = toks[name_at].text.clone();
        // An __asm__ label renames the symbol; wrapping the
        // C name would call the wrong function.
        if let Some(label) = toks.iter().find(|t| t.kind == "asm") {
            if label.text != name {
                self.skipped(
                    &format!("asm label renames symbol to {}", label.text),
                    &toks[..=name_at],
                );
                return;
            }
        }
        if decl.definition {
            self.skipped("function definition not wrapped", &toks[..=name_at]);
            return;
        }
        if is_static || is_inline {
            self.skipped("static/inline function has no external symbol", &toks[..=name_at]);
            return;
        }
        // `type (*name(...))(...)`: returns a function pointer.
        if name_at >= 2 && is_pun(&toks[name_at - 1], "*") && is_pun(&toks[name_at - 2], "(") {
            self.skipped("complex declarator", toks);
            return;
        }
        // Drop export/calling macros from the return type
        // (extern SAMPLE_API int f, int SDLCALL f) when a real
        // type remains beside them.
        let ret_toks: Vec<Tok> = {
            let raw = &toks[..name_at];
            let kept: Vec<Tok> = raw
                .iter()
                .filter(|t| {
                    !(t.kind == "id"
                        && is_all_caps_macro(&t.text)
                        && !self.aliases.contains_key(&t.text)
                        && !self.tags.contains_key(&t.text))
                })
                .cloned()
                .collect();
            if kept.iter().any(|t| t.kind == "id") {
                kept
            } else {
                raw.to_vec()
            }
        };
        let ret_seg = self.parse_segment(&ret_toks, false);
        if !ret_seg.name.is_empty() || ret_seg.func.is_some() {
            self.skipped("complex declarator", toks);
            return;
        }
        let ret = self.apply_declarator(&ret_seg, "return");
        let params_open = name_at + 1;
        let params_close = skip_balanced(toks, params_open, "(", ")");
        if params_close == 0 || params_close > toks.len() {
            self.skipped("unsupported declaration", toks);
            return;
        }
        let params = &toks[params_open + 1..params_close - 1];
        // Trailing qualifiers/macros are fine; anything else
        // (a body was handled above) is outside the subset.
        let trailing = &toks[params_close..];
        if trailing.iter().any(|t| is_pun(t, "=")) {
            self.skipped("unsupported declaration", toks);
            return;
        }
        if params.is_empty() {
            self.skipped("unspecified parameters ()", &toks[..=name_at]);
            return;
        }
        // Name rules: the extern symbol cannot be renamed.
        if KEYWORDS.contains(&name.as_str())
            || name.contains('$')
            || name.starts_with("gw_")
            || name.starts_with("gc_")
            || (is_builtin(&name) && !extern_may_shadow(&name))
            || self.record_names.contains(&name)
            || self.const_names.contains(&gw_ident(&name))
            || self.extern_names.contains(&name)
        {
            if self.extern_names.contains(&name) {
                return; // duplicate prototype: first wins, silent
            }
            self.skipped("name reserved in gw", &toks[..=name_at]);
            return;
        }
        let ret_code = self.finalize(&ret.code);
        if let Some(reason) = ret_code.strip_prefix("bad:") {
            self.skipped(&format!("return type: {reason}"), &toks[..=name_at]);
            return;
        }
        if ret_code.starts_with("fn(") {
            self.skipped(
                "return type: function pointer (FFI has no fn return)",
                &toks[..=name_at],
            );
            return;
        }
        if ret_code == "array" {
            self.skipped("return type: array by value", &toks[..=name_at]);
            return;
        }
        let mut param_texts: Vec<String> = Vec::new();
        let mut used: HashSet<String> = HashSet::new();
        let mut variadic = false;
        let void_only = params.len() == 1 && params[0].kind == "id" && params[0].text == "void";
        if !void_only {
            let parts = split_commas(params);
            for (idx, part) in parts.iter().enumerate() {
                if part.len() == 1 && is_pun(&part[0], "...") {
                    if idx + 1 != parts.len() {
                        self.skipped("misplaced ...", &toks[..=name_at]);
                        return;
                    }
                    variadic = true;
                    continue;
                }
                if part.is_empty() {
                    self.skipped("unsupported parameter", &toks[..=name_at]);
                    return;
                }
                let seg = self.parse_segment(part, false);
                let resolved = self.apply_declarator(&seg, "param");
                let code = self.finalize(&resolved.code);
                if let Some(reason) = code.strip_prefix("bad:") {
                    self.skipped(
                        &format!("parameter type: {reason}"),
                        &toks[..=name_at],
                    );
                    return;
                }
                if code == "void" || code == "array" {
                    self.skipped("parameter type: void/array by value", &toks[..=name_at]);
                    return;
                }
                let raw_name = if seg.name.is_empty() {
                    format!("arg{idx}")
                } else {
                    seg.name.clone()
                };
                let mut param_name = gw_ident(&raw_name);
                while used.contains(&param_name) {
                    param_name.push('_');
                }
                used.insert(param_name.clone());
                let gw_ty = code.strip_prefix("record:").unwrap_or(&code);
                param_texts.push(format!("{param_name}: {gw_ty}"));
            }
        }
        if variadic {
            if param_texts.is_empty() {
                self.skipped("variadic with no fixed parameter", &toks[..=name_at]);
                return;
            }
            param_texts.push("...args: ptr".to_string());
        }
        if let Some((kind, c_type)) = ret.note.split_once(':') {
            let note = if kind == "narrow" {
                format!("// note: C return type {c_type} narrowed to gw int")
            } else {
                format!("// note: C return type {c_type} read as signed gw int")
            };
            self.items.push((note, self.cur_origin.clone()));
        }
        let lib = if self.lib.is_empty() || !decl.lib_ok {
            String::new()
        } else {
            format!("\"{}\" ", self.lib)
        };
        let ret_text = if ret_code == "void" {
            String::new()
        } else {
            let gw_ty = ret_code.strip_prefix("record:").unwrap_or(&ret_code);
            format!(" -> {gw_ty}")
        };
        self.extern_names.insert(name.clone());
        self.items.push((
            format!("extern {lib}fn {name}({}){ret_text}", param_texts.join(", ")),
            self.cur_origin.clone(),
        ));
    }

    fn handle_decl(&mut self, decl: &Decl, phase_types: bool) {
        self.cur_origin = decl.origin.clone();
        self.cur_lib_ok = decl.lib_ok;
        self.cur_pack = decl.pack;
        if !decl.marker.is_empty() {
            if !phase_types {
                self.items
                    .push((decl.marker.clone(), decl.origin.clone()));
            }
            return;
        }
        let toks = strip_linkage(&decl.toks);
        if toks.is_empty() {
            return;
        }
        // Layout attributes may precede the declaration.
        let mut at = 0;
        while at < toks.len() && toks[at].kind == "attr" {
            at += 1;
        }
        let decl_attrs = parse_attrs(&toks[..at]);
        let toks = &toks[at..];
        if toks.is_empty() {
            return;
        }
        let first = toks[0].text.as_str();
        // Single macro token (e.g. __BEGIN_DECLS): silent.
        if toks.len() == 1 && toks[0].kind == "id" {
            return;
        }
        if matches!(first, "_Static_assert" | "static_assert") {
            return;
        }
        if first == "typedef" {
            if phase_types {
                self.handle_typedef(toks);
            }
            return;
        }
        // `struct S f(void);` / `union U *f(void);` are
        // function declarations, not tag declarations.
        let tag_function = {
            let mut at = 2;
            while at < toks.len() && is_pun(&toks[at], "*") {
                at += 1;
            }
            toks.len() > 2
                && toks[1].kind == "id"
                && at + 1 < toks.len()
                && toks[at].kind == "id"
                && is_pun(&toks[at + 1], "(")
        };
        if matches!(first, "struct" | "enum" | "union")
            && !tag_function
            && (body_span(toks).is_some()
                || toks.len() == 2
                || (toks.len() > 2 && toks[1].kind == "id" && !is_pun(&toks[2], "(")))
        {
            if phase_types {
                let after = self.handle_tag_decl(toks, false, decl_attrs);
                if !after.is_empty() {
                    // Variables declared with the definition.
                    for segment in split_commas(&after) {
                        if segment.is_empty()
                            || segment.iter().all(|t| t.kind == "attr")
                        {
                            continue;
                        }
                        let seg = self.parse_segment(&segment, true);
                        let name = if seg.name.is_empty() {
                            snippet(&segment)
                        } else {
                            seg.name
                        };
                        self.items.push((
                            format!(
                                "// skipped: variable not wrapped (no extern variable form): {name}"
                            ),
                            self.cur_origin.clone(),
                        ));
                    }
                }
            }
            return;
        }
        if phase_types {
            return;
        }
        if matches!(
            first,
            "class" | "template" | "namespace" | "using" | "public" | "private"
                | "protected" | "friend" | "virtual"
        ) {
            self.skipped("C++ declaration", toks);
            return;
        }
        if toks.iter().any(|t| is_pun(t, "(")) {
            self.handle_function(decl);
            return;
        }
        // Variable declaration(s).
        for (n, segment) in split_commas(toks).iter().enumerate() {
            if segment.is_empty() || segment.iter().all(|t| t.kind == "attr") {
                continue;
            }
            let seg = self.parse_segment(segment, n > 0);
            let name = if seg.name.is_empty() {
                segment
                    .iter()
                    .rev()
                    .find(|t| t.kind == "id")
                    .map(|t| t.text.clone())
                    .unwrap_or_else(|| snippet(&segment))
            } else {
                seg.name
            };
            self.items.push((
                format!(
                    "// skipped: variable not wrapped (no extern variable form): {name}"
                ),
                self.cur_origin.clone(),
            ));
        }
    }

    /// One #define value: register a constant when it is a
    /// literal / constant expression. Returns false when the
    /// value may become evaluable later (enum constants).
    fn handle_define(
        &mut self,
        name: &str,
        value: &[Tok],
        last_pass: bool,
        origin: &str,
    ) -> bool {
        if value.is_empty() {
            return true; // include guard / flag macro
        }
        if self.const_names.contains(name) {
            return true;
        }
        // String literal(s).
        if value.iter().all(|t| t.kind == "str") {
            let mut joined = String::new();
            for t in value {
                joined.push_str(&t.text);
            }
            match string_literal(&joined) {
                Some(literal) => self.add_const(name, literal, None),
                None => self.items.push((
                    format!(
                        "// skipped: string constant uses escapes gw strings lack: {name}"
                    ),
                    origin.to_string(),
                )),
            }
            return true;
        }
        // Float literal, optionally negated.
        let (neg, single) = if value.len() == 2 && is_pun(&value[0], "-") {
            (true, Some(&value[1]))
        } else if value.len() == 1 {
            (false, Some(&value[0]))
        } else {
            (false, None)
        };
        if let Some(t) = single {
            if t.kind == "num" && is_float_literal(&t.text) {
                match float_literal(&t.text) {
                    Some(literal) => {
                        let literal = if neg { format!("-{literal}") } else { literal };
                        self.add_const(name, literal, None);
                    }
                    None => self.items.push((
                        format!("// skipped: float constant outside the subset: {name}"),
                        origin.to_string(),
                    )),
                }
                return true;
            }
        }
        if let Some(value) = eval_int_expr(value, &self.const_vals, Some(self)) {
            self.add_const(name, int_literal(value), Some(value));
            return true;
        }
        if !last_pass {
            return false;
        }
        // Only report values that look like attempted constants;
        // type/API macros stay silent.
        let first = &value[0];
        let looks_const = first.kind == "num"
            || first.kind == "chr"
            || (first.kind == "pun" && matches!(first.text.as_str(), "(" | "-" | "~" | "+"))
            || (first.kind == "id"
                && (self.const_vals.contains_key(&first.text)
                    || matches!(
                        first.text.as_str(),
                        "sizeof" | "_Alignof" | "alignof" | "__alignof__"
                    )));
        if looks_const {
            self.items.push((
                format!("// skipped: constant expression outside the subset: {name}"),
                origin.to_string(),
            ));
        }
        true
    }
}

/// Generate the `.gw` wrapper text for a C header source.
/// `source_name` is shown in the header comment (basename),
/// `source_path` anchors relative includes.
pub fn generate(
    source: &str,
    source_name: &str,
    source_path: &str,
    opts: &Options,
) -> String {
    let flat = flatten(source, source_path, opts);
    let mut gen = Gen { lib: opts.lib.clone(), ..Gen::default() };

    // Pass 1: #define constants that evaluate on their own,
    // in order, honouring #undef and redefinition (the
    // latest definition wins, as in the macro table).
    let mut pending: Vec<(String, Vec<Tok>, String)> = Vec::new();
    for directive in &flat.directives {
        match directive {
            Directive::Define(name, value, origin) => {
                pending.retain(|(n, _, _)| n != name);
                if gen.const_names.remove(name) {
                    gen.const_vals.remove(name);
                    gen.consts.retain(|(n, _)| n != name);
                }
                if !gen.handle_define(name, value, false, origin) {
                    pending.push((name.clone(), value.clone(), origin.clone()));
                }
            }
            Directive::Undef(name) => {
                pending.retain(|(n, _, _)| n != name);
                if gen.const_names.remove(name) {
                    gen.const_vals.remove(name);
                    gen.consts.retain(|(n, _)| n != name);
                }
            }
        }
    }
    // Pass 2: typedefs, structs, unions, enums.
    for decl in &flat.decls {
        gen.handle_decl(decl, true);
    }
    gen.decide_records();
    // Pass 3: #defines that needed enum constants or record
    // sizes (sizeof).
    let mut pending = pending;
    loop {
        let before = pending.len();
        pending.retain(|(name, value, origin)| {
            !gen.handle_define(name, value, false, origin)
        });
        if pending.len() == before {
            break;
        }
    }
    for (name, value, origin) in &pending {
        gen.handle_define(name, value, true, origin);
    }
    // Pass 4: prototypes, variables, and the rest, in order.
    for decl in &flat.decls {
        gen.handle_decl(decl, false);
    }

    let mut out = String::new();
    out.push_str(&format!(
        "// Generated by `gw bindgen` from {source_name} -- do not edit by hand.\n"
    ));
    out.push_str(
        "// C header subset (LP64): prototypes, typedefs, enums,\n\
         // #define constants, and exact-layout records become\n\
         // extern decls; sized structs/unions get layout consts\n\
         // and ptr accessors. Anything outside the subset is a\n\
         // `// skipped:` comment. #include is followed (quoted:\n\
         // including file dir then -I; angle: -I, plus system\n\
         // dirs with --include-system); conditionals and macros\n\
         // expand with LP64 Linux predefined macros (-D/-U adjust).\n\
         // ABI: gw int parameter = C long long, int return = C int,\n\
         // float = C double, bool = C int, str = const char *,\n\
         // ptr = void *. Check narrowed-return notes before use.\n",
    );
    let mut used: HashSet<String> = gen.record_names.clone();
    for (name, literal) in &gen.consts {
        let mut gw_name = gw_ident(name);
        while used.contains(&gw_name) {
            gw_name.push('_');
        }
        used.insert(gw_name.clone());
        if literal == "0 - 9223372036854775807 - 1" {
            // i64 minimum has no gw const literal form.
            out.push_str(&format!(
                "// skipped: constant -9223372036854775808 has no gw const literal form: {gw_name}\n"
            ));
        } else {
            out.push_str(&format!("const {gw_name} = {literal}\n"));
        }
    }
    // Names a generated const/helper must not collide with.
    let mut taken: HashSet<String> = used.clone();
    for name in &gen.extern_names {
        taken.insert(name.clone());
    }
    for record in &gen.records {
        print_record(&mut out, record, &mut taken);
    }
    let mut seen_items: HashSet<&str> = HashSet::new();
    let mut current_origin = String::new();
    for (item, origin) in &gen.items {
        if origin != &current_origin {
            if origin.is_empty() {
                out.push_str(&format!("// ---- back in {source_name} ----\n"));
            } else {
                out.push_str(&format!("// ---- from include \"{origin}\" ----\n"));
            }
            current_origin = origin.clone();
        }
        // Repeated declarations print identical skipped/note
        // comments once; include markers always print.
        if (item.starts_with("// skipped:") || item.starts_with("// note:"))
            && !seen_items.insert(item.as_str())
        {
            continue;
        }
        out.push_str(item);
        out.push('\n');
    }
    out
}

/// Print one record: exact record declaration, or layout
/// text + size/align/offset consts + ptr accessors for a
/// sized struct/union, or the opaque skipped comment.
fn print_record(out: &mut String, record: &RecDef, taken: &mut HashSet<String>) {
    if record.state == "opaque" {
        out.push_str(&format!(
            "// skipped: record {} ({}); use ptr\n",
            record.gw_name, record.reason
        ));
        return;
    }
    // Layout comment: name@offset+size, bitfields add
    // #bit-in-byte:width.
    let mut layout = format!(
        "// layout: {} size={} align={} (LP64)",
        record.gw_name, record.size, record.align
    );
    if !record.infos.is_empty() {
        let fields: Vec<String> = record
            .infos
            .iter()
            .map(|info| {
                if info.bit_width > 0 {
                    format!(
                        "{}@{}+{}#{}:{}",
                        info.gw_name, info.offset, info.size, info.bit_off,
                        info.bit_width
                    )
                } else {
                    format!("{}@{}+{}", info.gw_name, info.offset, info.size)
                }
            })
            .collect();
        layout.push_str(&format!("; {}", fields.join(", ")));
    }
    out.push_str(&layout);
    out.push('\n');
    if record.state == "exact" {
        out.push_str(&format!(
            "record {} {{ {} }}\n",
            record.gw_name, record.field_text
        ));
    }
    // Size/align/offset consts, skipped on name collision.
    let mut consts: Vec<(String, i64)> = vec![
        (format!("{}_SIZE", record.gw_name), record.size),
        (format!("{}_ALIGN", record.gw_name), record.align),
    ];
    for info in &record.infos {
        consts.push((
            format!("{}_{}_OFFSET", record.gw_name, info.gw_name),
            info.offset,
        ));
    }
    for (name, value) in consts {
        if taken.contains(&name) || is_builtin(&name) || KEYWORDS.contains(&name.as_str()) {
            out.push_str(&format!(
                "// skipped: layout const {name} (name already used)\n"
            ));
        } else {
            taken.insert(name.clone());
            out.push_str(&format!("const {name} = {value}\n"));
        }
    }
    if record.state == "exact" {
        return;
    }
    // Ptr accessors for scalar/bitfield fields.
    for info in &record.infos {
        print_accessors(out, record, info, taken);
    }
    out.push_str(&format!(
        "// skipped: record {} ({}); use ptr + {}_* accessors\n",
        record.gw_name, record.reason, record.gw_name
    ));
}

fn print_accessors(
    out: &mut String,
    record: &RecDef,
    info: &FieldInfo,
    taken: &mut HashSet<String>,
) {
    let base = format!("{}_{}", record.gw_name, info.gw_name);
    let getter = base.clone();
    let setter = format!("{record}_set_{field}", record = record.gw_name, field = info.gw_name);
    let mut emit = |out: &mut String, name: &str, text: String| {
        if taken.contains(name) || is_builtin(name) || KEYWORDS.contains(&name) {
            out.push_str(&format!(
                "// skipped: accessor {name} (name already used)\n"
            ));
        } else {
            taken.insert(name.to_string());
            out.push_str(&text);
            out.push('\n');
        }
    };
    if info.bit_width > 0 {
        match bitfield_accessors(record, info) {
            Some((get, set)) => {
                emit(out, &getter, get);
                emit(out, &setter, set);
            }
            None => {
                out.push_str(&format!(
                    "// skipped: accessor {getter} (bitfield wider than 63 bits unaligned)\n"
                ));
            }
        }
        return;
    }
    match info.kind.as_str() {
        "int" => {
            emit(out, &getter, int_getter(&getter, info));
            emit(out, &setter, int_setter(&setter, info));
        }
        "bool" => {
            emit(
                out,
                &getter,
                format!(
                    "fn {getter}(p: ptr) -> bool {{ return ptr_read_byte(p, {}) != 0 }}",
                    info.offset
                ),
            );
            emit(
                out,
                &setter,
                format!(
                    "fn {setter}(p: ptr, v: bool) {{ let n = 0; if v {{ n = 1 }}; ptr_write_byte(p, {}, n) }}",
                    info.offset
                ),
            );
        }
        "double" => {
            emit(
                out,
                &getter,
                format!(
                    "fn {getter}(p: ptr) -> float {{ return ptr_read_float(p, {}) }}",
                    info.offset
                ),
            );
            emit(
                out,
                &setter,
                format!(
                    "fn {setter}(p: ptr, v: float) {{ ptr_write_float(p, {}, v) }}",
                    info.offset
                ),
            );
        }
        "ptr" | "str" | "fn" => {
            // char* fields read as ptr: ownership of the
            // pointee is the caller's to know.
            emit(
                out,
                &getter,
                format!(
                    "fn {getter}(p: ptr) -> ptr {{ return ptr_read_ptr(p, {}) }}",
                    info.offset
                ),
            );
            emit(
                out,
                &setter,
                format!(
                    "fn {setter}(p: ptr, v: ptr) {{ ptr_write_ptr(p, {}, v) }}",
                    info.offset
                ),
            );
        }
        "record" | "union" | "array" | "flex" => {
            if !info.nested.is_empty() {
                out.push_str(&format!(
                    "// {base}_ptr: nested {} {} at offset {}\n",
                    info.kind, info.nested, info.offset
                ));
            }
            let name = format!("{base}_ptr");
            emit(
                out,
                &name,
                format!(
                    "fn {name}(p: ptr) -> ptr {{ return ptr_from_int(ptr_to_int(p) + {}) }}",
                    info.offset
                ),
            );
        }
        "float" => {
            out.push_str(&format!(
                "// skipped: accessor {getter} (C float (f32) field; no f32 ptr load)\n"
            ));
        }
        _ => {
            out.push_str(&format!(
                "// skipped: accessor {getter} (field type has no ptr accessor)\n"
            ));
        }
    }
}

/// Little-endian unsigned composition of `size` bytes at
/// `offset` as a gw expression over ptr_read_byte.
fn byte_compose(offset: i64, size: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    for i in 0..size {
        if i == 0 {
            parts.push(format!("ptr_read_byte(p, {})", offset + i));
        } else {
            parts.push(format!(
                "ptr_read_byte(p, {}) * {}",
                offset + i,
                1i64 << (8 * i)
            ));
        }
    }
    parts.join(" + ")
}

fn int_getter(name: &str, info: &FieldInfo) -> String {
    if info.size == 8 {
        return format!(
            "fn {name}(p: ptr) -> int {{ return ptr_read_int(p, {}) }}",
            info.offset
        );
    }
    let raw = byte_compose(info.offset, info.size);
    if info.sign == "s" {
        let threshold = 1i64 << (info.size * 8 - 1);
        let modulus = 1i64 << (info.size * 8);
        format!(
            "fn {name}(p: ptr) -> int {{ let v = {raw}; if v >= {threshold} {{ return v - {modulus} }}; return v }}"
        )
    } else {
        format!("fn {name}(p: ptr) -> int {{ return {raw} }}")
    }
}

fn int_setter(name: &str, info: &FieldInfo) -> String {
    if info.size == 8 {
        return format!(
            "fn {name}(p: ptr, v: int) {{ ptr_write_int(p, {}, v) }}",
            info.offset
        );
    }
    let mut writes: Vec<String> = Vec::new();
    for i in 0..info.size {
        if i == 0 {
            writes.push(format!("ptr_write_byte(p, {}, v & 255)", info.offset));
        } else {
            writes.push(format!(
                "ptr_write_byte(p, {}, (v >> {}) & 255)",
                info.offset + i,
                8 * i
            ));
        }
    }
    format!("fn {name}(p: ptr, v: int) {{ {} }}", writes.join("; "))
}

/// Bitfield getter/setter over the bytes the field spans,
/// or None when the span cannot be composed in one int.
fn bitfield_accessors(record: &RecDef, info: &FieldInfo) -> Option<(String, String)> {
    let getter = format!("{}_{}", record.gw_name, info.gw_name);
    let setter = format!("{}_set_{}", record.gw_name, info.gw_name);
    let width = info.bit_width;
    let shift = info.bit_off;
    let nbytes = (shift + width + 7) / 8;
    if nbytes > 8 || (width == 64 && shift != 0) {
        return None;
    }
    let mask: i64 = if width == 64 { -1 } else { (1i64 << width) - 1 };
    let raw_get = if nbytes == 8 && shift == 0 {
        format!("ptr_read_int(p, {})", info.offset)
    } else if nbytes == 8 {
        format!("(ptr_read_int(p, {}) >> {shift}) & {mask}", info.offset)
    } else if shift == 0 {
        format!("({}) & {mask}", byte_compose(info.offset, nbytes))
    } else {
        format!("(({}) >> {shift}) & {mask}", byte_compose(info.offset, nbytes))
    };
    let get = if info.sign == "s" && width < 64 {
        let threshold = 1i64 << (width - 1);
        let modulus = 1i64 << width;
        format!(
            "fn {getter}(p: ptr) -> int {{ let v = {raw_get}; if v >= {threshold} {{ return v - {modulus} }}; return v }}"
        )
    } else {
        format!("fn {getter}(p: ptr) -> int {{ return {raw_get} }}")
    };
    // Read-modify-write the spanned bytes.
    let set = if nbytes == 8 {
        let clear = if width == 64 {
            "0".to_string()
        } else {
            format!("ptr_read_int(p, {}) & ~({mask} << {shift})", info.offset)
        };
        let insert = if shift == 0 {
            format!("v & {mask}")
        } else {
            format!("(v & {mask}) << {shift}")
        };
        format!(
            "fn {setter}(p: ptr, v: int) {{ ptr_write_int(p, {}, ({clear}) | ({insert})) }}",
            info.offset
        )
    } else {
        let mut writes: Vec<String> = Vec::new();
        for i in 0..nbytes {
            // Bits of the field inside this byte.
            let byte_bit_start = i * 8;
            let lo = (shift - byte_bit_start).max(0);
            let hi = (shift + width - byte_bit_start).min(8);
            if hi <= lo {
                continue;
            }
            let byte_mask = ((1i64 << (hi - lo)) - 1) << lo;
            let value_shift = byte_bit_start + lo - shift;
            let insert = if lo > 0 {
                format!("(v << {lo}) & {byte_mask}")
            } else if value_shift > 0 {
                format!("(v >> {value_shift}) & {byte_mask}")
            } else {
                format!("v & {byte_mask}")
            };
            writes.push(format!(
                "ptr_write_byte(p, {}, (ptr_read_byte(p, {}) & {}) | ({insert}))",
                info.offset + i,
                info.offset + i,
                !byte_mask & 255
            ));
        }
        format!("fn {setter}(p: ptr, v: int) {{ {} }}", writes.join("; "))
    };
    Some((get, set))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
#ifndef SAMPLE_H
#define SAMPLE_H
#include <stddef.h>
#define SAMPLE_INIT_VIDEO 0x00000020u
#define SAMPLE_MAX (1 << 10)
#define SAMPLE_NAME "sample"
#define SAMPLE_PI 3.14159
#define SAMPLE_API
typedef unsigned int sample_flags;
typedef struct SamplePoint { double x; double y; } SamplePoint;
typedef struct SampleWindow SampleWindow;
typedef int (*SampleCmp)(const void *a, const void *b);
enum SampleMode { SAMPLE_FAST, SAMPLE_PRECISE = 4, SAMPLE_SLOW };
extern SAMPLE_API int sample_init(sample_flags flags);
extern const char *sample_error(void);
extern void sample_quit(void);
extern double sample_length(SamplePoint p);
extern SampleWindow *sample_open(const char *title, int w, int h);
extern int sample_printf(const char *fmt, ...);
extern size_t sample_size(void);
extern float sample_ratio(void);
extern int sample_count;
static inline int sample_helper(int x) { return x; }
#endif
"#;

    #[test]
    fn generates_extern_wrapper() {
        let gw = generate(SAMPLE, "sample.h", "sample.h", &Options { lib: "sample".into(), ..Options::default() });
        assert!(gw.contains("const SAMPLE_INIT_VIDEO = 32"), "{gw}");
        assert!(gw.contains("const SAMPLE_MAX = 1024"), "{gw}");
        assert!(gw.contains("const SAMPLE_NAME = \"sample\""), "{gw}");
        assert!(gw.contains("const SAMPLE_PI = 3.14159"), "{gw}");
        assert!(gw.contains("record SamplePoint { x: float, y: float }"), "{gw}");
        assert!(gw.contains("const SAMPLE_FAST = 0"), "{gw}");
        assert!(gw.contains("const SAMPLE_PRECISE = 4"), "{gw}");
        assert!(gw.contains("const SAMPLE_SLOW = 5"), "{gw}");
        assert!(
            gw.contains("extern \"sample\" fn sample_init(flags: int) -> int"),
            "{gw}"
        );
        assert!(
            gw.contains("extern \"sample\" fn sample_error() -> str"),
            "{gw}"
        );
        assert!(gw.contains("extern \"sample\" fn sample_quit()"), "{gw}");
        assert!(
            gw.contains("fn sample_length(p: SamplePoint) -> float"),
            "{gw}"
        );
        assert!(
            gw.contains("fn sample_open(title: str, w: int, h: int) -> ptr"),
            "{gw}"
        );
        assert!(
            gw.contains("fn sample_printf(fmt: str, ...args: ptr) -> int"),
            "{gw}"
        );
        assert!(gw.contains("note: C return type size_t narrowed"), "{gw}");
        assert!(gw.contains("skipped: return type: C float (f32)"), "{gw}");
        assert!(gw.contains("skipped: variable not wrapped"), "{gw}");
        assert!(gw.contains("skipped: function definition"), "{gw}");
    }

    #[test]
    fn macros_conditionals_and_layout() {
        let gw = generate(
            "#define DECL(name) int name(void)\n\
             #define CAT(a, b) a##b\n\
             #define STR(x) #x\n\
             #define VERSION() 3\n\
             #define RECT_SIZE sizeof(struct Rect)\n\
             #define RECT_ALIGN _Alignof(struct Rect)\n\
             #define NAME STR(hello)\n\
             #if defined(NEW_API) && NEW_API\n\
             int demo_new(void);\n\
             #else\n\
             int demo_old(void);\n\
             #endif\n\
             DECL(demo_ping);\n\
             int CAT(demo_, pong)(void);\n\
             struct Rect { int x; int y; int w; int h; };\n\
             union Value { int i; double d; void *p; };\n\
             struct Flags { unsigned a:3; unsigned b:5; int c; };\n\
             struct Packed { char c; long v; } __attribute__((packed));\n\
             #pragma pack(push, 2)\n\
             struct Packed2 { char c; int v; };\n\
             #pragma pack(pop)\n\
             enum Big : unsigned long { BIG_ONE = 1 };\n\
             union Value demo_value(void);\n\
             int demo_asm(void) __asm__(\"demo_renamed\");\n",
            "demo.h",
            "demo.h",
            &Options {
                defines: vec![("NEW_API".into(), Some("1".into()))],
                ..Options::default()
            },
        );
        assert!(gw.contains("const VERSION = 3"), "{gw}");
        assert!(gw.contains("const RECT_SIZE = 16"), "{gw}");
        assert!(gw.contains("const RECT_ALIGN = 4"), "{gw}");
        assert!(gw.contains("const NAME = \"hello\""), "{gw}");
        assert!(gw.contains("extern fn demo_new() -> int"), "{gw}");
        assert!(!gw.contains("demo_old"), "{gw}");
        assert!(gw.contains("extern fn demo_ping() -> int"), "{gw}");
        assert!(gw.contains("extern fn demo_pong() -> int"), "{gw}");
        assert!(
            gw.contains("// layout: Rect size=16 align=4 (LP64); x@0+4, y@4+4, w@8+4, h@12+4"),
            "{gw}"
        );
        assert!(gw.contains("const Rect_SIZE = 16"), "{gw}");
        assert!(gw.contains("fn Rect_x(p: ptr) -> int"), "{gw}");
        assert!(gw.contains("fn Rect_set_x(p: ptr, v: int)"), "{gw}");
        assert!(
            gw.contains("// layout: Value size=8 align=8 (LP64); i@0+4, d@0+8, p@0+8"),
            "{gw}"
        );
        assert!(gw.contains("fn Value_d(p: ptr) -> float"), "{gw}");
        assert!(
            gw.contains("// layout: Flags size=8 align=4 (LP64); a@0+4#0:3, b@0+4#3:5, c@4+4"),
            "{gw}"
        );
        assert!(gw.contains("fn Flags_b(p: ptr) -> int"), "{gw}");
        assert!(
            gw.contains("// layout: Packed size=9 align=1 (LP64); c@0+1, v@1+8"),
            "{gw}"
        );
        assert!(
            gw.contains("// layout: Packed2 size=6 align=2 (LP64); c@0+1, v@2+4"),
            "{gw}"
        );
        assert!(gw.contains("const BIG_ONE = 1"), "{gw}");
        assert!(
            gw.contains("skipped: return type: union Value by value (size 8, align 8)"),
            "{gw}"
        );
        assert!(
            gw.contains("skipped: asm label renames symbol to demo_renamed"),
            "{gw}"
        );
    }

    #[test]
    fn include_resolution_and_no_includes() {
        let dir = std::env::temp_dir().join(format!(
            "gw-bindgen-include-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(
            dir.join("sub/types.h"),
            "#pragma once\n#define FROM_SUB 7\nint sub_fn(void);\n",
        )
        .unwrap();
        let source = "#include \"sub/types.h\"\n#include \"sub/types.h\"\n#include <missing.h>\nint root_fn(void);\n";
        let path = dir.join("root.h");
        let gw = generate(
            source,
            "root.h",
            path.to_str().unwrap(),
            &Options { lib: "demo".into(), ..Options::default() },
        );
        assert!(gw.contains("const FROM_SUB = 7"), "{gw}");
        assert!(
            gw.contains("// ---- from include \"sub/types.h\" ----"),
            "{gw}"
        );
        assert!(
            gw.contains("extern \"demo\" fn sub_fn() -> int"),
            "{gw}"
        );
        assert!(
            gw.contains("skipped by #pragma once"),
            "{gw}"
        );
        assert!(
            gw.contains("// skipped: #include <missing.h> not found"),
            "{gw}"
        );
        assert!(gw.contains("// ---- back in root.h ----"), "{gw}");
        let gw = generate(
            source,
            "root.h",
            path.to_str().unwrap(),
            &Options { no_includes: true, ..Options::default() },
        );
        assert!(
            gw.contains("not followed (--no-includes)"),
            "{gw}"
        );
        assert!(!gw.contains("sub_fn() -> int"), "{gw}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inexact_struct_is_opaque() {
        let gw = generate(
            "struct Rect { int x; int y; };\n\
             int rect_area(struct Rect r);\n\
             int rect_move(struct Rect *r, int dx);\n",
            "rect.h",
            "rect.h",
            &Options::default(),
        );
        assert!(gw.contains("skipped: record Rect"), "{gw}");
        assert!(gw.contains("skipped: return type") || gw.contains("parameter type"), "{gw}");
        assert!(gw.contains("extern fn rect_move(r: ptr, dx: int) -> int"), "{gw}");
    }
}
