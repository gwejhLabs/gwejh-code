//! C header bindgen: `gw bindgen [--lib NAME] FILE.h` turns a
//! practical subset of a C header into Gwejh Code `extern`
//! declarations, records, and constants.
//!
//! Supported subset: function prototypes (including varargs and
//! function-pointer parameters), typedefs (scalar, pointer,
//! struct/enum, and function-pointer aliases), struct
//! definitions whose fields all have an exact Gwejh layout
//! (8-byte integers, `double`, pointers, `const char *`, and
//! nested exact records), enums (values become `const`s), and
//! object-like `#define` constants (integer expressions over
//! literals and earlier constants, float/string/char literals).
//! Comments, include guards, `extern "C"` blocks, attributes,
//! and calling-convention / export macros are skipped over.
//!
//! Anything outside the subset -- variables, function
//! definitions, `static`/`inline` functions, C `float` (f32)
//! by value, unions and inexact structs by value, unknown
//! types by value, K&R `()` prototypes -- is emitted as a
//! `// skipped:` comment naming the reason, never a guess.
//! The generated file is ordinary `.gw`, so `gw check --lib`
//! proves it. The ABI mapping is the one the FFI already has:
//! `int` parameter = C `long long`, `int` return = C `int`,
//! `float` = C `double`, `bool` = C `int`, `str` =
//! `const char *`, `ptr` = `void *`. Returns wider than C
//! `int` (or unsigned) carry a `// note:` line, because the
//! value is narrowed / read as signed.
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
}

/// A resolved C type as a code string: `void`, `int`, `float`,
/// `bool`, `str`, `ptr`, `record:Name`, `fn(T,...)->R`,
/// `unknown:Name`, `opaque:Name`, `union:Name`, `array`, or
/// `bad:reason`. `note` is a return-narrowing note kind
/// (`narrow:<c type>` / `unsigned:<c type>` / ""), `wide`
/// marks an exact 8-byte layout, `is_char` a plain C `char`.
#[derive(Clone, Debug)]
struct Res {
    code: String,
    note: String,
    wide: bool,
    is_char: bool,
}

fn res(code: &str) -> Res {
    Res { code: code.to_string(), note: String::new(), wide: false, is_char: false }
}

fn bad(reason: &str) -> Res {
    res(&format!("bad:{reason}"))
}

#[derive(Clone, Debug)]
struct RecDef {
    gw_name: String,
    /// Field declaration segments (tokens between `;`s).
    fields: Vec<Vec<Tok>>,
    /// "pending" | "exact" | "opaque"
    state: String,
    field_text: String,
    reason: String,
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
    /// Rendered extern lines and skipped comments, in order.
    items: Vec<String>,
    extern_names: HashSet<String>,
    lib: String,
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
    Define(String, Vec<Tok>),
    Undef(String),
}

