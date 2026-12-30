//! gw fmt and gw lsp: editor tooling without new syntax.
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};

/// Format by re-indenting on brace depth. Only leading/trailing
/// whitespace and blank-line runs change, so meaning cannot change.
/// Braces inside strings and comments do not count.
pub fn format_source(source: &str) -> String {
    let mut out = String::new();
    let mut depth: i32 = 0;
    let mut blank = 0;
    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() {
            blank += 1;
            if blank <= 1 && !out.is_empty() { out.push('\n'); }
            continue;
        }
        blank = 0;
        let (opens, closes, starts_close) = brace_delta(line);
        let indent = if starts_close { (depth - 1).max(0) } else { depth.max(0) };
        for _ in 0..indent { out.push_str("    "); }
        out.push_str(line);
        out.push('\n');
        depth = (depth + opens - closes).max(0);
    }
    while out.ends_with("\n\n") { out.pop(); }
    if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); }
    out
}

fn brace_delta(line: &str) -> (i32, i32, bool) {
    let mut opens = 0; let mut closes = 0;
    let mut in_str = false; let mut esc = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc { esc = false; } else if b == b'\\' { esc = true; } else if b == b'"' { in_str = false; }
        } else if b == b'"' { in_str = true; }
        else if b == b'/' && bytes.get(i + 1) == Some(&b'/') { break; }
        else if b == b'{' { opens += 1; }
        else if b == b'}' { closes += 1; }
        i += 1;
    }
    (opens, closes, line.starts_with('}'))
}

// ---------- LSP (stdio, JSON-RPC) ----------
fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
fn json_string(msg: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut at = msg.find(&pat)? + pat.len();
    let bytes = msg.as_bytes();
    while at < bytes.len() && (bytes[at] == b':' || bytes[at].is_ascii_whitespace()) { at += 1; }
    if bytes.get(at) != Some(&b'"') { return None; }
    at += 1;
    let mut out = String::new();
    while at < bytes.len() {
        match bytes[at] {
            b'"' => return Some(out),
            b'\\' => {
                at += 1;
                match bytes.get(at) {
                    Some(b'n') => out.push('\n'), Some(b't') => out.push('\t'),
                    Some(b'r') => out.push('\r'), Some(b'"') => out.push('"'),
                    Some(b'\\') => out.push('\\'), Some(b'/') => out.push('/'),
                    Some(b'u') => {
                        let hex = msg.get(at + 1..at + 5)?;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        // Surrogate pairs: combine when followed by \uXXXX low.
                        if (0xd800..0xdc00).contains(&code) && msg.get(at + 5..at + 7) == Some("\\u") {
                            let lo = u32::from_str_radix(msg.get(at + 7..at + 11)?, 16).ok()?;
                            let c = 0x10000 + ((code - 0xd800) << 10) + (lo - 0xdc00);
                            out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                            at += 10;
                        } else {
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            at += 4;
                        }
                    }
                    _ => return None,
                }
                at += 1;
            }
            _ => {
                let ch_len = msg[at..].chars().next()?.len_utf8();
                out.push_str(&msg[at..at + ch_len]);
                at += ch_len;
            }
        }
    }
    None
}
fn json_id(msg: &str) -> Option<String> {
    let at = msg.find("\"id\"")? + 4;
    let rest = msg[at..].trim_start_matches([':', ' ', '\t']);
    if rest.starts_with('"') {
        json_string(msg, "id").map(|s| format!("\"{}\"", json_escape(&s)))
    } else {
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap_or(rest.len());
        if end == 0 { None } else { Some(rest[..end].to_string()) }
    }
}
fn json_num(msg: &str, key: &str) -> usize {
    let pat = format!("\"{key}\"");
    let Some(at) = msg.find(&pat) else { return 0 };
    let rest = msg[at + pat.len()..].trim_start_matches([':', ' ', '\t']);
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse().unwrap_or(0)
}

