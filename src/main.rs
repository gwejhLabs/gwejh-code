mod backend;
mod check;
mod diagnostic;
mod emit;
mod pkg;
mod syntax;
mod tools;
mod wasm;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "Gwejh Code — Linux x86-64
  gw check FILE [--json] [--lib]        check a program or functions only
  gw run FILE [-- ARGS...]              compile and run with program args
  gw test FILE                          run a test file (assert failures exit nonzero)
  gw eval '1 + 2'                       run a snippet, print its last value
  gw build FILE [-o PATH] [--release] [--target aarch64]  build a standalone binary
  gw fmt FILE [--check]                 format a file in place (or check)
  gw lsp                                language server over stdio
  gw pkg init|search [QUERY]|add NAME [SOURCE [VER]]|install|verify|list  packages
  gw emit-c FILE [-o PATH]              emit generated C (cross-compile)
  gw fuzz FILE [N]                      deterministic parse/check mutations
  gw ast FILE                           print the parsed AST as indented text
  gw guide [--mini]                     runnable syntax guide for AI
  gw --licenses                         TinyCC and musl notices

Use - for stdin. Default builds use embedded TinyCC; --release needs cc.";

fn main() -> ExitCode {
    match cli() {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn no_extra(args: &mut impl Iterator<Item = OsString>) -> Result<(), String> {
    match args.next() {
        None => Ok(()),
        Some(arg) => Err(format!(
            "E_CLI unexpected `{}`; see gw --help",
            arg.to_string_lossy()
        )),
    }
}

fn cli() -> Result<u8, String> {
    // Paths may contain bytes that are not valid UTF-8; env::args would panic.
    let mut args = env::args_os().skip(1);
    let Some(action_os) = args.next() else {
        println!("{HELP}");
        return Ok(0);
    };
    let action = action_os.to_str().unwrap_or_default().to_owned();
    match action.as_str() {
        "--help" | "-h" => {
            no_extra(&mut args)?;
            println!("{HELP}");
            return Ok(0);
        }
        "--version" | "-V" => {
            no_extra(&mut args)?;
            println!("Gwejh Code {}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        "guide" => {
            let guide = match (args.next(), args.next()) {
                (None, None) => include_str!("../guide.gw"),
                (Some(arg), None) if arg.to_str() == Some("--mini") => {
                    include_str!("../guide-mini.gw")
                }
                _ => return Err("E_CLI use gw guide [--mini]".into()),
            };
            print!("{guide}");
            return Ok(0);
        }
        "--licenses" => {
            no_extra(&mut args)?;
            println!(
                "TinyCC 0.9.27 (LGPL-2.1+)\n{}\nmusl\n{}",
                include_str!("../vendor/TinyCC.COPYING"),
                include_str!("../vendor/musl.COPYRIGHT")
            );
            return Ok(0);
        }
        "lsp" => { no_extra(&mut args)?; return tools::lsp(); }
        "pkg" => {
            let sub = args.next().and_then(|a| a.to_str().map(str::to_owned)).unwrap_or_default();
            let rest: Vec<String> = args.filter_map(|a| a.to_str().map(str::to_owned)).collect();
            return pkg_command(&sub, &rest);
        }
        "fmt" => {
            let mut check_only = false;
            let mut path = None;
            for arg in args {
                match arg.to_str() {
                    Some("--check") => check_only = true,
                    _ if path.is_none() => path = Some(PathBuf::from(arg)),
                    _ => return Err("E_CLI use gw fmt FILE [--check]".into()),
                }
            }
            let path = path.ok_or("E_CLI use gw fmt FILE [--check]")?;
            let source = fs::read_to_string(&path).map_err(|e| format!("E_IO {e}"))?;
            // Refuse to format what does not parse: never guess.
            syntax::parse_module(&source).map_err(|e| diagnostic::render(&path.to_string_lossy(), &source, e, false))?;
            let formatted = tools::format_source(&source);
            if check_only {
                if formatted != source {
                    eprintln!("{}: not formatted; run gw fmt {}", path.display(), path.display());
                    return Ok(1);
                }
                return Ok(0);
            }
            if formatted != source {
                fs::write(&path, formatted).map_err(|e| format!("E_IO {e}"))?;
            }
            return Ok(0);
        }
        "check" | "run" | "eval" | "build" | "test" | "emit-c" | "fuzz" | "ast" | "signatures" | "wasm" => (),
        _ => {
            return Err(format!(
                "E_CLI unknown command `{}`; see gw --help",
                action_os.to_string_lossy()
            ))
        }
    }
    let rest: Vec<OsString> = args.collect();
    // In JSON mode every check failure, including CLI misuse, is one JSON
    // diagnostic on stderr; pre-scan so flag order does not matter.
    let json_requested =
        action == "check" && rest.iter().any(|arg| arg.to_str() == Some("--json"));
    let cli_error = |input: &Option<OsString>, message: String| -> String {
        if json_requested {
            let file = input
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|| "<cli>".to_owned());
            diagnostic::render(
                &file,
                "",
                syntax::Error::new(0, "E_CLI", message),
                true,
            )
        } else {
            format!("E_CLI {message}")
        }
    };
    let mut input = None;
    let mut output = None;
    let mut release = false;
    let mut target: Option<String> = None;
    let mut json = false;
    let mut library = false;
    let mut program_args: Vec<OsString> = Vec::new();
    let mut args = rest.into_iter();
    while let Some(arg) = args.next() {
        if arg.to_str() == Some("--") && matches!(action.as_str(), "run" | "eval" | "test") {
            program_args = args.collect();
            break;
        }
        match arg.to_str() {
            Some("--release") if action == "build" && !release => release = true,
            Some("--target") if action == "build" && target.is_none() => {
                target = Some(args.next().and_then(|a| a.to_str().map(str::to_owned))
                    .ok_or("E_CLI --target needs a value (aarch64)")?);
            }
            Some("-o") if matches!(action.as_str(),"build"|"emit-c") && output.is_none() => {
                output = Some(PathBuf::from(args.next().ok_or("E_CLI -o needs a path")?));
            }
            Some("--json") if action == "check" && !json => json = true,
            Some("--lib") if action == "check" && !library => library = true,
            _ if action == "fuzz" && input.is_some() && program_args.is_empty() => { program_args.push(arg); }
            _ if input.is_none()
                && (action == "eval"
                    || arg.as_bytes() == b"-"
                    || !arg.as_bytes().starts_with(b"-")) =>
            {
                input = Some(arg);
            }
            _ => {
                return Err(cli_error(
                    &input,
                    format!("unexpected `{}`; see gw --help", arg.to_string_lossy()),
                ))
            }
        }
    }
    let input = match input {
        Some(input) => input,
        None => return Err(cli_error(&None, "missing input; see gw --help".into())),
    };
    let is_stdin = action != "eval" && input.as_bytes() == b"-";
    let file = if action == "eval" {
        "<eval>".to_owned()
    } else if is_stdin {
        "<stdin>".to_owned()
    } else {
        input.to_string_lossy().into_owned()
    };
    let source = match action.as_str() {
        "eval" => input
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| "E_CLI eval source is not valid UTF-8".to_owned()),
        _ if is_stdin => io::read_to_string(io::stdin().lock()).map_err(|e| {
            diagnostic::render(&file, "", syntax::Error::new(0, "E_IO", e.to_string()), json)
        }),
        _ => fs::read_to_string(Path::new(&input)).map_err(|e| {
            diagnostic::render(&file, "", syntax::Error::new(0, "E_IO", e.to_string()), json)
        }),
    }?;
    // Editors may save a UTF-8 BOM; it is not part of the program, and
    // stripping it here keeps every reported column aligned with the text.
    let source = match source.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => source,
    };
    if action == "wasm" {
        let module = syntax::parse_module(&source)
            .map_err(|e| diagnostic::render(&file, &source, e, false))?;
        match wasm::emit_wat(&module) {
            Ok(wat) => print!("{wat}"),
            Err(message) => return Err(format!("E_WASM {message}")),
        }
        return Ok(0);
    }
    if action == "signatures" {
        // Machine-readable signatures for agents: one JSON object
        // per function with parameter/return types and effects.
        let module = syntax::parse_module(&source)
            .map_err(|e| diagnostic::render(&file, &source, e, false))?;
        for function in &module.functions {
            let params: Vec<String> = function
                .args
                .iter()
                .map(|(name, ty)| format!("{{\"name\":\"{name}\",\"type\":\"{ty}\"}}"))
                .collect();
            let needs: Vec<String> =
                function.needs.iter().map(|n| format!("\"{n}\"")).collect();
            println!(
                "{{\"name\":\"{}\",\"async\":{},\"params\":[{}],\"returns\":\"{}\",\"needs\":[{}]}}",
                function.name,
                function.is_async,
                params.join(","),
                function.ret.as_ref().map(|ty| ty.to_string()).unwrap_or_else(|| "void".into()),
                needs.join(",")
            );
        }
        return Ok(0);
    }
    if action == "ast" {
        // One file, parse only: imports are listed, not followed, and
        // the checker does not run. selfhost/parser.gw prints the same
        // text; selfhost/cek.sh diffs the two.
        let module = syntax::parse_module(&source)
            .map_err(|e| diagnostic::render(&file, &source, e, false))?;
        print!("{}", syntax::dump_module(&module));
        return Ok(0);
    }
    if action == "fuzz" {
        let n: usize = program_args.first().and_then(|a| a.to_str()).and_then(|a| a.parse().ok()).unwrap_or(200);
        let bytes = source.as_bytes();
        let mut state: u64 = 0x9e3779b97f4a7c15;
        let mut ok = 0usize; let mut err = 0usize;
        for _ in 0..n {
            state ^= state << 13; state ^= state >> 7; state ^= state << 17;
            let mut m = bytes.to_vec();
            if !m.is_empty() {
                let i = (state as usize) % m.len();
                m[i] = b"{}()[];,=+-*/<>!?:.\n abcdef0123"[(state >> 8) as usize % 31];
            }
            let text = String::from_utf8_lossy(&m);
            match syntax::parse_module(&text) { Ok(_) => ok += 1, Err(_) => err += 1 }
        }
        println!("fuzz {n} mutations: {ok} parsed, {err} rejected, 0 crashes");
        return Ok(0);
    }
    let base_dir = if action == "eval" || is_stdin {
        env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        Path::new(&input)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    let entry_path = if action == "eval" || is_stdin {
        None
    } else {
        Some(PathBuf::from(&input))
    };
    // Repeat run/build of unchanged sources (entry + imports) reuses
    // the cached executable and skips every compiler phase.
    let cache_material = if matches!(action.as_str(), "run" | "build" | "test") && !is_stdin && target.is_none() {
        import_material(&base_dir, &source)
    } else { None };
    if let Some(material) = &cache_material {
        if let Some(cached) = backend::cli_cache_lookup(material, release) {
    if action == "build" {
                let path = match &output {
                    Some(path) => path.clone(),
                    None => PathBuf::from(OsString::from_vec(
                        Path::new(&input).file_name().map(|n| n.as_bytes().to_vec()).unwrap_or_default()
                    )).with_extension(""),
                };
                fs::copy(&cached, backend::guard_output(Path::new(&input), &path)?).map_err(|e| format!("E_IO {e}"))?;
                return Ok(0);
            }
            let status = std::process::Command::new(&cached).args(&program_args).status()
                .map_err(|e| format!("E_RUN {e}"))?;
            let code = status.code().map(|n| n as u8).unwrap_or(1);
            if action == "test" && code == 0 { println!("ok {file}"); }
            return Ok(code);
        }
    }
    let t0 = std::time::Instant::now();
    let loaded = load_program(entry_path, &file, source, &base_dir)
        .map_err(|e| diagnostic::render_map(&e.0, e.1, json))?;
    let mut functions = loaded.functions;
    if library && !functions.iter().any(|f| f.name == "main") {
        functions.push(syntax::Function {
            name: "main".into(),
            type_params: Vec::new(),
            args: Vec::new(),
            defaults: Vec::new(),
            variadic: false,
            body: Vec::new(),
            ret: None,
            is_async: false,
            needs: Vec::new(),
            pos: 0,
        });
    }
    if env::var_os("GW_TIMING").is_some() { eprintln!("load {:?}", t0.elapsed()); }
    let t1 = std::time::Instant::now();
    let types = check::check(&functions, &loaded.records, &loaded.enums, &loaded.consts, &loaded.externs)
        .map_err(|e| diagnostic::render_map(&loaded.map, e, json))?;
    if action == "check" {
        if json {
            println!("{{\"ok\":true}}");
        }
        return Ok(0);
    }
    let basename: Vec<u8> = if action == "eval" || is_stdin {
        file.as_bytes().to_vec()
    } else {
        Path::new(&input)
            .file_name()
            .map(|name| name.as_bytes().to_vec())
            .unwrap_or_else(|| file.as_bytes().to_vec())
    };
    if env::var_os("GW_TIMING").is_some() { eprintln!("check {:?}", t1.elapsed()); }
    let t2 = std::time::Instant::now();
    let (program, libs, ffi) =
        emit::emit(&types.program, &types, &basename, &loaded.map, action == "eval");
    if env::var_os("GW_TIMING").is_some() { eprintln!("emit {:?} cbytes {}", t2.elapsed(), program.len()); }
    if action == "emit-c" {
        match output { Some(path) => fs::write(&path, &program).map_err(|e| format!("E_IO {e}"))?, None => print!("{program}") }
        return Ok(0);
    }
    if action == "build" {
        let path = match output {
            Some(path) => path,
            None if is_stdin => return Err("E_CLI build from stdin needs -o PATH".into()),
            None => PathBuf::from(OsString::from_vec(basename)).with_extension(""),
        };
        match target.as_deref() {
            None => backend::build(&program, Path::new(&input), &path, release, &libs, ffi)?,
            Some("aarch64") => backend::build_aarch64(&program, Path::new(&input), &path, &libs)?,
            Some(other) => return Err(format!("E_CLI unknown target '{other}'; supported: aarch64")),
        }
        if let Some(material) = &cache_material {
            backend::cli_cache_store(material, release, &path);
        }
        Ok(0)
    } else {
        let code = backend::run(&program, &program_args, &libs, ffi, cache_material.as_deref())?;
        if action == "test" && code == 0 {
            println!("ok {file}");
        }
        Ok(code)
    }
}

struct Loaded {
    functions: Vec<syntax::Function>,
    records: Vec<syntax::RecordDecl>,
    enums: Vec<syntax::EnumDecl>,
    consts: Vec<syntax::ConstDecl>,
    externs: Vec<syntax::ExternDecl>,
    map: diagnostic::SourceMap,
}

fn shift_expr(e: &mut syntax::Expr, base: usize) {
    syntax::shift_expr_pos(e, base);
}

#[allow(dead_code)]
fn shift_stmts(stmts: &mut [syntax::Stmt], base: usize) {
    for stmt in stmts {
        syntax::shift_stmt_pos(stmt, base);
    }
}

const STD_QUEUE: &str = r#"
record Queue {
    items: [str],
    head: int = 0,
    fn push(text: str) { self.items = append(self.items, text) }
    fn pop() -> str? {
        if self.head >= len(self.items) { return none }
        let value = self.items[self.head]
        self.head += 1
        if self.head > 1024 && self.head * 2 > len(self.items) {
            self.items = slice(self.items, self.head, len(self.items))
            self.head = 0
        }
        return value
    }
    fn size() -> int = len(self.items) - self.head
    fn empty() -> bool = self.size() == 0
}
fn queue_new() -> Queue = Queue{items: []}
"#;

const STD_SET: &str = r#"
record StrSet {
    items: {str: bool},
    fn add(text: str) { self.items[text] = true }
    fn has(text: str) -> bool = map_has(self.items, text)
    fn del(text: str) -> bool = map_del(self.items, text)
    fn size() -> int = len(self.items)
}
fn set_new() -> StrSet = StrSet{items: {}}
"#;

const STD_HTTP: &str = r#"
// Plain HTTP/1.1 client (no TLS). For HTTPS use the whatGw TLS stack
// or a reverse proxy; this helper refuses https:// URLs clearly.
fn http_get(url: str, timeout_ms: int) -> str! {
    if starts_with(url, "https://") { return err("https not supported by std:http; use TLS stack") }
    if !starts_with(url, "http://") { return err("url must start with http://") }
    let rest = substr(url, 7, len(url) - 7)
    let slash = index_of(rest, "/")
    let hostport = slash < 0 ? rest : substr(rest, 0, slash)
    let path = slash < 0 ? "/" : substr(rest, slash, len(rest) - slash)
    let colon = index_of(hostport, ":")
    let host = colon < 0 ? hostport : substr(hostport, 0, colon)
    let port = colon < 0 ? 80 : int(substr(hostport, colon + 1, len(hostport) - colon - 1))
    if host == "" || port < 1 || port > 65535 { return err("bad host or port") }
    let fd = tcp_connect_timeout(host, port, timeout_ms)
    if fd < 0 { return err("connect failed") }
    let request = "GET " + path + " HTTP/1.1\r\nHost: " + hostport + "\r\nConnection: close\r\nUser-Agent: GwejhCode/0.8\r\n\r\n"
    if tcp_send(fd, bytes(request)) < 0 { tcp_close(fd) return err("send failed") }
    let data = bytes("")
    let deadline = now_ms() + timeout_ms
    while now_ms() < deadline {
        let chunk = tcp_recv_timeout(fd, 65536, 1000)
        if len(chunk) == 0 { break }
        data = data + chunk
        if len(data) > 16777216 { tcp_close(fd) return err("response too large") }
    }
    tcp_close(fd)
    return ok(str(data))
}
"#;

const STD_DB: &str = r#"
// Small persistent key-value database: one JSON object file, written
// atomically with mode 0600. Values are strings; encode numbers/JSON
// yourself when needed. Single writer at a time.
fn db_load(path: str) -> str {
    if !exists(path) { return "{}" }
    let text = read_file(path)
    return json_valid(text) ? text : "{}"
}
fn db_get(path: str, key: str, fallback: str) -> str {
    return json_get_str(db_load(path), key, fallback)
}
fn db_set(path: str, key: str, value: str) -> bool {
    let doc = json_parse(db_load(path))
    if len(doc) == 0 { return false }
    json_set(doc[0], key, json_str(value))
    return write_file_atomic(path, json_stringify(doc[0]), 384)
}
fn db_del(path: str, key: str) -> bool {
    let doc = json_parse(db_load(path))
    if len(doc) == 0 { return false }
    json_set(doc[0], key, json_null())
    return write_file_atomic(path, json_stringify(doc[0]), 384)
}
fn db_keys(path: str) -> [str] { return json_keys(db_load(path)) }
"#;

const STD_HTTPS: &str = r#"
// Native HTTPS client (OpenSSL linked into programs that use it).
// Certificate and hostname verification are always on; there is
// deliberately no insecure option.
fn https_get(url: str, timeout_ms: int, max_bytes: int) -> str! {
    if !starts_with(url, "https://") { return err("url must start with https://") }
    if timeout_ms < 1 || timeout_ms > 120000 { return err("bad timeout") }
    if max_bytes < 1 || max_bytes > 67108864 { return err("bad max_bytes") }
    return https_request("GET", url, "", "", timeout_ms, max_bytes)
}
fn https_post(url: str, body: str, content_type: str, timeout_ms: int, max_bytes: int) -> str! {
    if !starts_with(url, "https://") { return err("url must start with https://") }
    if timeout_ms < 1 || timeout_ms > 120000 { return err("bad timeout") }
    if max_bytes < 1 || max_bytes > 67108864 { return err("bad max_bytes") }
    let headers = "Content-Type: " + content_type + "\r\n"
    return https_request("POST", url, headers, body, timeout_ms, max_bytes)
}
"#;

const STD_TASK: &str = r#"
// Cooperative task queue: named steps run one at a time in FIFO
// order. No threads, no data races; long work should yield by
// splitting into steps. State travels in a record you own.
record TaskQueue {
    names: [str],
    head: int = 0,
    fn push(name: str) { self.names = append(self.names, name) }
    fn next() -> str? {
        if self.head >= len(self.names) { return none }
        let name = self.names[self.head]
        self.head += 1
        return name
    }
    fn pending() -> int = len(self.names) - self.head
}
fn task_queue_new() -> TaskQueue = TaskQueue{names: []}
"#;

fn std_module(path: &str) -> Option<&'static str> {
    match path {
        "std:queue" => Some(STD_QUEUE),
        "std:set" => Some(STD_SET),
        "std:http" => Some(STD_HTTP),
        "std:db" => Some(STD_DB),
        "std:https" => Some(STD_HTTPS),
        "std:task" => Some(STD_TASK),
        _ => None,
    }
}