/// Split the source into object-like #define/#undef items (in
/// order) and the remaining body text. Every other directive
/// (include, ifdef, pragma, ...) is dropped: conditional
/// branches are all parsed and duplicate declarations are
/// de-duplicated, which is the documented subset behaviour.
fn preprocess(src: &str) -> (Vec<Directive>, String) {
    let joined = src.replace("\\\r\n", "").replace("\\\n", "");
    let clean = strip_comments(&joined);
    let mut directives = Vec::new();
    let mut body = String::new();
    for line in clean.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("define") {
                if after.starts_with(|c: char| c.is_whitespace()) {
                    let after = after.trim_start();
                    let name_len = after
                        .chars()
                        .take_while(|&c| is_ident_char(c))
                        .map(|c| c.len_utf8())
                        .sum::<usize>();
                    if name_len > 0 {
                        let name = &after[..name_len];
                        let value = &after[name_len..];
                        // Function-like macro: '(' touches the name.
                        if !value.starts_with('(') {
                            directives.push(Directive::Define(
                                name.to_string(),
                                tokenize(value.trim()),
                            ));
                        }
                    }
                }
            } else if let Some(after) = rest.strip_prefix("undef") {
                if after.starts_with(|c: char| c.is_whitespace()) {
                    let name: String = after
                        .trim_start()
                        .chars()
                        .take_while(|&c| is_ident_char(c))
                        .collect();
                    if !name.is_empty() {
                        directives.push(Directive::Undef(name));
                    }
                }
            }
            body.push('\n');
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    (directives, body)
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

/// Drop attribute / declspec / asm groups and normalize a few
/// GNU spellings, so the declaration parser sees plain C.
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
            i += 1;
            if i < toks.len() && is_pun(&toks[i], "(") {
                i = skip_balanced(toks, i, "(", ")");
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
                decls.push(Decl { toks: std::mem::take(&mut cur), definition: false });
            }
            i += 1;
            continue;
        }
        if is_pun(t, "}") && cur.is_empty() && paren <= 0 {
            i += 1; // stray close of extern "C" / namespace
            continue;
        }
        if is_pun(t, "{") && paren <= 0 && bracket <= 0 {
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
                decls.push(Decl { toks: std::mem::take(&mut cur), definition: true });
            }
            continue;
        }
        cur.push(t.clone());
        i += 1;
    }
    if !cur.is_empty() {
        decls.push(Decl { toks: cur, definition: false });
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

fn snippet(toks: &[Tok]) -> String {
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
        let value = self.or()?;
        if self.pos == self.toks.len() {
            Some(value)
        } else {
            None
        }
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
        let mut value = self.shift()?;
        while self.eat("&") {
            value &= self.shift()?;
        }
        Some(value)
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
            "id" => {
                self.pos += 1;
                self.vals.get(&t.text).copied()
            }
            "pun" if t.text == "(" => {
                // Cast: '(' type-words/stars ')' unary.
                let close = skip_balanced(self.toks, self.pos, "(", ")");
                let inner = &self.toks[self.pos + 1..close.saturating_sub(1)];
                let is_cast = !inner.is_empty()
                    && inner.iter().all(|x| x.kind == "id")
                    && inner.iter().any(|x| x.kind == "id");
                if is_cast && close < self.toks.len() {
                    self.pos = close;
                    return self.unary();
                }
                self.pos += 1;
                let value = self.or()?;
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

fn eval_int_expr(toks: &[Tok], vals: &HashMap<String, i64>) -> Option<i64> {
    if toks.is_empty() {
        return None;
    }
    Expr { toks, pos: 0, vals }.parse()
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
        self.items.push(format!("// skipped: {reason}: {}", snippet(toks)));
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
                return res("int");
            }
            if kind == "union" {
                return res(&format!("union:{tag}"));
            }
            return match self.tags.get(tag) {
                Some(code) => res(code),
                None => res(&format!("unknown:{tag}")),
            };
        }
        if words.len() == 1 {
            let word = words[0].as_str();
            let builtin: Option<Res> = match word {
                "void" => Some(res("void")),
                "bool" | "_Bool" => Some(res("bool")),
                "char" => Some(Res { is_char: true, ..res("int") }),
                "short" | "int" | "signed" => Some(res("int")),
                "unsigned" => Some(Res {
                    note: "unsigned:unsigned int".into(),
                    ..res("int")
                }),
                "u_char" | "uchar" | "u_short" | "ushort" | "u_int" | "uint" => {
                    Some(res("int"))
                }
                "u_long" | "ulong" => Some(Res {
                    note: format!("narrow:{word}"),
                    wide: true,
                    ..res("int")
                }),
                "long" => Some(Res {
                    note: "narrow:long".into(),
                    wide: true,
                    ..res("int")
                }),
                "float" => Some(bad("C float (f32) by value")),
                "double" => Some(Res { wide: true, ..res("float") }),
                "int8_t" | "int16_t" | "int32_t" | "uint8_t" | "uint16_t" | "wchar_t"
                | "char16_t" | "char32_t" | "pid_t" | "mode_t" => Some(res("int")),
                "uint32_t" | "socklen_t" => Some(Res {
                    note: format!("unsigned:{word}"),
                    ..res("int")
                }),
                "int64_t" | "ssize_t" | "ptrdiff_t" | "intptr_t" | "intmax_t" | "off_t"
                | "time_t" | "clock_t" => Some(Res {
                    note: format!("narrow:{word}"),
                    wide: true,
                    ..res("int")
                }),
                "uint64_t" | "size_t" | "uintptr_t" | "uintmax_t" => Some(Res {
                    note: format!("narrow:{word}"),
                    wide: true,
                    ..res("int")
                }),
                "va_list" | "__builtin_va_list" => {
                    Some(Res { wide: true, ..res("ptr") })
                }
                _ => None,
            };
            if let Some(found) = builtin {
                return found;
            }
            if let Some(alias) = self.aliases.get(word) {
                return alias.clone();
            }
            if let Some(code) = self.tags.get(word) {
                return res(code);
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
            return bad("C complex by value");
        }
        if rest.is_empty() {
            if longs == 0 {
                // unsigned [int]
                return Res { note: "unsigned:unsigned int".into(), ..res("int") };
            }
            return Res {
                note: format!("narrow:{joined}"),
                wide: true,
                ..res("int")
            };
        }
        if rest == ["char"] && longs == 0 {
            return Res { is_char: true, ..res("int") };
        }
        if rest == ["short"] && longs == 0 {
            return res("int");
        }
        if rest == ["double"] && longs == 1 {
            return bad("C long double by value");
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
            return format!("bad:opaque struct {name} by value");
        }
        if let Some(name) = code.strip_prefix("union:") {
            return format!("bad:union {name} by value");
        }
        if let Some(name) = code.strip_prefix("pending:") {
            // The tag table carries the decided state.
            if self.tags.values().any(|v| v == &format!("record:{name}")) {
                return format!("record:{name}");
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
    is_const: bool,
    name: String,
    func: Option<Res>,
    bitfield: bool,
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
                wide: true,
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
            return Res { wide: true, ..res("ptr") };
        }
        if seg.bitfield {
            return bad("bitfield");
        }
        if seg.is_array {
            if ctx == "param" {
                if seg.base.is_char && seg.is_const && seg.stars == 0 {
                    return Res { wide: true, ..res("str") };
                }
                return Res { wide: true, ..res("ptr") };
            }
            if ctx == "typedef" {
                return res("array");
            }
            return bad("array by value");
        }
        if seg.stars >= 1 {
            if seg.stars == 1 && seg.base.is_char && seg.is_const {
                return Res { wide: true, ..res("str") };
            }
            return Res { wide: true, ..res("ptr") };
        }
        seg.base.clone()
    }

    /// Parse one declarator segment such as `const char *name`,
    /// `unsigned long`, `int (*cmp)(const void *, const void *)`,
    /// `char buf[64]`, or `Foo`.
    fn parse_segment(&self, toks: &[Tok], name_required: bool) -> Segment {
        let mut seg = Segment {
            base: bad("missing type"),
            stars: 0,
            is_array: false,
            is_const: false,
            name: String::new(),
            func: None,
            bitfield: false,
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
        // Ordinary declarator. Strip an initializer / default.
        let mut end = toks.len();
        let mut depth = 0i32;
        for (i, t) in toks.iter().enumerate() {
            match if t.kind == "pun" { t.text.as_str() } else { "" } {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "=" if depth == 0 => {
                    end = i;
                    break;
                }
                ":" if depth == 0 => seg.bitfield = true,
                _ => {}
            }
        }
        let toks = &toks[..end];
        // Array suffixes.
        let mut core_end = toks.len();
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
                    core_end = open;
                }
                None => break,
            }
        }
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
    fn register_record(&mut self, tag: &str, alias: &str, fields: Vec<Vec<Tok>>) {
        // First definition wins; later ones are conditional
        // branches of the same declaration.
        let key = if !alias.is_empty() { alias } else { tag };
        if key.is_empty() {
            return;
        }
        if self
            .tags
            .get(key)
            .is_some_and(|code| code.starts_with("pending:") || code.starts_with("record:"))
            || (!tag.is_empty()
                && self
                    .tags
                    .get(tag)
                    .is_some_and(|code| {
                        code.starts_with("pending:") || code.starts_with("record:")
                    }))
        {
            return;
        }
        let mut gw_name = gw_ident(key);
        while self.record_names.contains(&gw_name) {
            gw_name.push('_');
        }
        self.record_names.insert(gw_name.clone());
        let code = format!("pending:{gw_name}");
        if !tag.is_empty() {
            self.tags.insert(tag.to_string(), code.clone());
        }
        if !alias.is_empty() {
            self.tags.insert(alias.to_string(), code);
        }
        self.records.push(RecDef {
            gw_name,
            fields,
            state: "pending".into(),
            field_text: String::new(),
            reason: String::new(),
        });
    }

    /// Decide every pending record: exact layout or opaque.
    /// Iterates because a record may nest a later record.
    fn decide_records(&mut self) {
        for _ in 0..=self.records.len() {
            let mut progressed = false;
            for idx in 0..self.records.len() {
                if self.records[idx].state != "pending" {
                    continue;
                }
                let fields = self.records[idx].fields.clone();
                if fields.iter().all(|f| f.is_empty()) {
                    self.records[idx].state = "opaque".into();
                    self.records[idx].reason = "empty struct".into();
                    progressed = true;
                    continue;
                }
                let mut parts: Vec<String> = Vec::new();
                let mut used: HashSet<String> = HashSet::new();
                let mut verdict: Option<Result<String, String>> = None;
                let mut waiting = false;
                for field in &fields {
                    if field.is_empty() {
                        continue;
                    }
                    // Anonymous struct/union member or a nested
                    // definition inside the body.
                    if field.iter().any(|t| is_pun(t, "{")) {
                        verdict = Some(Err("nested struct/union member".into()));
                        break;
                    }
                    // One base type, possibly several declarators.
                    let segments = split_commas(field);
                    let first = self.parse_segment(&segments[0], false);
                    for (n, segment) in segments.iter().enumerate() {
                        let seg = if n == 0 {
                            Segment {
                                base: first.base.clone(),
                                stars: first.stars,
                                is_array: first.is_array,
                                is_const: first.is_const,
                                name: first.name.clone(),
                                func: first.func.clone(),
                                bitfield: first.bitfield,
                            }
                        } else {
                            let mut later = self.parse_segment(segment, true);
                            later.base = first.base.clone();
                            later.is_const = first.is_const;
                            if later.name.is_empty() {
                                later.name = segment
                                    .iter()
                                    .rev()
                                    .find(|t| t.kind == "id")
                                    .map(|t| t.text.clone())
                                    .unwrap_or_default();
                            }
                            later
                        };
                        if seg.name.is_empty() {
                            verdict = Some(Err("unnamed field".into()));
                            break;
                        }
                        let resolved = self.apply_declarator(&seg, "field");
                        if resolved.code.starts_with("pending:") {
                            waiting = true;
                            break;
                        }
                        let code = self.finalize(&resolved.code);
                        let exact = matches!(code.as_str(), "float" | "ptr" | "str")
                            || code.starts_with("record:")
                            || (code == "int" && resolved.wide);
                        if !exact {
                            let why = if let Some(reason) = code.strip_prefix("bad:") {
                                reason.to_string()
                            } else if code == "int" {
                                "field narrower than 8 bytes".to_string()
                            } else {
                                format!("field type {code}")
                            };
                            verdict =
                                Some(Err(format!("field {} ({why})", seg.name)));
                            break;
                        }
                        let mut field_name = gw_ident(&seg.name);
                        while used.contains(&field_name) {
                            field_name.push('_');
                        }
                        used.insert(field_name.clone());
                        let gw_ty = code.strip_prefix("record:").unwrap_or(&code);
                        parts.push(format!("{field_name}: {gw_ty}"));
                    }
                    if verdict.is_some() || waiting {
                        break;
                    }
                }
                if waiting {
                    continue;
                }
                match verdict {
                    Some(Err(reason)) => {
                        self.records[idx].state = "opaque".into();
                        self.records[idx].reason = reason;
                    }
                    _ => {
                        self.records[idx].state = "exact".into();
                        self.records[idx].field_text = parts.join(", ");
                    }
                }
                progressed = true;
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
    }

    fn handle_enum_body(&mut self, body: &[Tok]) {
        let mut next: i64 = 0;
        let mut known = true;
        for part in split_commas(body) {
            if part.is_empty() {
                continue;
            }
            let Some(name_tok) = part.first().filter(|t| t.kind == "id") else {
                known = false;
                continue;
            };
            let name = name_tok.text.clone();
            if part.len() >= 2 && is_pun(&part[1], "=") {
                match eval_int_expr(&part[2..], &self.const_vals) {
                    Some(value) => {
                        self.add_const(&name, int_literal(value), Some(value));
                        next = value.wrapping_add(1);
                        known = true;
                    }
                    None => {
                        self.items.push(format!(
                            "// skipped: enum value not a constant expression: {}",
                            snippet(&part)
                        ));
                        known = false;
                    }
                }
            } else if part.len() == 1 && known {
                self.add_const(&name, int_literal(next), Some(next));
                next = next.wrapping_add(1);
            } else {
                self.items.push(format!(
                    "// skipped: enum value not a constant expression: {}",
                    snippet(&part)
                ));
                known = false;
            }
        }
    }

    /// Register a struct/enum/union definition or forward
    /// declaration. `toks` starts at the struct/enum/union
    /// keyword; `typedef` says an alias follows the body.
    /// Returns declarator tokens after the body (variables or
    /// typedef aliases) for the caller to report/register.
    fn handle_tag_decl(&mut self, toks: &[Tok], typedef: bool) -> Vec<Tok> {
        let kind = toks[0].text.clone();
        let mut i = 1;
        let mut tag = String::new();
        if i < toks.len() && toks[i].kind == "id" {
            tag = toks[i].text.clone();
            i += 1;
        }
        if i < toks.len() && is_pun(&toks[i], "{") {
            let end = skip_balanced(toks, i, "{", "}");
            let body = &toks[i + 1..end.saturating_sub(1)];
            let after = toks[end..].to_vec();
            match kind.as_str() {
                "enum" => {
                    if !tag.is_empty() {
                        self.tags.entry(tag).or_insert_with(|| "int".into());
                    }
                    // Enum constants are collected now; their
                    // skipped comments ride with the items, but
                    // constants print in the const section.
                    let before = self.items.len();
                    self.handle_enum_body(body);
                    let notes: Vec<String> = self.items.drain(before..).collect();
                    self.items.extend(notes);
                    if typedef {
                        self.register_typedef_aliases(&after, &res("int"));
                    }
                }
                "struct" => {
                    let fields: Vec<Vec<Tok>> = body
                        .split(|t| is_pun(t, ";"))
                        .map(|part| part.to_vec())
                        .collect();
                    if typedef {
                        // Alias names follow the body; the first
                        // plain alias names the record.
                        let aliases = split_commas(&after);
                        let mut first_alias = String::new();
                        for segment in &aliases {
                            let seg = self.parse_segment(segment, true);
                            if seg.stars == 0 && !seg.is_array && !seg.name.is_empty() {
                                first_alias = seg.name.clone();
                                break;
                            }
                        }
                        self.register_record(&tag, &first_alias, fields);
                        let base = if !first_alias.is_empty() {
                            self.tags
                                .get(&first_alias)
                                .map(|code| res(code))
                                .unwrap_or_else(|| res("ptr"))
                        } else if !tag.is_empty() {
                            self.tags
                                .get(&tag)
                                .map(|code| res(code))
                                .unwrap_or_else(|| res("ptr"))
                        } else {
                            res("ptr")
                        };
                        self.register_typedef_aliases(&after, &base);
                    } else {
                        self.register_record(&tag, "", fields);
                    }
                }
                _ => {
                    // Union: opaque by value, pointer is ptr.
                    if !tag.is_empty() {
                        self.tags
                            .entry(tag.clone())
                            .or_insert_with(|| format!("union:{tag}"));
                    }
                    if typedef {
                        let base = if tag.is_empty() {
                            bad("anonymous union by value")
                        } else {
                            res(&format!("union:{tag}"))
                        };
                        self.register_typedef_aliases(&after, &base);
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
                    }
                    "union" => {
                        self.tags
                            .entry(tag.clone())
                            .or_insert_with(|| format!("union:{tag}"));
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
                    res("int")
                } else if kind == "union" {
                    res(&format!("union:{tag}"))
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
        if matches!(rest[0].text.as_str(), "struct" | "enum" | "union") {
            // A body, or a plain tag alias: typedef struct Foo Bar;
            if body_span(rest).is_some()
                || (rest.len() >= 3 && rest[1].kind == "id")
            {
                let after = self.handle_tag_decl(rest, true);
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
        if ret_code.starts_with("fn(") || ret_code == "array" {
            self.skipped("return type: function/array by value", &toks[..=name_at]);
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
            self.items.push(note);
        }
        let lib = if self.lib.is_empty() {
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
        self.items.push(format!(
            "extern {lib}fn {name}({}){ret_text}",
            param_texts.join(", ")
        ));
    }

    fn handle_decl(&mut self, decl: &Decl, phase_types: bool) {
        let toks = strip_linkage(&decl.toks);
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
        if matches!(first, "struct" | "enum" | "union")
            && (body_span(toks).is_some()
                || toks.len() == 2
                || (toks.len() > 2 && toks[1].kind == "id" && !is_pun(&toks[2], "(")))
        {
            if phase_types {
                let after = self.handle_tag_decl(toks, false);
                if !after.is_empty() {
                    // Variables declared with the definition.
                    for segment in split_commas(&after) {
                        if segment.is_empty() {
                            continue;
                        }
                        let seg = self.parse_segment(&segment, true);
                        let name = if seg.name.is_empty() {
                            snippet(&segment)
                        } else {
                            seg.name
                        };
                        self.items.push(format!(
                            "// skipped: variable not wrapped (no extern variable form): {name}"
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
            if segment.is_empty() {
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
            self.items.push(format!(
                "// skipped: variable not wrapped (no extern variable form): {name}"
            ));
        }
    }

    /// One #define value: register a constant when it is a
    /// literal / constant expression. Returns false when the
    /// value may become evaluable later (enum constants).
    fn handle_define(&mut self, name: &str, value: &[Tok], last_pass: bool) -> bool {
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
                None => self.items.push(format!(
                    "// skipped: string constant uses escapes gw strings lack: {name}"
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
                    None => self.items.push(format!(
                        "// skipped: float constant outside the subset: {name}"
                    )),
                }
                return true;
            }
        }
        if let Some(value) = eval_int_expr(value, &self.const_vals) {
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
            || (first.kind == "id" && self.const_vals.contains_key(&first.text));
        if looks_const {
            self.items.push(format!(
                "// skipped: constant expression outside the subset: {name}"
            ));
        }
        true
    }
}

/// Generate the `.gw` wrapper text for a C header source.
/// `source_name` is shown in the header comment (basename);
/// `lib` is the optional extern library name.
pub fn generate(source: &str, source_name: &str, lib: &str) -> String {
    let (directives, body) = preprocess(source);
    let toks = clean_tokens(&tokenize(&body));
    let decls = split_decls(&toks);
    let mut gen = Gen { lib: lib.to_string(), ..Gen::default() };

    // Pass 1: #define constants that evaluate on their own,
    // in order, honouring #undef.
    let mut pending: Vec<(String, Vec<Tok>)> = Vec::new();
    for directive in &directives {
        match directive {
            Directive::Define(name, value) => {
                if !gen.handle_define(name, value, false) {
                    pending.push((name.clone(), value.clone()));
                }
            }
            Directive::Undef(name) => {
                pending.retain(|(n, _)| n != name);
                if gen.const_names.remove(name) {
                    gen.const_vals.remove(name);
                    gen.consts.retain(|(n, _)| n != name);
                }
            }
        }
    }
    // Pass 2: typedefs, structs, enums (registers types and
    // enum constants). Skipped comments from enum values are
    // held back so item order stays source order overall:
    // they are emitted before the function items.
    for decl in &decls {
        gen.handle_decl(decl, true);
    }
    gen.decide_records();
    // Pass 3: #defines that needed enum constants.
    let mut pending = pending;
    loop {
        let before = pending.len();
        pending.retain(|(name, value)| !gen.handle_define(name, value, false));
        if pending.len() == before {
            break;
        }
    }
    for (name, value) in &pending {
        gen.handle_define(name, value, true);
    }
    // Pass 4: prototypes, variables, and the rest, in order.
    for decl in &decls {
        gen.handle_decl(decl, false);
    }

    let mut out = String::new();
    out.push_str(&format!(
        "// Generated by `gw bindgen` from {source_name} -- do not edit by hand.\n"
    ));
    out.push_str(
        "// C header subset: prototypes, typedefs, enums, #define\n\
         // constants, and exact-layout records become extern decls.\n\
         // Anything outside the subset is a `// skipped:` comment.\n\
         // #include is not followed: run this on a leaf header.\n\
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
    for record in &gen.records {
        if record.state == "exact" {
            out.push_str(&format!(
                "record {} {{ {} }}\n",
                record.gw_name, record.field_text
            ));
        } else {
            out.push_str(&format!(
                "// skipped: record {} ({}); use ptr\n",
                record.gw_name, record.reason
            ));
        }
    }
    let mut seen_items: HashSet<&str> = HashSet::new();
    for item in &gen.items {
        // Conditional branches repeat declarations; identical
        // skipped/note comments print once.
        if item.starts_with("//") && !seen_items.insert(item.as_str()) {
            continue;
        }
        out.push_str(item);
        out.push('\n');
    }
    out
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
        let gw = generate(SAMPLE, "sample.h", "sample");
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
    fn inexact_struct_is_opaque() {
        let gw = generate(
            "struct Rect { int x; int y; };\n\
             int rect_area(struct Rect r);\n\
             int rect_move(struct Rect *r, int dx);\n",
            "rect.h",
            "",
        );
        assert!(gw.contains("skipped: record Rect"), "{gw}");
        assert!(gw.contains("skipped: return type") || gw.contains("parameter type"), "{gw}");
        assert!(gw.contains("extern fn rect_move(r: ptr, dx: int) -> int"), "{gw}");
    }
}