const BUILTINS: &[(&str, &str)] = &[
    ("print", "print(values...) — write values separated by spaces"),
    ("len", "len(x) -> int — length of str, bytes, array, or map"),
    ("append", "append(xs, value) — new array/bytes with value added"),
    ("regex_match", "regex_match(pattern, text) -> bool — safe regex, no backtracking"),
    ("regex_find", "regex_find(pattern, text) -> [str] — first match and groups"),
    ("run_cmd", "run_cmd(argv, timeout_ms, max_output) -> (int, str, str) — no shell"),
    ("read_file", "read_file(path) -> str"), ("write_file", "write_file(path, text) -> bool"),
    ("json_parse", "json_parse(text) -> Json!"), ("now_ms", "now_ms() -> int — Unix milliseconds"),
    ("map_has", "map_has(map, key) -> bool"), ("slice", "slice(xs, start, end)"),
    ("contains", "contains(text, part) -> bool"), ("split", "split(text, sep) -> [str]"),
    ("join", "join(parts, sep) -> str"), ("trim", "trim(text) -> str"),
    ("upper", "upper(text) -> str"), ("lower", "lower(text) -> str"),
    ("int", "int(text) -> int"), ("str", "str(value) -> str"), ("float", "float(value) -> float"),
    ("range", "range(n) / range(start, end)"), ("assert", "assert(cond, message)"),
    ("assert_eq", "assert_eq(got, want)"), ("exit", "exit(code)"),
    ("args", "args() -> [str]"), ("env", "env(name) -> str"), ("input", "input() -> str"),
];
const KEYWORDS: &[&str] = &["let", "const", "fn", "record", "enum", "match", "if", "else", "while",
    "for", "in", "return", "break", "continue", "import", "extern", "true", "false", "none",
    "ok", "err", "try", "int", "float", "bool", "str", "bytes", "void"];

fn diagnostics(uri: &str, text: &str) -> String {
    let mut items = Vec::new();
    let result = crate::syntax::parse_module(text).and_then(|module| {
        let mut functions = module.functions;
        if !functions.iter().any(|f| f.name == "main") {
            functions.push(crate::syntax::Function {
                name: "main".into(), type_params: Vec::new(), args: Vec::new(), defaults: Vec::new(),
                variadic: false, body: Vec::new(), ret: None, is_async: false, needs: Vec::new(), pos: 0,
            });
        }
        crate::check::check(&functions, &module.records, &module.enums, &module.consts, &module.externs)
            .map(|_| ())
    });
    if let Err(e) = result {
        let before = &text[..e.pos.min(text.len())];
        let line = before.matches('\n').count();
        let col = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0);
        items.push(format!(
            "{{\"range\":{{\"start\":{{\"line\":{line},\"character\":{col}}},\"end\":{{\"line\":{line},\"character\":{}}}}},\"severity\":1,\"code\":\"{}\",\"source\":\"gwejh-code\",\"message\":\"{}\"}}",
            col + 1, e.code, json_escape(&e.msg)));
    }
    format!("{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":\"{}\",\"diagnostics\":[{}]}}}}",
        json_escape(uri), items.join(","))
}

fn word_at(text: &str, line: usize, character: usize) -> String {
    let Some(l) = text.lines().nth(line) else { return String::new() };
    let chars: Vec<char> = l.chars().collect();
    let mut i = character.min(chars.len());
    while i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') { i -= 1; }
    let start = i;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') { i += 1; }
    chars[start..i].iter().collect()
}

// ---- LSP advanced: occurrences, symbols, semantic tokens ----
// Identifier occurrences outside strings and // comments.
fn occurrences(text: &str, word: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if word.is_empty() { return out; }
    for (line_no, line) in text.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        let mut in_str = false;
        while i < chars.len() {
            if in_str {
                if chars[i] == '\\' { i += 1; } else if chars[i] == '"' { in_str = false; }
                i += 1;
                continue;
            }
            if chars[i] == '"' { in_str = true; i += 1; continue; }
            if chars[i] == '/' && chars.get(i + 1) == Some(&'/') { break; }
            if chars[i].is_alphanumeric() || chars[i] == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') { i += 1; }
                let found: String = chars[start..i].iter().collect();
                if found == word { out.push((line_no, start)); }
                continue;
            }
            i += 1;
        }
    }
    out
}