/// Load the entry source plus every `import "path.gw"` transitively.
/// Imported files may only declare functions and records (and imports);
/// each file is included once, cycles are an error.
fn load_program(
    entry_path: Option<PathBuf>,
    entry_name: &str,
    entry_source: String,
    base_dir: &Path,
) -> Result<Loaded, (diagnostic::SourceMap, syntax::Error)> {
    struct Work {
        path: Option<PathBuf>,
        name: String,
        source: String,
        dir: PathBuf,
        entry: bool,
        import_pos: usize,
    }
    let mut map = diagnostic::SourceMap::default();
    let mut functions = Vec::new();
    let mut records = Vec::new();
    let mut enums = Vec::new();
    let mut consts = Vec::new();
    let mut externs = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<Work> = vec![Work {
        path: entry_path,
        name: entry_name.into(),
        source: entry_source,
        dir: base_dir.to_path_buf(),
        entry: true,
        import_pos: 0,
    }];
    while let Some(work) = stack.pop() {
        if let Some(path) = &work.path {
            let canon = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            if seen.contains(&canon) {
                continue;
            }
            seen.push(canon);
        }
        let base = map
            .segments
            .last()
            .map_or(0, |seg| seg.base + seg.source.len() + 1);
        let source = work
            .source
            .strip_prefix('\u{feff}')
            .map(str::to_owned)
            .unwrap_or(work.source);
        let module = match syntax::parse_module(&source) {
            Ok(module) => module,
            Err(mut e) => {
                e.pos += base;
                map.segments.push(diagnostic::Segment {
                    base,
                    file: work.name,
                    source,
                });
                return Err((map, e));
            }
        };
        if !work.entry
            && (module.top_level || module.functions.iter().any(|f| f.name == "main"))
        {
            map.segments.push(diagnostic::Segment {
                base,
                file: work.name.clone(),
                source,
            });
            return Err((
                map,
                syntax::Error::new(
                    base + work.import_pos,
                    "E_IMPORT",
                    "imported file may only declare functions, records, consts and externs, not top-level statements or main",
                ),
            ));
        }
        // Resolve imports first so a missing file reports at the import.
        let mut children = Vec::new();
        for import in &module.imports {
            if let Some(source) = std_module(&import.path) {
                children.push(Work {
                    dir: work.dir.clone(),
                    path: Some(PathBuf::from(&import.path)),
                    name: import.path.clone(),
                    source: source.into(),
                    entry: false,
                    import_pos: import.pos,
                });
                continue;
            }
            if import.path.starts_with("std:") {
                map.segments.push(diagnostic::Segment {
                    base,
                    file: work.name.clone(),
                    source: source.clone(),
                });
                return Err((
                    map,
                    syntax::Error::new(
                        base + import.pos,
                        "E_IMPORT",
                        format!("unknown std module '{}'; available: std:queue, std:set, std:http, std:db, std:https, std:task", import.path),
                    ),
                ));
            }
            let path = if let Some(pkg) = import.path.strip_prefix("pkg:") {
                // pkg:name/file.gw -> .gw-packages/name/file.gw, searched
                // upward from the importing file (like node_modules).
                let mut dir = work.dir.clone();
                let mut found = None;
                for _ in 0..8 {
                    let candidate = dir.join(".gw-packages").join(pkg);
                    if candidate.is_file() { found = Some(candidate); break; }
                    if !dir.pop() { break; }
                }
                match found {
                    Some(p) => p,
                    None => {
                        map.segments.push(diagnostic::Segment {
                            base, file: work.name.clone(), source: source.clone(),
                        });
                        return Err((map, syntax::Error::new(base + import.pos, "E_IMPORT",
                            format!("package '{}' not found; run gw pkg add", import.path))));
                    }
                }
            } else {
                work.dir.join(&import.path)
            };
            match fs::read_to_string(&path) {
                Ok(child_source) => children.push(Work {
                    dir: path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from(".")),
                    path: Some(path.clone()),
                    name: path.to_string_lossy().into_owned(),
                    source: child_source,
                    entry: false,
                    import_pos: import.pos,
                }),
                Err(e) => {
                    map.segments.push(diagnostic::Segment {
                        base,
                        file: work.name.clone(),
                        source: source.clone(),
                    });
                    return Err((
                        map,
                        syntax::Error::new(
                            base + import.pos,
                            "E_IMPORT",
                            format!("cannot import '{}': {e}", import.path),
                        ),
                    ));
                }
            }
        }
        map.segments.push(diagnostic::Segment {
            base,
            file: work.name,
            source,
        });
        for mut f in module.functions {
            syntax::shift_function_pos(&mut f, base);
            functions.push(f);
        }
        for mut decl in module.records {
            decl.pos += base;
            for default in decl.defaults.iter_mut().flatten() {
                shift_expr(default, base);
            }
            records.push(decl);
        }
        for mut decl in module.enums {
            decl.pos += base;
            enums.push(decl);
        }
        for mut decl in module.consts {
            decl.pos += base;
            shift_expr(&mut decl.value, base);
            consts.push(decl);
        }
        for mut decl in module.externs {
            decl.pos += base;
            externs.push(decl);
        }
        // Push reversed so imports load in written order. A file that
        // imports itself (directly or in a cycle) is already in `seen`
        // by the time it is popped again only if it was loaded; cycles
        // through not-yet-loaded files terminate via the same check
        // because every pop records its canonical path before parsing
        // children are queued behind it.
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    Ok(Loaded { functions, records, enums, consts, externs, map })
}