fn range_json(line: usize, col: usize, len: usize) -> String {
    format!("{{\"start\":{{\"line\":{line},\"character\":{col}}},\"end\":{{\"line\":{line},\"character\":{}}}}}", col + len)
}

fn decl_kind(line: &str) -> Option<(u32, &'static str)> {
    let l = line.trim();
    for (kw, kind) in [("fn ", 12), ("record ", 23), ("enum ", 10), ("const ", 14), ("extern ", 12)] {
        if l.starts_with(kw) { return Some((kind, kw)); }
    }
    None
}

fn decl_name(line: &str) -> Option<(String, usize)> {
    let (.., kw) = decl_kind(line)?;
    let l = line.trim_start();
    let indent = line.len() - l.len();
    let rest = &l[kw.len()..];
    // extern "lib" fn name(...) — skip the library string and fn keyword.
    let rest = if kw == "extern " {
        let after = rest.trim_start();
        let after = after.strip_prefix('"')?;
        let after = after.split_once('"')?.1.trim_start();
        after.strip_prefix("fn ")?
    } else { rest };
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if name.is_empty() { return None; }
    let col = line.find(&name).unwrap_or(indent + kw.len());
    Some((name, col))
}

fn document_symbols(text: &str) -> String {
    let mut items = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        if let (Some((kind, _)), Some((name, col))) = (decl_kind(line), decl_name(line)) {
            items.push(format!(
                "{{\"name\":\"{}\",\"kind\":{kind},\"range\":{},\"selectionRange\":{}}}",
                json_escape(&name),
                range_json(line_no, 0, line.chars().count()),
                range_json(line_no, col, name.chars().count())));
        }
    }
    format!("[{}]", items.join(","))
}

const SEMANTIC_TYPES: &[&str] = &["keyword", "function", "variable", "type", "string", "number", "comment", "parameter"];
fn semantic_tokens(text: &str) -> String {
    // Delta encoding: [deltaLine, deltaStart, length, type, modifiers]
    let mut data: Vec<String> = Vec::new();
    let (mut prev_line, mut prev_col) = (0usize, 0usize);
    let decls: Vec<String> = text.lines().filter_map(|l| decl_name(l).map(|(n, _)| n)).collect();
    for (line_no, line) in text.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let (start, len, ty) = if chars[i] == '"' {
                let start = i;
                i += 1;
                while i < chars.len() && chars[i] != '"' { if chars[i] == '\\' { i += 1; } i += 1; }
                i = (i + 1).min(chars.len());
                (start, i - start, 4)
            } else if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
                let start = i;
                i = chars.len();
                (start, i - start, 6)
            } else if chars[i].is_ascii_digit() {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == '_') { i += 1; }
                (start, i - start, 5)
            } else if chars[i].is_alphanumeric() || chars[i] == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') { i += 1; }
                let word: String = chars[start..i].iter().collect();
                let ty = if KEYWORDS.contains(&word.as_str()) { 0 }
                    else if BUILTINS.iter().any(|(n, _)| *n == word) || decls.contains(&word) { 1 }
                    else if word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) { 3 }
                    else { 2 };
                (start, i - start, ty)
            } else { i += 1; continue; };
            let dline = line_no - prev_line;
            let dcol = if dline == 0 { start - prev_col } else { start };
            data.push(format!("{dline},{dcol},{len},{ty},0"));
            prev_line = line_no;
            prev_col = start;
        }
    }
    format!("{{\"data\":[{}]}}", data.join(","))
}