/// Entry source plus contents of every transitively imported file.
/// Returns None when an import cannot be read (the normal load path
/// then reports the real error) or for std: modules, whose contents
/// are versioned with the compiler and covered by the cache key.
fn import_material(base_dir: &Path, entry_source: &str) -> Option<String> {
    fn scan(dir: &Path, source: &str, out: &mut String, seen: &mut Vec<PathBuf>, depth: usize) -> Option<()> {
        if depth > 32 { return None; }
        out.push_str(source);
        out.push('\0');
        for line in source.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("import \"") else { continue };
            let Some(end) = rest.find('"') else { continue };
            let path = &rest[..end];
            if path.starts_with("std:") { out.push_str(path); out.push('\0'); continue; }
            let full = dir.join(path);
            let canon = fs::canonicalize(&full).ok()?;
            if seen.contains(&canon) { continue; }
            seen.push(canon);
            let child = fs::read_to_string(&full).ok()?;
            scan(full.parent().unwrap_or(dir), &child, out, seen, depth + 1)?;
        }
        Some(())
    }
    let mut out = String::new();
    scan(base_dir, entry_source, &mut out, &mut Vec::new(), 0)?;
    Some(out)
}

fn pkg_command(sub: &str, rest: &[String]) -> Result<u8, String> { pkg::command(sub, rest) }