pub fn lsp() -> Result<u8, String> {
    let stdin = io::stdin();
    let mut reader = io::BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut docs: HashMap<String, String> = HashMap::new();
    let mut shutdown = false;
    loop {
        let mut len = 0usize;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).map_err(|e| e.to_string())? == 0 {
                return Ok(if shutdown { 0 } else { 1 });
            }
            let header = header.trim();
            if header.is_empty() { break; }
            if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        if len == 0 || len > 64 * 1024 * 1024 { return Err("E_LSP bad Content-Length".into()); }
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).map_err(|e| e.to_string())?;
        let msg = String::from_utf8_lossy(&buf).into_owned();
        let method = json_string(&msg, "method").unwrap_or_default();
        let id = json_id(&msg);
        let mut reply: Option<String> = None;
        let mut notify: Option<String> = None;
        match method.as_str() {
            "initialize" => {
                reply = Some(format!("{{\"capabilities\":{{\"textDocumentSync\":1,\"hoverProvider\":true,\"completionProvider\":{{\"triggerCharacters\":[\".\"]}},\"documentFormattingProvider\":true,\"definitionProvider\":true,\"referencesProvider\":true,\"renameProvider\":true,\"documentSymbolProvider\":true,\"semanticTokensProvider\":{{\"legend\":{{\"tokenTypes\":[\"keyword\",\"function\",\"variable\",\"type\",\"string\",\"number\",\"comment\",\"parameter\"],\"tokenModifiers\":[]}},\"full\":true}}}},\"serverInfo\":{{\"name\":\"gwejh-code\",\"version\":\"{}\"}}}}", env!("CARGO_PKG_VERSION")));
            }
            "shutdown" => { shutdown = true; reply = Some("null".into()); }
            "exit" => return Ok(if shutdown { 0 } else { 1 }),
            "textDocument/didOpen" | "textDocument/didChange" => {
                if let (Some(uri), Some(text)) = (json_string(&msg, "uri"), json_string(&msg, "text")) {
                    notify = Some(diagnostics(&uri, &text));
                    docs.insert(uri, text);
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = json_string(&msg, "uri") {
                    docs.remove(&uri);
                    notify = Some(format!("{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":\"{}\",\"diagnostics\":[]}}}}", json_escape(&uri)));
                }
            }
            "textDocument/hover" => {
                let uri = json_string(&msg, "uri").unwrap_or_default();
                let text = docs.get(&uri).cloned().unwrap_or_default();
                let word = word_at(&text, json_num(&msg, "line"), json_num(&msg, "character"));
                let doc = BUILTINS.iter().find(|(n, _)| *n == word).map(|(_, d)| d.to_string())
                    .or_else(|| {
                        text.lines().find(|l| {
                            let l = l.trim();
                            (l.starts_with("fn ") || l.starts_with("record ") || l.starts_with("const "))
                                && l.split_whitespace().nth(1).map(|n| n.trim_end_matches(['(', '{', ':'])) == Some(word.as_str())
                        }).map(|l| l.trim().to_string())
                    });
                reply = Some(match doc {
                    Some(d) => format!("{{\"contents\":{{\"kind\":\"markdown\",\"value\":\"{}\"}}}}", json_escape(&d)),
                    None => "null".into(),
                });
            }
            "textDocument/completion" => {
                let uri = json_string(&msg, "uri").unwrap_or_default();
                let text = docs.get(&uri).cloned().unwrap_or_default();
                let mut items: Vec<String> = Vec::new();
                for k in KEYWORDS { items.push(format!("{{\"label\":\"{k}\",\"kind\":14}}")); }
                for (n, d) in BUILTINS {
                    items.push(format!("{{\"label\":\"{n}\",\"kind\":3,\"detail\":\"{}\"}}", json_escape(d)));
                }
                for line in text.lines() {
                    let l = line.trim();
                    for kw in ["fn ", "record ", "const ", "enum "] {
                        if let Some(rest) = l.strip_prefix(kw) {
                            if let Some(name) = rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next() {
                                if !name.is_empty() {
                                    items.push(format!("{{\"label\":\"{}\",\"kind\":3}}", json_escape(name)));
                                }
                            }
                        }
                    }
                }
                reply = Some(format!("[{}]", items.join(",")));
            }
            "textDocument/formatting" => {
                let uri = json_string(&msg, "uri").unwrap_or_default();
                let text = docs.get(&uri).cloned().unwrap_or_default();
                let formatted = format_source(&text);
                let lines = text.lines().count() + 1;
                reply = Some(format!("[{{\"range\":{{\"start\":{{\"line\":0,\"character\":0}},\"end\":{{\"line\":{lines},\"character\":0}}}},\"newText\":\"{}\"}}]",
                    json_escape(&formatted)));
            }

            "textDocument/definition" | "textDocument/references" | "textDocument/rename"
            | "textDocument/documentSymbol" | "textDocument/semanticTokens/full" => {
                let uri = json_string(&msg, "uri").unwrap_or_default();
                let text = docs.get(&uri).cloned().unwrap_or_default();
                let word = word_at(&text, json_num(&msg, "line"), json_num(&msg, "character"));
                reply = Some(match method.as_str() {
                    "textDocument/documentSymbol" => document_symbols(&text),
                    "textDocument/semanticTokens/full" => semantic_tokens(&text),
                    "textDocument/definition" => {
                        let mut found = "null".to_string();
                        for (line_no, line) in text.lines().enumerate() {
                            if let Some((name, col)) = decl_name(line) {
                                if name == word {
                                    found = format!("{{\"uri\":\"{}\",\"range\":{}}}",
                                        json_escape(&uri), range_json(line_no, col, name.chars().count()));
                                    break;
                                }
                            }
                        }
                        found
                    }
                    "textDocument/references" => {
                        let items: Vec<String> = occurrences(&text, &word).iter()
                            .map(|(l, c)| format!("{{\"uri\":\"{}\",\"range\":{}}}",
                                json_escape(&uri), range_json(*l, *c, word.chars().count())))
                            .collect();
                        format!("[{}]", items.join(","))
                    }
                    _ => { // rename
                        let new_name = json_string(&msg, "newName").unwrap_or_default();
                        if new_name.is_empty()
                            || !new_name.chars().all(|c| c.is_alphanumeric() || c == '_')
                            || KEYWORDS.contains(&new_name.as_str()) {
                            "null".to_string()
                        } else {
                            let edits: Vec<String> = occurrences(&text, &word).iter()
                                .map(|(l, c)| format!("{{\"range\":{},\"newText\":\"{}\"}}",
                                    range_json(*l, *c, word.chars().count()), json_escape(&new_name)))
                                .collect();
                            format!("{{\"changes\":{{\"{}\":[{}]}}}}", json_escape(&uri), edits.join(","))
                        }
                    }
                });
            }
            _ => { if id.is_some() { reply = Some("null".into()); } }
        }
        if let (Some(id), Some(result)) = (id, reply) {
            let body = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}");
            write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body).map_err(|e| e.to_string())?;
        }
        if let Some(body) = notify {
            write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fmt_idempotent_and_string_safe() {
        let src = "fn main() {\nprint(\"{{\")\nif true {\nprint(1)   \n}\n}\n";
        let once = format_source(src);
        assert_eq!(once, format_source(&once));
        assert!(once.contains("    print(\"{{\")"));
        assert!(once.contains("        print(1)"));
    }

    #[test]
    fn lsp_occurrences_skip_strings_and_comments() {
        let src = "fn count_it(x: int) -> int = x + 1\nfn main() { print(count_it(2)) } // count_it\nlet s = \"count_it\"\n";
        assert_eq!(occurrences(src, "count_it").len(), 2);
        assert!(document_symbols(src).contains("\"count_it\""));
        assert!(semantic_tokens(src).starts_with("{\"data\":["));
    }
}
