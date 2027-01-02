#![deny(warnings)]

mod backend;
mod cheader;
mod check;
mod diagnostic;
mod emit;
mod pkg;
mod syntax;
mod tools;
mod wasm;
mod wit;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(not(unix))]
use std::ffi::OsStr;

/// Non-Unix shim for the two `os::unix::ffi` helpers the CLI uses.
/// Windows paths are not arbitrary bytes, so lossy UTF-8 is the
/// honest conversion; it only feeds flag checks (`-`, `--`) and the
/// file name embedded in runtime diagnostics.
#[cfg(not(unix))]
trait OsStrExt {
    fn as_bytes(&self) -> &[u8];
}
#[cfg(not(unix))]
impl OsStrExt for OsStr {
    fn as_bytes(&self) -> &[u8] {
        // Callers only compare against ASCII flags or copy the
        // bytes for diagnostics; a non-UTF-8 name yields no bytes
        // here instead of panicking (the path itself is untouched).
        match self.to_str() {
            Some(text) => text.as_bytes(),
            None => b"",
        }
    }
}
#[cfg(not(unix))]
trait OsStringExt {
    fn from_vec(bytes: Vec<u8>) -> OsString;
}
#[cfg(not(unix))]
impl OsStringExt for OsString {
    fn from_vec(bytes: Vec<u8>) -> OsString {
        OsString::from(String::from_utf8_lossy(&bytes).into_owned())
    }
}
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PLATFORM_NOTE: &str =
    "Default builds use embedded TinyCC; --release needs cc.";
#[cfg(all(unix, not(all(target_os = "linux", target_arch = "x86_64"))))]
const PLATFORM_NOTE: &str =
    "run/build compile with the system cc (set CC to override); \
     the result is a normal dynamic executable, not a static one.";
#[cfg(windows)]
const PLATFORM_NOTE: &str =
    "run/build compile with MinGW-w64 gcc or clang (set CC to \
     override; MSVC cl is not supported); the result is a normal \
     .exe, not a static one. --target aarch64 needs a Unix host.";
#[cfg(not(any(unix, windows)))]
const PLATFORM_NOTE: &str =
    "On this platform, check/fmt/lsp/wasm/bindgen/emit-c/ast/\
     signatures/guide/pkg work; run/build/test/eval need Linux, \
     macOS, or Windows (E_BUILD).";

const HELP: &str = "Gwejh Code
  gw check FILE [--json] [--lib] [--strict-effects]  check a program or functions only
  gw run FILE [--strict-effects] [--allow=fs,net,env,process] [--allow-fs=DIR] [--allow-net=HOST:PORT] [--sandbox-os] [-- ARGS...]  compile and run with program args (the --allow flags sandbox it: ungranted capabilities, paths, and endpoints are refused, R012; --sandbox-os adds Linux Landlock confinement)
  gw test FILE [--strict-effects] [-- ARGS...]  run a test file (assert failures exit nonzero)
  gw eval '1 + 2' [--strict-effects] [-- ARGS...]  run a snippet, print its last value
  gw build FILE [-o PATH] [--release] [--target aarch64] [--strict-effects]  build a standalone binary
  gw fmt FILE [--check]                 format a file in place (or check)
  gw lsp                                language server over stdio
  gw pkg init|search [QUERY]|add NAME [SOURCE [VER]]|install|verify|list  packages
  gw pkg publish [DIR] --registry PATH  publish a package to a local registry
  gw bindgen [--component] FILE.wit [-o OUT]  WIT to .gw stubs or component WAT
  gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]] [-U NAME] [--include-system] [--no-includes] FILE.h [-o OUT]  C header to extern .gw wrapper
  gw bindgen --validate FILE.wat        structural check of component WAT
  gw emit-c FILE [-o PATH]              emit generated C (cross-compile)
  gw fuzz FILE [N]                      deterministic parse/check mutations
  gw ast FILE                           print the parsed AST as indented text
  gw wasm FILE                          emit WebAssembly text (WAT) to stdout
  gw signatures FILE                    print function signatures as JSON lines
  gw guide [--mini]                     runnable syntax guide for AI
  gw --licenses                         TinyCC and musl notices

Use - for stdin. ";

fn help_text() -> String {
    format!("{HELP}{PLATFORM_NOTE}\n")
}

/// Write CLI output to stdout. Returns `false` when the reader has
/// already closed the pipe (`gw ast FILE | head`): the caller then
/// exits quietly with success instead of panicking on BrokenPipe,
/// which is what `print!`/`println!` do. Other write errors surface
/// as `E_IO`. Shared with `pkg` so every CLI listing behaves alike.
pub(crate) fn write_stdout(text: &str) -> Result<bool, String> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(e) => Err(format!("E_IO {e}")),
    }
}

/// Best-effort stderr line: a closed stderr pipe must not panic either.
fn write_stderr(text: &str) {
    let mut out = io::stderr().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

fn main() -> ExitCode {
    match cli() {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            write_stderr(&format!("{message}\n"));
            ExitCode::FAILURE
        }
    }
}

/// One `--allow` value folded into the granted set. Anything
/// but a comma list of fs/net/env/process (or none alone)
/// is E_CLI: a typo must refuse the run, never widen or
/// silently drop the grant. `none` combined with a grant, in
/// either order or in one list, is refused the same way.
fn allow_add(
    granted: &mut Vec<&'static str>,
    allow_none: &mut bool,
    spec: &str,
    fs_restricted: bool,
    net_restricted: bool,
) -> Result<(), String> {
    if spec.is_empty() {
        return Err("--allow needs a value (fs,net,env,process or none)".into());
    }
    if spec == "none" {
        if !granted.is_empty() {
            return Err("--allow=none cannot be combined with granted capabilities".into());
        }
        *allow_none = true;
        return Ok(());
    }
    for part in spec.split(',') {
        if part == "none" {
            return Err("--allow=none cannot be combined with granted capabilities".into());
        }
        let cap = match part {
            "fs" => "fs",
            "net" => "net",
            "env" => "env",
            "process" => "process",
            _ => return Err(format!(
                "unknown capability '{part}' in --allow; supported: fs, net, env, process, none"
            )),
        };
        if cap == "fs" && fs_restricted {
            return Err(
                "--allow=fs cannot be combined with --allow-fs=DIR; use --allow-fs=DIR alone to restrict fs"
                    .into(),
            );
        }
        if cap == "net" && net_restricted {
            return Err(
                "--allow=net cannot be combined with --allow-net=HOST:PORT; use --allow-net=HOST:PORT alone to restrict net"
                    .into(),
            );
        }
        if *allow_none {
            return Err("--allow=none cannot be combined with granted capabilities".into());
        }
        if !granted.contains(&cap) {
            granted.push(cap);
        }
    }
    Ok(())
}


/// One `--allow-fs=DIR` value: grants fs restricted to DIR
/// (repeatable; the canonical path must lie under a granted
/// root). A relative DIR is absolutized against the
/// compiler's working directory, which the program
/// inherits. Empty or control-character paths are E_CLI,
/// and unrestricted `--allow=fs` or `--allow=none` cannot
/// be combined with it, in either order.
fn allow_fs_add(
    granted: &mut Vec<&'static str>,
    allow_none: bool,
    roots: &mut Vec<String>,
    spec: &str,
) -> Result<(), String> {
    if spec.is_empty() {
        return Err("--allow-fs needs a path value (for example --allow-fs=.)".into());
    }
    if spec.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
        return Err("--allow-fs path contains a control character".into());
    }
    if allow_none {
        return Err("--allow=none cannot be combined with granted capabilities".into());
    }
    if granted.contains(&"fs") && roots.is_empty() {
        return Err(
            "--allow=fs cannot be combined with --allow-fs=DIR; use --allow-fs=DIR alone to restrict fs"
                .into(),
        );
    }
    let path = Path::new(spec);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("--allow-fs cannot resolve '{spec}': {e}"))?
            .join(path)
    };
    let text = absolute.to_string_lossy().into_owned();
    if !roots.contains(&text) {
        roots.push(text);
    }
    if !granted.contains(&"fs") {
        granted.push("fs");
    }
    Ok(())
}

/// One `--allow-net=HOST:PORT` value: grants net restricted
/// to that endpoint (repeatable). HOST is an exact name or
/// IP, `*.suffix` for subdomains, or `*`; PORT is 1..65535
/// or `*`; an IPv6 host is bracketed (`[::1]:8080`).
/// Anything else is E_CLI, and unrestricted `--allow=net`
/// or `--allow=none` cannot be combined with it.
fn allow_net_add(
    granted: &mut Vec<&'static str>,
    allow_none: bool,
    entries: &mut Vec<String>,
    spec: &str,
) -> Result<(), String> {
    let hint = "--allow-net needs HOST:PORT (for example --allow-net=example.com:443 or --allow-net=localhost:*)";
    if spec.is_empty() {
        return Err(hint.into());
    }
    if allow_none {
        return Err("--allow=none cannot be combined with granted capabilities".into());
    }
    if granted.contains(&"net") && entries.is_empty() {
        return Err(
            "--allow=net cannot be combined with --allow-net=HOST:PORT; use --allow-net=HOST:PORT alone to restrict net"
                .into(),
        );
    }
    let (host, port_text, bracketed) = if let Some(rest) = spec.strip_prefix('[') {
        let Some((host, port)) = rest.split_once("]:") else {
            return Err(hint.into());
        };
        (host, port, true)
    } else {
        let Some((host, port)) = spec.rsplit_once(':') else {
            return Err(hint.into());
        };
        (host, port, false)
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host).to_owned();
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '*' | ':')
        })
        && (host == "*"
            || !host.contains('*')
            || (host.starts_with("*.") && host.len() > 2 && !host[2..].contains('*')));
    if !host_ok {
        return Err(format!("invalid host in --allow-net '{spec}'; {hint}"));
    }
    let port = if port_text == "*" {
        "*".to_owned()
    } else {
        match port_text.parse::<u32>() {
            Ok(port) if (1..=65535).contains(&port) && port_text.bytes().all(|b| b.is_ascii_digit()) => {
                port.to_string()
            }
            _ => return Err(format!("invalid port in --allow-net '{spec}'; {hint}")),
        }
    };
    let entry = if bracketed {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    if !entries.contains(&entry) {
        entries.push(entry);
    }
    if !granted.contains(&"net") {
        granted.push("net");
    }
    Ok(())
}

/// The granted set in canonical order, "" for none: the
/// GW_SANDBOX_ALLOW value the runtime parses.
fn allow_canonical(granted: &[&str]) -> String {
    ["fs", "net", "env", "process"]
        .into_iter()
        .filter(|cap| granted.contains(cap))
        .collect::<Vec<_>>()
        .join(",")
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
        write_stdout(&help_text())?;
        return Ok(0);
    };
    let action = action_os.to_str().unwrap_or_default().to_owned();
    match action.as_str() {
        "--help" | "-h" => {
            no_extra(&mut args)?;
            write_stdout(&help_text())?;
            return Ok(0);
        }
        "--version" | "-V" => {
            no_extra(&mut args)?;
            write_stdout(&format!("Gwejh Code {}\n", env!("CARGO_PKG_VERSION")))?;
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
            write_stdout(guide)?;
            return Ok(0);
        }
        "--licenses" => {
            no_extra(&mut args)?;
            write_stdout(&format!(
                "TinyCC 0.9.27 (LGPL-2.1+)\n{}\nmusl\n{}\n",
                include_str!("../vendor/TinyCC.COPYING"),
                include_str!("../vendor/musl.COPYRIGHT")
            ))?;
            return Ok(0);
        }
        "lsp" => { no_extra(&mut args)?; return tools::lsp(); }
        "pkg" => {
            let sub = args.next().and_then(|a| a.to_str().map(str::to_owned)).unwrap_or_default();
            let rest: Vec<String> = args.filter_map(|a| a.to_str().map(str::to_owned)).collect();
            return pkg_command(&sub, &rest);
        }
        "bindgen" => {
            let rest: Vec<String> = args.filter_map(|a| a.to_str().map(str::to_owned)).collect();
            return wit::command(&rest);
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
                    write_stderr(&format!("{}: not formatted; run gw fmt {}\n", path.display(), path.display()));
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
    let mut strict_effects = false;
    // `gw run --allow=fs,net,env,process` (repeatable, comma
    // lists accumulate; --allow=none grants nothing) is the
    // runtime capability sandbox, mirroring gwc: the granted
    // set reaches the program in GW_SANDBOX_ALLOW and the
    // runtime refuses every ungranted capability fail-closed
    // (R012) before the operation starts. Without --allow the
    // program is unrestricted. An unknown, empty, or combined
    // --allow value is E_CLI before anything is checked or
    // built, and --allow on any other command is unexpected,
    // so a grant can never be silently dropped.
    let mut granted: Vec<&str> = Vec::new();
    let mut have_allow = false;
    let mut allow_none = false;
    let mut allow_fs_roots: Vec<String> = Vec::new();
    let mut allow_net_entries: Vec<String> = Vec::new();
    let mut sandbox_os = false;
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
            Some("--strict-effects")
                if matches!(action.as_str(), "check" | "build" | "run" | "test" | "eval")
                    && !strict_effects =>
            {
                strict_effects = true
            }
            Some("--allow") if action == "run" => {
                let value = args.next().and_then(|a| a.to_str().map(str::to_owned))
                    .ok_or_else(|| cli_error(&input, "--allow needs a value (fs,net,env,process or none)".into()))?;
                allow_add(&mut granted, &mut allow_none, &value,
                          !allow_fs_roots.is_empty(), !allow_net_entries.is_empty())
                    .map_err(|message| cli_error(&input, message))?;
                have_allow = true;
            }
            Some(flag) if action == "run" && flag.starts_with("--allow=") => {
                allow_add(&mut granted, &mut allow_none, &flag["--allow=".len()..],
                          !allow_fs_roots.is_empty(), !allow_net_entries.is_empty())
                    .map_err(|message| cli_error(&input, message))?;
                have_allow = true;
            }
            Some("--allow-fs") if action == "run" => {
                let value = args.next().and_then(|a| a.to_str().map(str::to_owned))
                    .ok_or_else(|| cli_error(&input, "--allow-fs needs a path value (for example --allow-fs=.)".into()))?;
                allow_fs_add(&mut granted, allow_none, &mut allow_fs_roots, &value)
                    .map_err(|message| cli_error(&input, message))?;
                have_allow = true;
            }
            Some(flag) if action == "run" && flag.starts_with("--allow-fs=") => {
                allow_fs_add(&mut granted, allow_none, &mut allow_fs_roots,
                             &flag["--allow-fs=".len()..])
                    .map_err(|message| cli_error(&input, message))?;
                have_allow = true;
            }
            Some("--allow-net") if action == "run" => {
                let value = args.next().and_then(|a| a.to_str().map(str::to_owned))
                    .ok_or_else(|| cli_error(&input, "--allow-net needs HOST:PORT (for example --allow-net=example.com:443 or --allow-net=localhost:*)".into()))?;
                allow_net_add(&mut granted, allow_none, &mut allow_net_entries, &value)
                    .map_err(|message| cli_error(&input, message))?;
                have_allow = true;
            }
            Some(flag) if action == "run" && flag.starts_with("--allow-net=") => {
                allow_net_add(&mut granted, allow_none, &mut allow_net_entries,
                              &flag["--allow-net=".len()..])
                    .map_err(|message| cli_error(&input, message))?;
                have_allow = true;
            }
            Some("--sandbox-os") if action == "run" && !sandbox_os => {
                sandbox_os = true;
                have_allow = true;
            }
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
    if sandbox_os
        && ((granted.contains(&"fs") && allow_fs_roots.is_empty())
            || (granted.contains(&"net") && allow_net_entries.is_empty()))
    {
        return Err(cli_error(
            &input,
            "--sandbox-os cannot be combined with unrestricted --allow=fs/--allow=net; use --allow-fs=DIR/--allow-net=HOST:PORT".into(),
        ));
    }
    let sandbox_grant = have_allow.then(|| backend::SandboxGrant {
        allow: allow_canonical(&granted),
        fs: (!allow_fs_roots.is_empty()).then(|| allow_fs_roots.join("\u{1f}")),
        net: (!allow_net_entries.is_empty()).then(|| allow_net_entries.join("\u{1f}")),
        os: sandbox_os,
    });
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
            Ok(wat) => { write_stdout(&wat)?; }
            Err(message) => return Err(format!("E_WASM {message}")),
        }
        return Ok(0);
    }
    if action == "signatures" {
        // Machine-readable signatures for agents: one JSON object
        // per function with parameter/return types and effects.
        let module = syntax::parse_module(&source)
            .map_err(|e| diagnostic::render(&file, &source, e, false))?;
        let mut out = String::new();
        for function in &module.functions {
            let params: Vec<String> = function
                .args
                .iter()
                .map(|(name, ty)| format!("{{\"name\":\"{name}\",\"type\":\"{ty}\"}}"))
                .collect();
            let needs: Vec<String> =
                function.needs.iter().map(|n| format!("\"{n}\"")).collect();
            out.push_str(&format!(
                "{{\"name\":\"{}\",\"async\":{},\"params\":[{}],\"returns\":\"{}\",\"needs\":[{}]}}\n",
                function.name,
                function.is_async,
                params.join(","),
                function.ret.as_ref().map(|ty| ty.to_string()).unwrap_or_else(|| "void".into()),
                needs.join(",")
            ));
        }
        write_stdout(&out)?;
        return Ok(0);
    }
    if action == "ast" {
        // One file, parse only: imports are listed, not followed, and
        // the checker does not run. selfhost/parser.gw prints the same
        // text; selfhost/check.sh diffs the two.
        let module = syntax::parse_module(&source)
            .map_err(|e| diagnostic::render(&file, &source, e, false))?;
        write_stdout(&syntax::dump_module(&module))?;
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
        write_stdout(&format!("fuzz {n} mutations: {ok} parsed, {err} rejected, 0 crashes\n"))?;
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
    // the cached executable and skips every compiler phase. The entry
    // file name is part of the material: it is embedded in runtime
    // diagnostics, so the same source under another name must not hit.
    let cache_material = if matches!(action.as_str(), "run" | "build" | "test") && !is_stdin && target.is_none() {
        import_material(&base_dir, &source).map(|material| {
            format!("{file}\0strict-effects={strict_effects}\0{material}")
        })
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
            // A cached executable is gated by the same
            // environment grant as a fresh compile; without
            // --allow any inherited marker is cleared.
            let mut command = std::process::Command::new(&cached);
            command.args(&program_args);
            match &sandbox_grant {
                Some(grant) => grant.apply(&mut command),
                None => backend::sandbox_clear(&mut command),
            }
            let status = command.status()
                .map_err(|e| format!("E_RUN {e}"))?;
            let code = status.code().map(|n| n as u8).unwrap_or(1);
            if action == "test" && code == 0 { write_stdout(&format!("ok {file}\n"))?; }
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
    if env::var_os("GW_TIMING").is_some() { write_stderr(&format!("load {:?}\n", t0.elapsed())); }
    let t1 = std::time::Instant::now();
    let types = check::check_with_options(
        &functions,
        &loaded.records,
        &loaded.enums,
        &loaded.consts,
        &loaded.externs,
        &check::CheckOptions {
            strict_effects,
            exempt_fns: loaded.std_fns.clone(),
        },
    )
    .map_err(|e| diagnostic::render_map(&loaded.map, e, json))?;
    if action == "check" {
        if json {
            write_stdout("{\"ok\":true}\n")?;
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
    if env::var_os("GW_TIMING").is_some() { write_stderr(&format!("check {:?}\n", t1.elapsed())); }
    let t2 = std::time::Instant::now();
    let (program, libs, ffi) =
        emit::emit(&types.program, &types, &basename, &loaded.map, action == "eval");
    if env::var_os("GW_TIMING").is_some() { write_stderr(&format!("emit {:?} cbytes {}\n", t2.elapsed(), program.len())); }
    if action == "emit-c" {
        match output { Some(path) => fs::write(&path, &program).map_err(|e| format!("E_IO {e}"))?, None => { write_stdout(&program)?; } }
        return Ok(0);
    }
    if action == "build" {
        let path = match output {
            Some(path) => path,
            None if is_stdin => return Err("E_CLI build from stdin needs -o PATH".into()),
            None => {
                let path = PathBuf::from(OsString::from_vec(basename))
                    .with_extension("");
                // Windows runs executables by their .exe name.
                if cfg!(windows) {
                    path.with_extension("exe")
                } else {
                    path
                }
            }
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
        let code = backend::run(&program, &program_args, &libs, ffi, cache_material.as_deref(), sandbox_grant.as_ref())?;
        if action == "test" && code == 0 {
            write_stdout(&format!("ok {file}\n"))?;
        }
        Ok(code)
    }
}

struct Loaded {
    functions: Vec<syntax::Function>,
    /// Function names that came from std: modules. Strict
    /// effects does not hold library bodies to a needs
    /// declaration; callers are charged the inferred effects.
    std_fns: std::collections::HashSet<String>,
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
    let rest = substr(url, 7, len(url))
    let slash = index_of(rest, "/")
    let hostport = slash < 0 ? rest : substr(rest, 0, slash)
    let path = slash < 0 ? "/" : substr(rest, slash, len(rest))
    let colon = index_of(hostport, ":")
    let host = colon < 0 ? hostport : substr(hostport, 0, colon)
    let port = colon < 0 ? 80 : int(substr(hostport, colon + 1, len(hostport)))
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

fn http_post(url: str, body: str, content_type: str, timeout_ms: int) -> str! {
    if starts_with(url, "https://") { return err("https not supported by std:http; use std:https") }
    if !starts_with(url, "http://") { return err("url must start with http://") }
    let rest = substr(url, 7, len(url))
    let slash = index_of(rest, "/")
    let hostport = slash < 0 ? rest : substr(rest, 0, slash)
    let path = slash < 0 ? "/" : substr(rest, slash, len(rest))
    let colon = index_of(hostport, ":")
    let host = colon < 0 ? hostport : substr(hostport, 0, colon)
    let port = colon < 0 ? 80 : int(substr(hostport, colon + 1, len(hostport)))
    if host == "" || port < 1 || port > 65535 { return err("bad host or port") }
    let fd = tcp_connect_timeout(host, port, timeout_ms)
    if fd < 0 { return err("connect failed") }
    let request = "POST " + path + " HTTP/1.1\r\nHost: " + hostport
        + "\r\nContent-Type: " + content_type
        + "\r\nContent-Length: " + str(len(bytes(body)))
        + "\r\nConnection: close\r\n\r\n" + body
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
fn http_body(response: str) -> str {
    let split_at = index_of(response, "\r\n\r\n")
    if split_at < 0 { return response }
    return substr(response, split_at + 4, len(response))
}
fn http_status(response: str) -> int {
    let parts = split_ws(response)
    if len(parts) < 2 { return 0 }
    let parsed = parse_int_try(parts[1])
    return len(parsed) == 0 ? 0 : parsed[0]
}
// --- Cooperative scheduler server core ---
// http_serve and HttpRouter.serve share one M:N green-task
// engine: a single OS thread runs one cooperative task (this
// state machine) per connection on the tcp_reactor_* epoll/poll
// reactor. Sockets are nonblocking; a task only runs when its
// fd is readable or writable, does one bounded chunk of work
// (one 16 KiB read, up to 256 KiB written, up to 512 accepts),
// then yields back to the reactor, which re-reports fds that
// still have data (level-triggered). Thousands of slow or idle
// clients therefore hold no thread and block nobody: only the
// handler call itself is cooperative, so a handler that runs
// long delays the other tasks on this server, exactly like a
// green thread that never yields. Run the whole serve in
// spawn(...) to keep it off the main thread. Raise the process
// file-descriptor limit (ulimit -n) past the connection count
// you expect; the listen backlog is 4096.
// Task states: 0 reading head/body, 1 writing the reply,
// 2 discarding an oversize body before the 413 reply,
// 3 draining unread input after a 413/431 reply so the close
// cannot reset it. Idle deadlines: 5 s between reads, 1 s
// draining, 30 s without write progress.
record HttpSchedConn {
    fd: int,
    buf: str,
    head: str = "",
    body: str = "",
    method: str = "",
    target: str = "",
    out: bytes,
    out_at: int = 0,
    state: int = 0,
    deadline: int = 0,
    head_end: int = -1,
    want_body: int = -1,
    discard: int = 0,
    drain_after: int = 0,
    pending: str = "",
    want_write: bool = false,
    dead: bool = false,
}
fn http_sched_response(reply: HttpReply) -> str {
    let reason = reply.status == 200 ? "OK"
        : reply.status == 201 ? "Created"
        : reply.status == 400 ? "Bad Request"
        : reply.status == 404 ? "Not Found"
        : reply.status == 405 ? "Method Not Allowed"
        : reply.status == 413 ? "Payload Too Large"
        : reply.status == 414 ? "URI Too Long"
        : reply.status == 431 ? "Request Header Fields Too Large"
        : reply.status >= 500 ? "Internal Server Error" : "Status"
    let ctype = replace(replace(reply.content_type, "\r", ""), "\n", "")
    return "HTTP/1.1 " + str(reply.status) + " " + reason
        + "\r\nContent-Type: " + ctype
        + "\r\nContent-Length: " + str(len(bytes(reply.body)))
        + "\r\nConnection: close\r\n\r\n" + reply.body
}
fn http_sched_close(reactor: int, conn: HttpSchedConn,
        by_fd: {str: HttpSchedConn}) -> bool {
    if conn.dead { return false }
    conn.dead = true
    tcp_reactor_del(reactor, conn.fd)
    tcp_close(conn.fd)
    map_del(by_fd, str(conn.fd))
    return true
}
// 1 = fully written, 0 = blocked (writable interest on),
// -1 = send error. One bounded burst per call for fairness.
fn http_sched_flush(reactor: int, conn: HttpSchedConn) -> int {
    let budget = 262144
    while conn.out_at < len(conn.out) && budget > 0 {
        let end = conn.out_at + 65536
        if end > len(conn.out) { end = len(conn.out) }
        let sent = tcp_send_nb(conn.fd, slice(conn.out, conn.out_at, end))
        if sent < 0 { return -1 }
        if sent == 0 {
            if !conn.want_write {
                tcp_reactor_mod(reactor, conn.fd, true)
                conn.want_write = true
            }
            return 0
        }
        conn.out_at += sent
        budget -= sent
        conn.deadline = now_ms() + 30000
    }
    if conn.out_at < len(conn.out) {
        if !conn.want_write {
            tcp_reactor_mod(reactor, conn.fd, true)
            conn.want_write = true
        }
        return 0
    }
    if conn.want_write {
        tcp_reactor_mod(reactor, conn.fd, false)
        conn.want_write = false
    }
    return 1
}
// Queue a reply and try to write it now. Returns 1 when the
// task is finished (written and closed, or failed), 0 while it
// still owes bytes or a post-reply drain.
fn http_sched_queue(reactor: int, conn: HttpSchedConn,
        by_fd: {str: HttpSchedConn}, response: str,
        drain_after: int) -> int {
    conn.out = bytes(response)
    conn.out_at = 0
    conn.state = 1
    conn.drain_after = drain_after
    conn.deadline = now_ms() + 30000
    let flushed = http_sched_flush(reactor, conn)
    if flushed == 0 { return 0 }
    if flushed == 1 && drain_after > 0 {
        conn.state = 3
        conn.discard = drain_after
        conn.deadline = now_ms() + 1000
        return 0
    }
    http_sched_close(reactor, conn, by_fd)
    return 1
}
fn http_sched_dispatch(reactor: int, conn: HttpSchedConn,
        by_fd: {str: HttpSchedConn},
        dispatch: fn(str, str, str, str) -> HttpReply) -> int {
    let reply = dispatch(conn.method, conn.target, conn.body, conn.head)
    return http_sched_queue(reactor, conn, by_fd,
        http_sched_response(reply), 0)
}
// The head is complete: validate it, then dispatch now, wait
// for the rest of the body, or discard an oversize body first.
fn http_sched_head(reactor: int, conn: HttpSchedConn,
        by_fd: {str: HttpSchedConn},
        dispatch: fn(str, str, str, str) -> HttpReply) -> int {
    let parts = split_ws(conn.head)
    conn.method = len(parts) > 0 ? parts[0] : ""
    conn.target = len(parts) > 1 ? parts[1] : ""
    let length_text = http_header(conn.head, "content-length")
    let parsed = length_text == "" ? [0] : parse_int_try(length_text)
    if conn.method == "" || conn.target == "" || len(parsed) == 0
            || parsed[0] < 0 {
        return http_sched_queue(reactor, conn, by_fd,
            http_sched_response(http_reply(400, "bad request")), 0)
    }
    conn.want_body = parsed[0]
    if conn.want_body > 1048576 {
        let remaining = conn.want_body - len(bytes(conn.body))
        conn.discard = remaining > 16777216 ? 16777216 : remaining
        conn.pending = http_sched_response(
            http_reply(413, "body too large"))
        if conn.discard <= 0 {
            return http_sched_queue(reactor, conn, by_fd,
                conn.pending, 8388608)
        }
        conn.state = 2
        conn.body = ""
        conn.deadline = now_ms() + 5000
        return 0
    }
    if len(bytes(conn.body)) >= conn.want_body {
        return http_sched_dispatch(reactor, conn, by_fd, dispatch)
    }
    return 0
}
// EOF or idle deadline while reading/discarding. empty_ok is
// the simple http_serve contract: dispatch whatever arrived
// (an empty request reads as GET /), never a 400.
fn http_sched_eof(reactor: int, conn: HttpSchedConn,
        by_fd: {str: HttpSchedConn},
        dispatch: fn(str, str, str, str) -> HttpReply,
        empty_ok: bool) -> int {
    if conn.state == 3 {
        http_sched_close(reactor, conn, by_fd)
        return 1
    }
    if conn.state == 2 {
        return http_sched_queue(reactor, conn, by_fd,
            conn.pending, 8388608)
    }
    if empty_ok {
        let raw = conn.head_end >= 0 ? conn.head : conn.buf
        let parts = split_ws(raw)
        conn.method = len(parts) > 0 ? parts[0] : "GET"
        conn.target = len(parts) > 1 ? parts[1] : "/"
        if conn.head_end < 0 { conn.body = "" }
        return http_sched_dispatch(reactor, conn, by_fd, dispatch)
    }
    if conn.head_end >= 0 && conn.want_body >= 0
            && len(bytes(conn.body)) < conn.want_body {
        return http_sched_queue(reactor, conn, by_fd,
            http_sched_response(
                http_reply(400, "incomplete body")), 0)
    }
    return http_sched_queue(reactor, conn, by_fd,
        http_sched_response(http_reply(400, "bad request")), 0)
}
fn http_sched_readable(reactor: int, conn: HttpSchedConn,
        by_fd: {str: HttpSchedConn},
        dispatch: fn(str, str, str, str) -> HttpReply,
        empty_ok: bool) -> int {
    let got = tcp_recv_nb(conn.fd, 16384)
    if len(got) == 0 { return 0 }
    let chunk = got[0]
    if len(chunk) == 0 {
        return http_sched_eof(reactor, conn, by_fd, dispatch, empty_ok)
    }
    if conn.state == 3 {
        conn.discard -= len(chunk)
        conn.deadline = now_ms() + 1000
        if conn.discard <= 0 {
            http_sched_close(reactor, conn, by_fd)
            return 1
        }
        return 0
    }
    conn.deadline = now_ms() + 5000
    if conn.state == 2 {
        conn.discard -= len(chunk)
        if conn.discard > 0 { return 0 }
        return http_sched_queue(reactor, conn, by_fd,
            conn.pending, 8388608)
    }
    if conn.head_end >= 0 {
        conn.body = conn.body + str(chunk)
        if len(bytes(conn.body)) >= conn.want_body {
            return http_sched_dispatch(reactor, conn, by_fd, dispatch)
        }
        return 0
    }
    conn.buf = conn.buf + str(chunk)
    conn.head_end = index_of(conn.buf, "\r\n\r\n")
    if conn.head_end < 0 {
        if len(bytes(conn.buf)) > 65536 {
            if empty_ok {
                return http_sched_eof(reactor, conn, by_fd,
                    dispatch, empty_ok)
            }
            return http_sched_queue(reactor, conn, by_fd,
                http_sched_response(http_reply(431,
                    "headers too large")), 8388608)
        }
        return 0
    }
    conn.head = substr(conn.buf, 0, conn.head_end)
    conn.body = substr(conn.buf, conn.head_end + 4, len(conn.buf))
    conn.buf = ""
    if empty_ok {
        // The simple handler takes (method, path) only; it does
        // not wait for a declared body.
        let parts = split_ws(conn.head)
        conn.method = len(parts) > 0 ? parts[0] : "GET"
        conn.target = len(parts) > 1 ? parts[1] : "/"
        return http_sched_dispatch(reactor, conn, by_fd, dispatch)
    }
    return http_sched_head(reactor, conn, by_fd, dispatch)
}
fn http_sched_serve(port: int,
        dispatch: fn(str, str, str, str) -> HttpReply,
        max_requests: int, empty_ok: bool) -> int {
    let listener = tcp_listen(port)
    if listener < 0 { return -1 }
    if max_requests <= 0 {
        tcp_close(listener)
        return 0
    }
    let reactor = tcp_reactor_new()
    if reactor < 0 {
        tcp_close(listener)
        return -1
    }
    tcp_set_nonblocking(listener, true)
    tcp_reactor_add(reactor, listener, false)
    let conns: [HttpSchedConn] = []
    let by_fd: {str: HttpSchedConn} = {}
    let accepted = 0
    let done = 0
    let dead_count = 0
    let last_sweep = now_ms()
    try {
        while done < max_requests {
            let ready = tcp_reactor_wait(reactor, 250)
            let i = 0
            while i + 1 < len(ready) {
                let fd = ready[i]
                let flags = ready[i + 1]
                i += 2
                if fd == listener && listener >= 0 {
                    let burst = 0
                    while accepted < max_requests && burst < 512 {
                        let cfd = tcp_accept(listener)
                        if cfd < 0 { break }
                        burst += 1
                        accepted += 1
                        tcp_set_nonblocking(cfd, true)
                        let conn = HttpSchedConn{fd: cfd, buf: "",
                            out: bytes(""),
                            deadline: now_ms() + 5000}
                        conns = append(conns, conn)
                        by_fd[str(cfd)] = conn
                        if !tcp_reactor_add(reactor, cfd, false) {
                            if http_sched_close(reactor, conn, by_fd) {
                                done += 1
                                dead_count += 1
                            }
                        }
                    }
                    if accepted >= max_requests && listener >= 0 {
                        tcp_reactor_del(reactor, listener)
                        tcp_close(listener)
                        listener = -1
                    }
                    continue
                }
                if !map_has(by_fd, str(fd)) { continue }
                let conn = by_fd[str(fd)]
                if conn.dead { continue }
                if conn.state == 1 {
                    if flags >= 4 && (flags % 2) == 0 {
                        if http_sched_close(reactor, conn, by_fd) {
                            done += 1
                            dead_count += 1
                        }
                        continue
                    }
                    if ((flags / 2) % 2) == 1 {
                        let flushed = http_sched_flush(reactor, conn)
                        if flushed == 1 && conn.drain_after > 0 {
                            conn.state = 3
                            conn.discard = conn.drain_after
                            conn.deadline = now_ms() + 1000
                        } else if flushed != 0 {
                            if http_sched_close(reactor, conn, by_fd) {
                                done += 1
                                dead_count += 1
                            }
                        }
                    }
                    continue
                }
                if (flags % 2) == 1 || flags >= 4 {
                    let finished = http_sched_readable(reactor, conn,
                        by_fd, dispatch, empty_ok)
                    if finished == 1 {
                        done += 1
                        dead_count += 1
                    }
                }
            }
            let now = now_ms()
            if now - last_sweep >= 100 {
                last_sweep = now
                for conn in conns {
                    if conn.dead || now < conn.deadline { continue }
                    if conn.state == 1 {
                        if http_sched_close(reactor, conn, by_fd) {
                            done += 1
                            dead_count += 1
                        }
                    } else {
                        let finished = http_sched_eof(reactor, conn,
                            by_fd, dispatch, empty_ok)
                        if finished == 1 {
                            done += 1
                            dead_count += 1
                        }
                    }
                }
                if dead_count > 64 && dead_count * 2 > len(conns) {
                    let alive: [HttpSchedConn] = []
                    for conn in conns {
                        if !conn.dead { alive = append(alive, conn) }
                    }
                    conns = alive
                    dead_count = 0
                }
            }
        }
    } catch (e) {
        for conn in conns {
            if !conn.dead { http_sched_close(reactor, conn, by_fd) }
        }
        if listener >= 0 { tcp_close(listener) }
        tcp_reactor_close(reactor)
        throw e
    }
    if listener >= 0 { tcp_close(listener) }
    tcp_reactor_close(reactor)
    return done
}
// Serve up to max_requests plain-HTTP requests on port. The handler
// receives (method, path) and returns the response body; status is
// always 200 text/plain. Returns requests served, or -1 on bind error.
// Connections run as cooperative tasks on one thread (see the
// scheduler core above): a slow client never blocks the others,
// and no OS thread is spent per connection. The handler runs
// when the request head is complete, on EOF, or after a 5 s
// idle deadline, whichever comes first. Run it in spawn(...)
// to serve while the main thread does other work.
fn http_serve(port: int, handler: fn(str, str) -> str, max_requests: int) -> int {
    return http_sched_serve(port,
        fn(method: str, target: str, body: str, head: str) -> HttpReply {
            return http_reply(200, handler(method, target))
        }, max_requests, true)
}
// --- Routing, query, and header helpers (1.5.2) ---
// Handler signature: fn(params, query, body, headers) -> HttpReply.
// Patterns are path segments; ":name" captures one segment and a
// trailing "*" captures the rest as params["wildcard"]. Header and
// query parsing are bounded: oversized input is refused, never
// truncated into a different request.
record HttpReply {
    status: int,
    body: str,
    content_type: str = "text/plain; charset=utf-8",
}
fn http_reply(status: int, body: str) -> HttpReply {
    let code = status >= 100 && status <= 599 ? status : 500
    return HttpReply{status: code, body: body}
}
fn http_json_reply(status: int, body: str) -> HttpReply {
    let code = status >= 100 && status <= 599 ? status : 500
    return HttpReply{status: code, body: body, content_type: "application/json"}
}
fn http_path_only(target: str) -> str {
    let q = index_of(target, "?")
    return q < 0 ? target : substr(target, 0, q)
}
fn http_query_parse(target: str) -> {str: str} {
    let out: {str: str} = {}
    if len(target) > 8192 { return out }
    let q = index_of(target, "?")
    if q < 0 || q + 1 >= len(target) { return out }
    let pairs = split(substr(target, q + 1, len(target)), "&")
    if len(pairs) > 128 { return out }
    for pair in pairs {
        if pair == "" { continue }
        let eq = index_of(pair, "=")
        let raw_key = eq < 0 ? pair : substr(pair, 0, eq)
        let raw_value = eq < 0 ? "" : substr(pair, eq + 1, len(pair))
        let key = url_decode(replace(raw_key, "+", " "))
        if key != "" && len(key) <= 256 {
            out[key] = url_decode(replace(raw_value, "+", " "))
        }
    }
    return out
}
fn http_header(raw: str, name: str) -> str {
    let want = lower(trim(name))
    if want == "" || len(raw) > 65536 { return "" }
    let lines = split(raw, "\n")
    let checked = 0
    for line in lines {
        checked += 1
        if checked > 200 { break }
        let clean = trim(line)
        if clean == "" { break }
        let colon = index_of(clean, ":")
        if colon <= 0 { continue }
        if lower(trim(substr(clean, 0, colon))) == want {
            let value = trim(substr(clean, colon + 1, len(clean)))
            return len(value) > 8192 ? substr(value, 0, 8192) : value
        }
    }
    return ""
}
fn http_route_match(pattern: str, path: str) -> [{str: str}] {
    let params: {str: str} = {}
    if len(pattern) > 512 || len(path) > 8192 { return [] }
    if pattern == "*" { params["wildcard"] = path return [params] }
    if !starts_with(pattern, "/") || !starts_with(path, "/") { return [] }
    let want = pattern == "/" ? [] : split(substr(pattern, 1, len(pattern)), "/")
    let got = path == "/" ? [] : split(substr(path, 1, len(path)), "/")
    let i = 0
    while i < len(want) {
        let segment = want[i]
        if segment == "*" {
            if i != len(want) - 1 { return [] }
            let rest: [str] = []
            for j in range(i, len(got)) { rest = append(rest, url_decode(got[j])) }
            params["wildcard"] = join(rest, "/")
            return [params]
        }
        if i >= len(got) || got[i] == "" { return [] }
        if starts_with(segment, ":") {
            let name = substr(segment, 1, len(segment))
            if name == "" || len(name) > 64 { return [] }
            for k in range(len(name)) {
                let code = ord(substr(name, k, k + 1))
                let ok_char = (code >= 97 && code <= 122) || (code >= 65 && code <= 90)
                    || (code >= 48 && code <= 57) || code == 95
                if !ok_char { return [] }
            }
            params[name] = url_decode(got[i])
        } else if url_decode(got[i]) != segment {
            return []
        }
        i += 1
    }
    if len(got) != len(want) { return [] }
    return [params]
}
record HttpRouter {
    methods: [str],
    patterns: [str],
    handlers: [fn({str: str}, {str: str}, str, str) -> HttpReply],
    fn add(method: str, pattern: str,
           handler: fn({str: str}, {str: str}, str, str) -> HttpReply) -> bool {
        if len(self.methods) >= 256 { return false }
        if method == "" || len(method) > 16 { return false }
        if pattern != "*" && !starts_with(pattern, "/") { return false }
        if len(pattern) > 512 { return false }
        self.methods = append(self.methods, upper(method))
        self.patterns = append(self.patterns, pattern)
        self.handlers = append(self.handlers, handler)
        return true
    }
    fn dispatch(method: str, target: str, body: str, headers: str) -> HttpReply {
        if len(target) > 8192 { return http_reply(414, "uri too long") }
        let path = http_path_only(target)
        let query = http_query_parse(target)
        let path_matched = false
        for i in range(len(self.methods)) {
            let matched = http_route_match(self.patterns[i], path)
            if len(matched) == 0 { continue }
            if self.methods[i] == "*" || self.methods[i] == upper(method) {
                return self.handlers[i](matched[0], query, body, headers)
            }
            path_matched = true
        }
        if path_matched { return http_reply(405, "method not allowed") }
        return http_reply(404, "not found")
    }
    fn serve(port: int, max_requests: int) -> int {
        let router = self
        return http_sched_serve(port,
            fn(method: str, target: str, body: str, head: str)
                    -> HttpReply {
                return router.dispatch(method, target, body, head)
            }, max_requests, false)
    }
}
fn http_router_new() -> HttpRouter {
    return HttpRouter{methods: [], patterns: [], handlers: []}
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

const STD_CSV: &str = r##"
// CSV with quoted fields, embedded commas, and doubled quotes.
fn csv_parse(text: str) -> [[str]] {
    let rows: [[str]] = []
    let row: [str] = []
    let field = ""
    let quoted = false
    let i = 0
    while i < len(text) {
        let c = substr(text, i, i + 1)
        if quoted {
            if c == "\"" {
                if i + 1 < len(text) && substr(text, i + 1, i + 2) == "\"" {
                    field = field + "\""
                    i += 1
                } else {
                    quoted = false
                }
            } else {
                field = field + c
            }
        } else if c == "\"" && field == "" {
            quoted = true
        } else if c == "," {
            row = append(row, field)
            field = ""
        } else if c == "\n" {
            row = append(row, field)
            rows = append(rows, row)
            row = []
            field = ""
        } else if c != "\r" {
            field = field + c
        }
        i += 1
    }
    if field != "" || len(row) > 0 {
        row = append(row, field)
        rows = append(rows, row)
    }
    return rows
}
fn csv_format(rows: [[str]]) -> str {
    let lines: [str] = []
    for row in rows {
        let fields: [str] = []
        for field in row {
            if contains(field, ",") || contains(field, "\"") || contains(field, "\n") {
                fields = append(fields, "\"" + replace(field, "\"", "\"\"") + "\"")
            } else {
                fields = append(fields, field)
            }
        }
        lines = append(lines, join(fields, ","))
    }
    return join(lines, "\n") + "\n"
}
"##;

const STD_CONFIG: &str = r##"
// INI-style config: [section] headers, key = value lines, # comments.
// Keys come back as "section.key" (or plain "key" before any section).
fn config_parse(text: str) -> {str: str} {
    let out: {str: str} = {}
    let section = ""
    for raw in split(text, "\n") {
        let line = trim(raw)
        if line == "" || starts_with(line, "#") || starts_with(line, ";") {
            continue
        }
        if starts_with(line, "[") && ends_with(line, "]") {
            section = trim(substr(line, 1, len(line) - 1))
            continue
        }
        let eq = index_of(line, "=")
        if eq < 0 { continue }
        let key = trim(substr(line, 0, eq))
        let value = trim(substr(line, eq + 1, len(line)))
        out[section == "" ? key : section + "." + key] = value
    }
    return out
}
fn config_get(cfg: {str: str}, key: str, fallback: str) -> str {
    return map_get(cfg, key, fallback)
}
"##;

const STD_LOG: &str = r##"
// Leveled logging to stdout with an epoch-ms timestamp prefix.
fn log_line(level: str, message: str) {
    print(str(now_ms()) + " " + level + " " + message)
}
fn log_info(message: str) { log_line("INFO", message) }
fn log_warn(message: str) { log_line("WARN", message) }
fn log_error(message: str) { log_line("ERROR", message) }
fn log_debug(message: str) { log_line("DEBUG", message) }
"##;

const STD_XML: &str = r##"
// Minimal XML helpers: escaping, building, and tag text extraction.
// Not a full parser: no namespaces, entities beyond the five basics.
fn xml_escape(text: str) -> str {
    let out = replace(text, "&", "&amp;")
    out = replace(out, "<", "&lt;")
    out = replace(out, ">", "&gt;")
    out = replace(out, "\"", "&quot;")
    return out
}
fn xml_unescape(text: str) -> str {
    let out = replace(text, "&lt;", "<")
    out = replace(out, "&gt;", ">")
    out = replace(out, "&quot;", "\"")
    out = replace(out, "&apos;", "'")
    out = replace(out, "&amp;", "&")
    return out
}
fn xml_tag(name: str, text: str) -> str {
    return "<" + name + ">" + xml_escape(text) + "</" + name + ">"
}
fn xml_text(xml: str, name: str) -> str {
    let open = "<" + name + ">"
    let close = "</" + name + ">"
    let start = index_of(xml, open)
    if start < 0 { return "" }
    let from = start + len(open)
    let end = index_of(substr(xml, from, len(xml)), close)
    if end < 0 { return "" }
    return xml_unescape(substr(xml, from, from + end))
}
"##;

const STD_WS: &str = r##"
// WebSocket client and server (RFC 6455) over plain ws://:
// handshake, masked client frames, ping/pong, close. No TLS; use
// a local endpoint or a reverse proxy for wss. Messages are text
// up to 64 KiB; the server joins fragmented messages.
// One raw byte. bytes(chr(n)) is not this for n >= 128: chr is
// a Unicode code point, so bytes() UTF-8-encodes it as two
// bytes and corrupts the frame header/mask/payload.
fn ws_byte(n: int) -> bytes {
    let digits = "0123456789abcdef"
    let v = n % 256
    return unhex(substr(digits, v / 16, v / 16 + 1)
        + substr(digits, v % 16, v % 16 + 1))
}
record WsClient {
    fd: int,
    fn send_text(text: str) -> bool {
        let payload = bytes(text)
        let mask = rand_bytes(4)
        let header = bytes("")
        let n = len(payload)
        if n < 126 {
            header = header + ws_byte(129) + ws_byte(128 + n)
        } else {
            header = header + ws_byte(129) + ws_byte(254) + ws_byte(n / 256) + ws_byte(n % 256)
        }
        let masked = bytes("")
        for i in range(n) {
            masked = masked + ws_byte(payload[i] ^ mask[i % 4])
        }
        return tcp_send(self.fd, header + mask + masked) >= 0
    }
    fn recv_text(timeout_ms: int) -> str {
        let head = tcp_recv_timeout(self.fd, 2, timeout_ms)
        if len(head) < 2 { return "" }
        let opcode = head[0] % 16
        let masked = head[1] >= 128
        let n = head[1] % 128
        if n == 126 {
            let ext = tcp_recv_timeout(self.fd, 2, timeout_ms)
            n = ext[0] * 256 + ext[1]
        }
        let mask = bytes("")
        if masked { mask = tcp_recv_timeout(self.fd, 4, timeout_ms) }
        let payload = bytes("")
        while len(payload) < n {
            let chunk = tcp_recv_timeout(self.fd, n - len(payload), timeout_ms)
            if len(chunk) == 0 { break }
            payload = payload + chunk
        }
        if masked {
            let plain = bytes("")
            for i in range(len(payload)) {
                plain = plain + ws_byte(payload[i] ^ mask[i % 4])
            }
            payload = plain
        }
        if opcode == 8 { return "" }
        return str(payload)
    }
    fn close() { tcp_close(self.fd) }
}
fn ws_connect(host: str, port: int, path: str) -> WsClient! {
    let fd = tcp_connect(host, port)
    if fd < 0 { return err("connect failed") }
    let key = base64_encode(rand_bytes(16))
    let request = "GET " + path + " HTTP/1.1\r\nHost: " + host + "\r\n"
        + "Upgrade: websocket\r\nConnection: Upgrade\r\n"
        + "Sec-WebSocket-Key: " + key + "\r\nSec-WebSocket-Version: 13\r\n\r\n"
    if tcp_send(fd, bytes(request)) < 0 { tcp_close(fd) return err("handshake send failed") }
    let response = str(tcp_recv_timeout(fd, 8192, 5000))
    if !contains(response, "101") {
        tcp_close(fd)
        return err("handshake refused: " + substr(response, 0, 80))
    }
    return ok(WsClient{fd: fd})
}

// --- WebSocket server on the cooperative scheduler ---
// ws_serve runs one green task per connection on the same
// tcp_reactor_* epoll/poll reactor as std:http: a single OS
// thread, nonblocking sockets, one bounded chunk of work per
// wakeup. Thousands of held connections cost buffers, not
// threads. The handler receives each complete text (or binary,
// read as text) message and returns the text reply; ping gets
// a pong, close gets a close, fragmented messages are joined.
// Messages are capped at 64 KiB, queued replies at 1 MiB per
// connection (a slower reader than that is closed), handshake
// idle at 5 s, frame idle at 120 s, and at most 8192 connections
// are held at once (further clients wait in the listen
// backlog). Like the HTTP handler, the message handler is
// cooperative: long handler work delays the other tasks.
record WsSchedConn {
    fd: int,
    buf: bytes,
    out: bytes,
    out_at: int = 0,
    state: int = 0,
    deadline: int = 0,
    frag: bytes,
    frag_op: int = -1,
    close_after_write: bool = false,
    want_write: bool = false,
    dead: bool = false,
}
fn ws_sched_frame(opcode: int, payload: bytes) -> bytes {
    let n = len(payload)
    let header = ws_byte(128 + opcode)
    if n < 126 {
        header = header + ws_byte(n)
    } else if n <= 65535 {
        header = header + ws_byte(126) + ws_byte(n / 256)
            + ws_byte(n % 256)
    } else {
        header = header + ws_byte(127)
        let shift = 56
        while shift >= 0 {
            header = header + ws_byte((n / (1 << shift)) % 256)
            shift -= 8
        }
    }
    return header + payload
}
fn ws_sched_header(raw: str, name: str) -> str {
    let want = lower(trim(name))
    let lines = split(raw, "\n")
    for line in lines {
        let clean = trim(line)
        if clean == "" { break }
        let colon = index_of(clean, ":")
        if colon <= 0 { continue }
        if lower(trim(substr(clean, 0, colon))) == want {
            return trim(substr(clean, colon + 1, len(clean)))
        }
    }
    return ""
}
fn ws_sched_close(reactor: int, conn: WsSchedConn,
        by_fd: {str: WsSchedConn}) -> bool {
    if conn.dead { return false }
    conn.dead = true
    tcp_reactor_del(reactor, conn.fd)
    tcp_close(conn.fd)
    map_del(by_fd, str(conn.fd))
    return true
}
// 1 = output drained, 0 = blocked, -1 = send error.
fn ws_sched_flush(reactor: int, conn: WsSchedConn) -> int {
    let budget = 262144
    while conn.out_at < len(conn.out) && budget > 0 {
        let end = conn.out_at + 65536
        if end > len(conn.out) { end = len(conn.out) }
        let sent = tcp_send_nb(conn.fd, slice(conn.out, conn.out_at, end))
        if sent < 0 { return -1 }
        if sent == 0 {
            if !conn.want_write {
                tcp_reactor_mod(reactor, conn.fd, true)
                conn.want_write = true
            }
            return 0
        }
        conn.out_at += sent
        budget -= sent
    }
    if conn.out_at < len(conn.out) {
        if !conn.want_write {
            tcp_reactor_mod(reactor, conn.fd, true)
            conn.want_write = true
        }
        return 0
    }
    conn.out = bytes("")
    conn.out_at = 0
    if conn.want_write {
        tcp_reactor_mod(reactor, conn.fd, false)
        conn.want_write = false
    }
    return 1
}
// Queue bytes for writing; false when the connection died
// (send error, or over the 1 MiB backpressure bound).
fn ws_sched_queue(reactor: int, conn: WsSchedConn,
        by_fd: {str: WsSchedConn}, data: bytes) -> bool {
    if len(conn.out) - conn.out_at + len(data) > 1048576 {
        ws_sched_close(reactor, conn, by_fd)
        return false
    }
    if conn.out_at > 0 {
        conn.out = slice(conn.out, conn.out_at, len(conn.out))
        conn.out_at = 0
    }
    conn.out = conn.out + data
    let flushed = ws_sched_flush(reactor, conn)
    if flushed < 0 {
        ws_sched_close(reactor, conn, by_fd)
        return false
    }
    if flushed == 1 && conn.close_after_write {
        ws_sched_close(reactor, conn, by_fd)
        return false
    }
    return true
}
fn ws_sched_fail(reactor: int, conn: WsSchedConn,
        by_fd: {str: WsSchedConn}, code: int) -> int {
    conn.close_after_write = true
    let payload = ws_byte(code / 256) + ws_byte(code % 256)
    ws_sched_queue(reactor, conn, by_fd, ws_sched_frame(8, payload))
    if !conn.dead && len(conn.out) == 0 {
        ws_sched_close(reactor, conn, by_fd)
    }
    return 0
}
// One readable wakeup: handshake, then every complete frame
// already buffered. Returns messages answered by this call.
fn ws_sched_readable(reactor: int, conn: WsSchedConn,
        by_fd: {str: WsSchedConn}, handler: fn(str) -> str,
        budget: int) -> int {
    let got = tcp_recv_nb(conn.fd, 16384)
    if len(got) == 0 { return 0 }
    let chunk = got[0]
    if len(chunk) == 0 {
        ws_sched_close(reactor, conn, by_fd)
        return 0
    }
    conn.deadline = now_ms() + 120000
    conn.buf = conn.buf + chunk
    let answered = 0
    if conn.state == 0 {
        let raw = str(conn.buf)
        let head_end = index_of(raw, "\r\n\r\n")
        if head_end < 0 {
            if len(conn.buf) > 16384 {
                ws_sched_close(reactor, conn, by_fd)
            }
            return 0
        }
        let head = substr(raw, 0, head_end)
        let key = ws_sched_header(head, "sec-websocket-key")
        if key == "" {
            conn.close_after_write = true
            ws_sched_queue(reactor, conn, by_fd, bytes(
                "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n"
                + "Content-Length: 0\r\n\r\n"))
            if !conn.dead && len(conn.out) == 0 {
                ws_sched_close(reactor, conn, by_fd)
            }
            return 0
        }
        let accept = base64_encode(unhex(sha1(bytes(key
            + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"))))
        conn.state = 1
        conn.buf = slice(conn.buf,
            len(bytes(substr(raw, 0, head_end + 4))), len(conn.buf))
        if !ws_sched_queue(reactor, conn, by_fd, bytes(
                "HTTP/1.1 101 Switching Protocols\r\n"
                + "Upgrade: websocket\r\nConnection: Upgrade\r\n"
                + "Sec-WebSocket-Accept: " + accept + "\r\n\r\n")) {
            return 0
        }
    }
    while !conn.dead && !conn.close_after_write {
        if len(conn.buf) < 2 { break }
        let fin = conn.buf[0] >= 128
        let opcode = conn.buf[0] % 16
        let masked = conn.buf[1] >= 128
        let size = conn.buf[1] % 128
        let at = 2
        if size == 126 {
            if len(conn.buf) < at + 2 { break }
            size = conn.buf[at] * 256 + conn.buf[at + 1]
            at += 2
        } else if size == 127 {
            if len(conn.buf) < at + 8 { break }
            size = 0
            for k in range(8) {
                size = size * 256 + conn.buf[at + k]
                if size > 65536 { break }
            }
            at += 8
        }
        if size > 65536 {
            ws_sched_fail(reactor, conn, by_fd, 1009)
            break
        }
        if !masked {
            ws_sched_fail(reactor, conn, by_fd, 1002)
            break
        }
        if len(conn.buf) < at + 4 + size { break }
        let mask_at = at
        at += 4
        let payload = bytes("")
        for k in range(size) {
            payload = payload + ws_byte(
                conn.buf[at + k] ^ conn.buf[mask_at + (k % 4)])
        }
        conn.buf = slice(conn.buf, at + size, len(conn.buf))
        if opcode == 8 {
            conn.close_after_write = true
            ws_sched_queue(reactor, conn, by_fd,
                ws_sched_frame(8, payload))
            if !conn.dead && len(conn.out) == 0 {
                ws_sched_close(reactor, conn, by_fd)
            }
            break
        } else if opcode == 9 {
            if !ws_sched_queue(reactor, conn, by_fd,
                    ws_sched_frame(10, payload)) { break }
        } else if opcode == 10 {
            continue
        } else if opcode == 1 || opcode == 2 {
            if conn.frag_op >= 0 {
                ws_sched_fail(reactor, conn, by_fd, 1002)
                break
            }
            if fin {
                if answered >= budget { break }
                let reply = handler(str(payload))
                answered += 1
                if !ws_sched_queue(reactor, conn, by_fd,
                        ws_sched_frame(1, bytes(reply))) { break }
            } else {
                conn.frag = payload
                conn.frag_op = opcode
            }
        } else if opcode == 0 {
            if conn.frag_op < 0 {
                ws_sched_fail(reactor, conn, by_fd, 1002)
                break
            }
            conn.frag = conn.frag + payload
            if len(conn.frag) > 65536 {
                ws_sched_fail(reactor, conn, by_fd, 1009)
                break
            }
            if fin {
                let whole = conn.frag
                conn.frag = bytes("")
                conn.frag_op = -1
                if answered >= budget { break }
                let reply = handler(str(whole))
                answered += 1
                if !ws_sched_queue(reactor, conn, by_fd,
                        ws_sched_frame(1, bytes(reply))) { break }
            }
        } else {
            ws_sched_fail(reactor, conn, by_fd, 1002)
            break
        }
    }
    return answered
}
// Serve WebSocket messages on port until max_messages have
// been answered, then close every connection and return the
// count answered. -1 on bind error. Connections are
// cooperative tasks on one thread (see above); run it in
// spawn(...) to serve beside other work.
fn ws_serve(port: int, handler: fn(str) -> str, max_messages: int) -> int {
    let listener = tcp_listen(port)
    if listener < 0 { return -1 }
    if max_messages <= 0 {
        tcp_close(listener)
        return 0
    }
    let reactor = tcp_reactor_new()
    if reactor < 0 {
        tcp_close(listener)
        return -1
    }
    tcp_set_nonblocking(listener, true)
    tcp_reactor_add(reactor, listener, false)
    let conns: [WsSchedConn] = []
    let by_fd: {str: WsSchedConn} = {}
    let alive = 0
    let answered = 0
    let dead_count = 0
    let last_sweep = now_ms()
    try {
        while answered < max_messages || alive > 0 {
            if answered >= max_messages && listener >= 0 {
                tcp_reactor_del(reactor, listener)
                tcp_close(listener)
                listener = -1
                for conn in conns {
                    if !conn.dead && len(conn.out) == 0 {
                        if ws_sched_close(reactor, conn, by_fd) {
                            alive -= 1
                            dead_count += 1
                        }
                    } else if !conn.dead {
                        conn.close_after_write = true
                    }
                }
            }
            if answered >= max_messages && alive <= 0 { break }
            let ready = tcp_reactor_wait(reactor, 250)
            let i = 0
            while i + 1 < len(ready) {
                let fd = ready[i]
                let flags = ready[i + 1]
                i += 2
                if fd == listener && listener >= 0 {
                    let burst = 0
                    while alive < 8192 && burst < 512
                            && answered < max_messages {
                        let cfd = tcp_accept(listener)
                        if cfd < 0 { break }
                        burst += 1
                        tcp_set_nonblocking(cfd, true)
                        let conn = WsSchedConn{fd: cfd,
                            buf: bytes(""), out: bytes(""),
                            frag: bytes(""),
                            deadline: now_ms() + 5000}
                        conns = append(conns, conn)
                        by_fd[str(cfd)] = conn
                        alive += 1
                        if !tcp_reactor_add(reactor, cfd, false) {
                            if ws_sched_close(reactor, conn, by_fd) {
                                alive -= 1
                                dead_count += 1
                            }
                        }
                    }
                    continue
                }
                if !map_has(by_fd, str(fd)) { continue }
                let conn = by_fd[str(fd)]
                if conn.dead { continue }
                if ((flags / 2) % 2) == 1 && len(conn.out) > 0 {
                    let flushed = ws_sched_flush(reactor, conn)
                    if flushed < 0
                            || (flushed == 1
                                && conn.close_after_write) {
                        if ws_sched_close(reactor, conn, by_fd) {
                            alive -= 1
                            dead_count += 1
                        }
                        continue
                    }
                }
                if ((flags % 2) == 1 || flags >= 4)
                        && !conn.close_after_write
                        && answered < max_messages {
                    let before = conn.dead
                    answered += ws_sched_readable(reactor, conn,
                        by_fd, handler, max_messages - answered)
                    if conn.dead && !before {
                        alive -= 1
                        dead_count += 1
                    }
                } else if flags >= 4 && (flags % 2) == 0
                        && len(conn.out) == 0 {
                    if ws_sched_close(reactor, conn, by_fd) {
                        alive -= 1
                        dead_count += 1
                    }
                }
            }
            let now = now_ms()
            if now - last_sweep >= 100 {
                last_sweep = now
                for conn in conns {
                    if conn.dead || now < conn.deadline { continue }
                    if ws_sched_close(reactor, conn, by_fd) {
                        alive -= 1
                        dead_count += 1
                    }
                }
                if dead_count > 64 && dead_count * 2 > len(conns) {
                    let kept: [WsSchedConn] = []
                    for conn in conns {
                        if !conn.dead { kept = append(kept, conn) }
                    }
                    conns = kept
                    dead_count = 0
                }
            }
        }
    } catch (e) {
        for conn in conns {
            if !conn.dead { ws_sched_close(reactor, conn, by_fd) }
        }
        if listener >= 0 { tcp_close(listener) }
        tcp_reactor_close(reactor)
        throw e
    }
    if listener >= 0 { tcp_close(listener) }
    tcp_reactor_close(reactor)
    return answered
}
"##;

const STD_SQL: &str = r##"
// SQLite through libsqlite3 (FFI), dlopened at runtime by soname
// (GW_LIBSQLITE3 names a bundled copy); nothing is linked, and a
// missing library makes sql_open return a clear err.
extern "sqlite3" fn sqlite3_open(filename: str, db: ptr) -> int
extern "sqlite3" fn sqlite3_exec(db: ptr, sql: str, callback: ptr, arg: ptr, errmsg: ptr) -> int
extern "sqlite3" fn sqlite3_close(db: ptr) -> int
extern "sqlite3" fn sqlite3_prepare_v2(db: ptr, sql: str, nbyte: int, stmt: ptr, tail: ptr) -> int
extern "sqlite3" fn sqlite3_step(stmt: ptr) -> int
extern "sqlite3" fn sqlite3_column_count(stmt: ptr) -> int
extern "sqlite3" fn sqlite3_column_text(stmt: ptr, index: int) -> ptr
extern "sqlite3" fn sqlite3_finalize(stmt: ptr) -> int
extern "sqlite3" fn sqlite3_bind_text(stmt: ptr, index: int, text: str, n: int, destructor: ptr) -> int
extern "sqlite3" fn sqlite3_bind_parameter_count(stmt: ptr) -> int
extern "sqlite3" fn sqlite3_last_insert_rowid(db: ptr) -> int
record SqlDb {
    handle: ptr,
    fn exec(sql: str) -> bool {
        return sqlite3_exec(self.handle, sql, ptr_null(), ptr_null(), ptr_null()) == 0
    }
    fn query(sql: str) -> [[str]] {
        let stmt_box = ptr_alloc(8)
        let rc = sqlite3_prepare_v2(self.handle, sql, -1, stmt_box, ptr_null())
        if rc != 0 { ptr_free(stmt_box) return [] }
        let stmt = ptr_read_ptr(stmt_box, 0)
        let rows: [[str]] = []
        while sqlite3_step(stmt) == 100 {
            let row: [str] = []
            for i in range(sqlite3_column_count(stmt)) {
                let text = sqlite3_column_text(stmt, i)
                row = append(row, ptr_is_null(text) ? "" : ptr_str(text))
            }
            rows = append(rows, row)
        }
        sqlite3_finalize(stmt)
        ptr_free(stmt_box)
        return rows
    }
    fn prepare_params(sql: str, params: [str]) -> ptr {
        if len(sql) > 65536 || len(params) > 500 { return ptr_null() }
        for param in params {
            if len(bytes(param)) > 1048576 { return ptr_null() }
        }
        let stmt_box = ptr_alloc(8)
        let rc = sqlite3_prepare_v2(self.handle, sql, -1, stmt_box, ptr_null())
        if rc != 0 { ptr_free(stmt_box) return ptr_null() }
        let stmt = ptr_read_ptr(stmt_box, 0)
        ptr_free(stmt_box)
        if ptr_is_null(stmt) { return ptr_null() }
        if sqlite3_bind_parameter_count(stmt) != len(params) {
            sqlite3_finalize(stmt)
            return ptr_null()
        }
        for i in range(len(params)) {
            // SQLITE_TRANSIENT is (void*)-1: SQLite copies the text.
            let bound = sqlite3_bind_text(stmt, i + 1, params[i],
                len(bytes(params[i])), ptr_from_int(-1))
            if bound != 0 { sqlite3_finalize(stmt) return ptr_null() }
        }
        return stmt
    }
    fn exec_params(sql: str, params: [str]) -> bool {
        let stmt = self.prepare_params(sql, params)
        if ptr_is_null(stmt) { return false }
        let rc = sqlite3_step(stmt)
        sqlite3_finalize(stmt)
        return rc == 100 || rc == 101
    }
    fn query_params(sql: str, params: [str]) -> [[str]] {
        let stmt = self.prepare_params(sql, params)
        if ptr_is_null(stmt) { return [] }
        let rows: [[str]] = []
        while sqlite3_step(stmt) == 100 && len(rows) < 100000 {
            let row: [str] = []
            for i in range(sqlite3_column_count(stmt)) {
                let text = sqlite3_column_text(stmt, i)
                row = append(row, ptr_is_null(text) ? "" : ptr_str(text))
            }
            rows = append(rows, row)
        }
        sqlite3_finalize(stmt)
        return rows
    }
    fn begin() -> bool { return self.exec("BEGIN IMMEDIATE") }
    fn commit() -> bool { return self.exec("COMMIT") }
    fn rollback() -> bool { return self.exec("ROLLBACK") }
    fn tx(handler: fn(SqlDb) -> bool) -> bool {
        if !self.begin() { return false }
        if !handler(self) { self.rollback() return false }
        if !self.commit() { self.rollback() return false }
        return true
    }
    fn last_insert_id() -> int { return sqlite3_last_insert_rowid(self.handle) }
    fn close() { sqlite3_close(self.handle) }
}
fn sql_open(path: str) -> SqlDb! {
    let box = ptr_alloc(8)
    let rc = sqlite3_open(path, box)
    if rc == -1 { ptr_free(box) return err("sql unavailable: libsqlite3 not found (install SQLite or set GW_LIBSQLITE3 to a bundled libsqlite3)") }
    if rc != 0 { ptr_free(box) return err("sqlite open failed") }
    let handle = ptr_read_ptr(box, 0)
    ptr_free(box)
    return ok(SqlDb{handle: handle})
}
"##;

const STD_UI: &str = r##"
// Terminal UI helpers: ANSI colors, cursor, boxes, progress bars.
// For a game canvas use game/gamegw.gw; this is for CLI tools.
fn ui_color(text: str, code: int) -> str {
    return chr(27) + "[" + str(code) + "m" + text + chr(27) + "[0m"
}
fn ui_bold(text: str) -> str { return ui_color(text, 1) }
fn ui_red(text: str) -> str { return ui_color(text, 31) }
fn ui_green(text: str) -> str { return ui_color(text, 32) }
fn ui_yellow(text: str) -> str { return ui_color(text, 33) }
fn ui_blue(text: str) -> str { return ui_color(text, 34) }
fn ui_clear() { write_str(chr(27) + "[2J" + chr(27) + "[H") }
fn ui_progress(done: int, total: int, width: int) -> str {
    let bar_width = width < 1 ? 1 : width > 200 ? 200 : width
    let clamped = done < 0 ? 0 : total > 0 && done > total ? total : done
    let filled = total > 0 ? clamped * bar_width / total : bar_width
    return "[" + repeat("#", filled) + repeat("-", bar_width - filled) + "] "
        + str(total > 0 ? clamped * 100 / total : 100) + "%"
}
fn ui_box(title: str, lines: [str]) -> str {
    let width = len(title) + 2
    for line in lines {
        if len(line) + 2 > width { width = len(line) + 2 }
    }
    let out = "+" + repeat("-", width) + "+\n"
    out = out + "| " + title + repeat(" ", width - len(title) - 1) + "|\n"
    out = out + "+" + repeat("-", width) + "+\n"
    for line in lines {
        out = out + "| " + line + repeat(" ", width - len(line) - 1) + "|\n"
    }
    return out + "+" + repeat("-", width) + "+"
}
// --- Tables, menus, and prompts (1.5.2). Terminal only. ---
fn ui_spinner(frame: int) -> str {
    let frames = ["|", "/", "-", "\\"]
    let index = frame % 4
    return frames[index < 0 ? index + 4 : index]
}
fn ui_table(headers: [str], rows: [[str]]) -> str {
    if len(headers) == 0 || len(headers) > 16 { return "" }
    let shown = len(rows) > 1000 ? slice(rows, 0, 1000) : rows
    let widths: [int] = []
    for col in range(len(headers)) {
        let width = len(headers[col])
        for row in shown {
            let cell = col < len(row) ? row[col] : ""
            if len(cell) > width { width = len(cell) }
        }
        widths = append(widths, width > 40 ? 40 : width)
    }
    let lines: [str] = []
    let head: [str] = []
    for col in range(len(headers)) {
        let cell = len(headers[col]) > 40 ? substr(headers[col], 0, 37) + "..." : headers[col]
        head = append(head, pad_end(cell, widths[col], " "))
    }
    lines = append(lines, "| " + join(head, " | ") + " |")
    let rules: [str] = []
    for col in range(len(headers)) { rules = append(rules, repeat("-", widths[col])) }
    lines = append(lines, "|-" + join(rules, "-|-") + "-|")
    for row in shown {
        let cells: [str] = []
        for col in range(len(headers)) {
            let raw = col < len(row) ? row[col] : ""
            let cell = len(raw) > 40 ? substr(raw, 0, 37) + "..." : raw
            cells = append(cells, pad_end(cell, widths[col], " "))
        }
        lines = append(lines, "| " + join(cells, " | ") + " |")
    }
    return join(lines, "\n")
}
fn ui_select_render(title: str, options: [str], selected: int) -> str {
    let lines: [str] = []
    if title != "" { lines = append(lines, title) }
    let shown = len(options) > 100 ? slice(options, 0, 100) : options
    for i in range(len(shown)) {
        let marker = i == selected ? "> " : "  "
        lines = append(lines, marker + str(i + 1) + ". " + shown[i])
    }
    return join(lines, "\n")
}
fn ui_choose(title: str, options: [str]) -> int {
    if len(options) == 0 || len(options) > 100 { return -1 }
    print(ui_select_render(title, options, -1))
    write_str("Choose 1-" + str(len(options)) + ": ")
    let parsed = parse_int_try(trim(input()))
    if len(parsed) == 0 { return -1 }
    let choice = parsed[0]
    return choice >= 1 && choice <= len(options) ? choice - 1 : -1
}
fn ui_confirm(prompt: str) -> bool {
    write_str(prompt + " [y/n] ")
    let answer = lower(trim(input()))
    return answer == "y" || answer == "yes"
}
"##;

const STD_AI: &str = r##"
// AI chat over any OpenAI-compatible HTTPS endpoint. The API key is
// read from the environment variable you name; it is never logged.
import "std:https"
fn ai_chat(base_url: str, model: str, key_env: str, prompt: str) -> str! {
    let key = env_get(key_env, "")
    if key == "" { return err("missing env " + key_env) }
    let body = "{\"model\":\"" + model + "\",\"messages\":[{\"role\":\"user\",\"content\":\""
        + json_escape(prompt) + "\"}]}"
    let headers = "Content-Type: application/json\r\nAuthorization: Bearer " + key + "\r\n"
    let response = https_request("POST", base_url + "/chat/completions", headers, body, 60000, 1048576)
    if ok text = response {
        let parsed = json_parse(text)
        if len(parsed) == 0 { return err("bad json from ai endpoint") }
        let choices = json_get(parsed[0], "choices")
        if len(choices) == 0 { return err("no choices in ai response") }
        let first = json_at(choices[0], 0)
        if len(first) == 0 { return err("no choices in ai response") }
        let message = json_get(first[0], "message")
        if len(message) == 0 { return err("no message in ai response") }
        let content = json_get(message[0], "content")
        if len(content) == 0 { return err("no content in ai response") }
        return ok(json_as_str_or(content[0], ""))
    }
    return response
}
"##;

const STD_IMAGE: &str = r##"
// PPM (P6) image write/read: the simplest real image format, no
// dependencies. Pixels are RGB bytes, row-major.
fn image_write_ppm(path: str, width: int, height: int, pixels: bytes) -> bool {
    let header = "P6\n" + str(width) + " " + str(height) + "\n255\n"
    return write_bytes(path, bytes(header) + pixels)
}
fn image_solid(width: int, height: int, r: int, g: int, b: int) -> bytes {
    let out = bytes("")
    for i in range(width * height) {
        out = out + bytes(chr(r)) + bytes(chr(g)) + bytes(chr(b))
    }
    return out
}
"##;

const STD_AUDIO: &str = r##"
// WAV (16-bit PCM mono) write: synthesize tones without dependencies.
// Playback is left to the OS player; this writes a standard file.
fn audio_wav_bytes(samples: [int], sample_rate: int) -> bytes {
    let data = bytes("")
    for sample in samples {
        let value = sample < 0 ? sample + 65536 : sample
        data = data + bytes(chr(value % 256)) + bytes(chr(value / 256))
    }
    let out = bytes("RIFF") + bytes(chr((36 + len(data)) % 256)) + bytes(chr((36 + len(data)) / 256 % 256))
        + bytes(chr(0)) + bytes(chr(0)) + bytes("WAVEfmt ") + bytes(chr(16)) + bytes(chr(0)) + bytes(chr(0)) + bytes(chr(0)) + bytes(chr(1)) + bytes(chr(0)) + bytes(chr(1)) + bytes(chr(0))
    out = out + bytes(chr(sample_rate % 256)) + bytes(chr(sample_rate / 256 % 256))
        + bytes(chr(sample_rate / 65536 % 256)) + bytes(chr(0))
    let byte_rate = sample_rate * 2
    out = out + bytes(chr(byte_rate % 256)) + bytes(chr(byte_rate / 256 % 256))
        + bytes(chr(byte_rate / 65536 % 256)) + bytes(chr(0)) + bytes(chr(2)) + bytes(chr(0)) + bytes(chr(16)) + bytes(chr(0)) + bytes("data")
    out = out + bytes(chr(len(data) % 256)) + bytes(chr(len(data) / 256 % 256))
        + bytes(chr(len(data) / 65536 % 256)) + bytes(chr(0))
    return out + data
}
fn audio_tone(freq: int, millis: int, sample_rate: int) -> [int] {
    let samples: [int] = []
    let count = sample_rate * millis / 1000
    for i in range(count) {
        let phase = float(i * freq) / float(sample_rate)
        samples = append(samples, int(sin(phase * 6.283185307) * 12000.0))
    }
    return samples
}
"##;



const STD_MATH: &str = r##"
// Statistics and number helpers over [float] / [int].
fn math_mean(xs: [float]) -> float {
    if len(xs) == 0 { return 0.0 }
    return sum(xs) / float(len(xs))
}
fn math_mean_int(xs: [int]) -> float {
    if len(xs) == 0 { return 0.0 }
    return float(sum(xs)) / float(len(xs))
}
fn math_median(xs: [float]) -> float {
    if len(xs) == 0 { return 0.0 }
    let sorted = sort(xs)
    let mid = len(sorted) / 2
    if len(sorted) % 2 == 1 { return sorted[mid] }
    return (sorted[mid - 1] + sorted[mid]) / 2.0
}
fn math_variance(xs: [float]) -> float {
    if len(xs) == 0 { return 0.0 }
    let mean = math_mean(xs)
    let total = 0.0
    for x in xs { total = total + (x - mean) * (x - mean) }
    return total / float(len(xs))
}
fn math_stddev(xs: [float]) -> float { return sqrt(math_variance(xs)) }
fn math_lerp(a: float, b: float, t: float) -> float { return a + (b - a) * t }
fn math_is_prime(n: int) -> bool {
    if n < 2 { return false }
    if n % 2 == 0 { return n == 2 }
    let d = 3
    while d * d <= n {
        if n % d == 0 { return false }
        d += 2
    }
    return true
}
fn math_factorial(n: int) -> int {
    let out = 1
    for i in range(2, n + 1) { out = out * i }
    return out
}
"##;

const STD_PATH: &str = r##"
// POSIX path helpers (forward slashes). Pure text, no filesystem access.
fn path_join(a: str, b: str) -> str {
    if a == "" { return b }
    if b == "" { return a }
    if ends_with(a, "/") { return a + b }
    return a + "/" + b
}
fn path_base(path: str) -> str {
    let slash = -1
    for i in range(len(path)) {
        if substr(path, i, i + 1) == "/" { slash = i }
    }
    return slash < 0 ? path : substr(path, slash + 1, len(path))
}
fn path_dir(path: str) -> str {
    let slash = -1
    for i in range(len(path)) {
        if substr(path, i, i + 1) == "/" { slash = i }
    }
    if slash < 0 { return "." }
    if slash == 0 { return "/" }
    return substr(path, 0, slash)
}
fn path_ext(path: str) -> str {
    let base = path_base(path)
    let dot = -1
    for i in range(len(base)) {
        if substr(base, i, i + 1) == "." { dot = i }
    }
    return dot <= 0 ? "" : substr(base, dot + 1, len(base))
}
fn path_stem(path: str) -> str {
    let base = path_base(path)
    let ext = path_ext(path)
    return ext == "" ? base : substr(base, 0, len(base) - len(ext) - 1)
}
"##;

const STD_TEXT: &str = r##"
// Text shaping helpers beyond the core builtins.
fn text_slug(text: str) -> str {
    let lowered = lower(trim(text))
    let out = ""
    let last_dash = true
    for i in range(len(lowered)) {
        let c = substr(lowered, i, i + 1)
        let code = ord(c)
        if (code >= 97 && code <= 122) || (code >= 48 && code <= 57) {
            out = out + c
            last_dash = false
        } else if !last_dash {
            out = out + "-"
            last_dash = true
        }
    }
    return ends_with(out, "-") ? substr(out, 0, len(out) - 1) : out
}
fn text_title(text: str) -> str {
    let words: [str] = []
    for word in split_ws(lower(text)) {
        words = append(words, upper(substr(word, 0, 1)) + substr(word, 1, len(word)))
    }
    return join(words, " ")
}
fn text_truncate(text: str, width: int) -> str {
    if len(text) <= width { return text }
    if width <= 3 { return substr(text, 0, width) }
    return substr(text, 0, width - 3) + "..."
}
fn text_word_count(text: str) -> int { return len(split_ws(text)) }
fn text_initials(name: str) -> str {
    let out = ""
    for word in split_ws(name) {
        out = out + upper(substr(word, 0, 1))
    }
    return out
}
"##;

const STD_TIME: &str = r##"
// Calendar helpers on epoch milliseconds (WIB, matching core dates).
fn time_add_days(ms: int, days: int) -> int { return ms + days * 86400000 }
fn time_days_between(a_ms: int, b_ms: int) -> int {
    let diff = b_ms - a_ms
    return diff >= 0 ? diff / 86400000 : -((-diff) / 86400000)
}
fn time_is_weekend(ms: int) -> bool {
    let weekday = date_parts(ms)[6]
    return weekday == 0 || weekday == 6
}
fn time_ago(ms: int) -> str {
    let seconds = (wall_ms() - ms) / 1000
    if seconds < 60 { return "just now" }
    if seconds < 3600 { return str(seconds / 60) + " minutes ago" }
    if seconds < 86400 { return str(seconds / 3600) + " hours ago" }
    return str(seconds / 86400) + " days ago"
}
"##;

const STD_UUID: &str = r##"
// UUID version 4 from cryptographic randomness (rand_bytes).
fn uuid_new() -> str {
    let raw = rand_bytes(16)
    let fixed = bytes("")
    for i in range(16) {
        let value = raw[i]
        if i == 6 { value = (value % 16) + 64 }
        if i == 8 { value = (value % 64) + 128 }
        fixed = append(fixed, value)
    }
    let text = hex(fixed)
    return substr(text, 0, 8) + "-" + substr(text, 8, 12) + "-"
        + substr(text, 12, 16) + "-" + substr(text, 16, 20) + "-"
        + substr(text, 20, 32)
}
fn uuid_nil() -> str { return "00000000-0000-0000-0000-000000000000" }
fn uuid_valid(text: str) -> bool {
    if len(text) != 36 { return false }
    for i in range(36) {
        let c = substr(text, i, i + 1)
        if i == 8 || i == 13 || i == 18 || i == 23 {
            if c != "-" { return false }
        } else {
            let code = ord(lower(c))
            let hex_digit = (code >= 48 && code <= 57) || (code >= 97 && code <= 102)
            if !hex_digit { return false }
        }
    }
    return true
}
"##;

const STD_BASE32: &str = r##"
// RFC 4648 base32 (A-Z2-7) with padding. Decoding is strict:
// uppercase alphabet, correct padding, no whitespace. Invalid
// input returns [] instead of aborting.
fn base32_encode(data: bytes) -> str {
    if len(data) > 16777216 { return "" }
    let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
    let out = ""
    let i = 0
    while i < len(data) {
        let take = len(data) - i > 5 ? 5 : len(data) - i
        let buffer = 0
        for j in range(5) {
            buffer = buffer * 256 + (j < take ? data[i + j] : 0)
        }
        let chars = take == 1 ? 2 : take == 2 ? 4 : take == 3 ? 5 : take == 4 ? 7 : 8
        for k in range(8) {
            if k < chars {
                let shift = 35 - k * 5
                let index = buffer / base32_pow(2, shift) % 32
                out = out + substr(alphabet, index, index + 1)
            } else {
                out = out + "="
            }
        }
        i += 5
    }
    return out
}
fn base32_pow(base: int, exp: int) -> int {
    let out = 1
    for i in range(exp) { out = out * base }
    return out
}
fn base32_decode(text: str) -> [bytes] {
    if len(text) % 8 != 0 || len(text) > 26843544 { return [] }
    let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
    let out = bytes("")
    let i = 0
    while i < len(text) {
        let group = substr(text, i, i + 8)
        let padding = 0
        while padding < 8 && substr(group, 7 - padding, 8 - padding) == "=" {
            padding += 1
        }
        let valid_padding = padding == 0 || padding == 1 || padding == 3
            || padding == 4 || padding == 6
        if !valid_padding { return [] }
        if i + 8 < len(text) && padding > 0 { return [] }
        let buffer = 0
        for k in range(8 - padding) {
            let index = index_of(alphabet, substr(group, k, k + 1))
            if index < 0 { return [] }
            buffer = buffer * 32 + index
        }
        for k in range(padding) { buffer = buffer * 32 }
        let take = padding == 6 ? 1 : padding == 4 ? 2 : padding == 3 ? 3
            : padding == 1 ? 4 : 5
        for j in range(take) {
            let shift = 32 - j * 8
            out = append(out, buffer / base32_pow(2, shift) % 256)
        }
        i += 8
    }
    return [out]
}
"##;

const STD_JSONPATH: &str = r##"
// Small JSONPath subset: "$", "$.name", "$.a[0].b", and
// "$[\"key with spaces\"]". No wildcards, filters, or recursion;
// an unsupported or missing path returns [] / the fallback.
// Paths are capped at 512 characters and 64 segments.
fn jsonpath_get(text: str, path: str) -> [Json] {
    if len(path) == 0 || len(path) > 512 { return [] }
    if substr(path, 0, 1) != "$" { return [] }
    let parsed = json_parse(text)
    if len(parsed) == 0 { return [] }
    let current = parsed[0]
    let i = 1
    let segments = 0
    while i < len(path) {
        segments += 1
        if segments > 64 { return [] }
        let c = substr(path, i, i + 1)
        if c == "." {
            i += 1
            let start = i
            while i < len(path) {
                let code = ord(substr(path, i, i + 1))
                let ok_char = (code >= 97 && code <= 122) || (code >= 65 && code <= 90)
                    || (code >= 48 && code <= 57) || code == 95
                if !ok_char { break }
                i += 1
            }
            if i == start { return [] }
            let next = json_get(current, substr(path, start, i))
            if len(next) == 0 { return [] }
            current = next[0]
        } else if c == "[" {
            i += 1
            if i < len(path) && substr(path, i, i + 1) == "\"" {
                let rest = substr(path, i, len(path))
                let close = index_of(substr(rest, 1, len(rest)), "\"")
                if close < 0 { return [] }
                let key = substr(rest, 1, close + 1)
                i = i + close + 2
                if i >= len(path) || substr(path, i, i + 1) != "]" { return [] }
                i += 1
                let next = json_get(current, key)
                if len(next) == 0 { return [] }
                current = next[0]
            } else {
                let start = i
                while i < len(path) && substr(path, i, i + 1) != "]" { i += 1 }
                if i >= len(path) { return [] }
                let index = parse_int_try(substr(path, start, i))
                i += 1
                if len(index) == 0 || index[0] < 0 { return [] }
                let next = json_at(current, index[0])
                if len(next) == 0 { return [] }
                current = next[0]
            }
        } else {
            return []
        }
    }
    return [current]
}
fn jsonpath_exists(text: str, path: str) -> bool {
    return len(jsonpath_get(text, path)) > 0
}
fn jsonpath_str(text: str, path: str, fallback: str) -> str {
    let found = jsonpath_get(text, path)
    return len(found) == 0 ? fallback : json_as_str_or(found[0], fallback)
}
fn jsonpath_int(text: str, path: str, fallback: int) -> int {
    let found = jsonpath_get(text, path)
    return len(found) == 0 ? fallback : json_as_int_or(found[0], fallback)
}
fn jsonpath_float(text: str, path: str, fallback: float) -> float {
    let found = jsonpath_get(text, path)
    return len(found) == 0 ? fallback : json_as_float_or(found[0], fallback)
}
fn jsonpath_bool(text: str, path: str, fallback: bool) -> bool {
    let found = jsonpath_get(text, path)
    return len(found) == 0 ? fallback : json_as_bool_or(found[0], fallback)
}
"##;

const STD_RETRY: &str = r##"
// Retry a fallible operation with capped exponential backoff.
// Attempts are clamped to 1..100, delays to 0..60000 ms; the last
// error is returned unchanged when every attempt fails.
fn backoff_delay(attempt: int, base_ms: int, cap_ms: int) -> int {
    let base = base_ms < 0 ? 0 : base_ms > 60000 ? 60000 : base_ms
    let cap = cap_ms < base ? base : cap_ms > 60000 ? 60000 : cap_ms
    let delay = base
    let i = 0
    while i < attempt && delay < cap {
        delay = delay * 2 > cap ? cap : delay * 2
        i += 1
    }
    return delay
}
fn retry[T](attempts: int, base_ms: int, cap_ms: int,
    work: fn() -> T!) -> T! {
    let total = attempts < 1 ? 1 : attempts > 100 ? 100 : attempts
    let attempt = 0
    let last: T! = err("retry: no attempt ran")
    while attempt < total {
        let result = work()
        if ok value = result { return ok(value) }
        last = result
        attempt += 1
        if attempt < total {
            let delay = backoff_delay(attempt - 1, base_ms, cap_ms)
            if delay > 0 { sleep_ms(delay) }
        }
    }
    return last
}
"##;


const STD_VALIDATE: &str = r##"
// Input validation helpers. Each check is strict about shape and
// length, and never throws: bad input is false or an err result.
fn valid_email(text: str) -> bool {
    if len(text) < 5 || len(text) > 254 { return false }
    if contains(text, " ") || contains(text, "..") { return false }
    let parts = split(text, "@")
    if len(parts) != 2 { return false }
    let local = parts[0]
    let domain = parts[1]
    if len(local) == 0 || len(local) > 64 { return false }
    if starts_with(local, ".") || ends_with(local, ".") { return false }
    if !regex_match("^[A-Za-z0-9._%+-]+$", local) { return false }
    let labels = split(domain, ".")
    if len(labels) < 2 { return false }
    for label in labels {
        if len(label) == 0 || len(label) > 63 { return false }
        if starts_with(label, "-") || ends_with(label, "-") {
            return false
        }
        if !regex_match("^[A-Za-z0-9-]+$", label) { return false }
    }
    let tld = labels[len(labels) - 1]
    return len(tld) >= 2 && regex_match("^[A-Za-z]+$", tld)
}
fn valid_url(text: str) -> bool {
    let rest = ""
    if starts_with(text, "https://") { rest = substr(text, 8, len(text)) }
    else if starts_with(text, "http://") { rest = substr(text, 7, len(text)) }
    else { return false }
    if len(rest) == 0 || contains(text, " ") { return false }
    let host = split(split(split(rest, "/")[0], "?")[0], "#")[0]
    let host_only = split(host, ":")[0]
    if host_only == "localhost" { return true }
    if valid_ipv4(host_only) { return true }
    let labels = split(host_only, ".")
    if len(labels) < 2 { return false }
    for label in labels {
        if len(label) == 0 || len(label) > 63 { return false }
        if starts_with(label, "-") || ends_with(label, "-") {
            return false
        }
        if !regex_match("^[A-Za-z0-9-]+$", label) { return false }
    }
    return len(labels[len(labels) - 1]) >= 2
}
fn valid_ipv4(text: str) -> bool {
    let parts = split(text, ".")
    if len(parts) != 4 { return false }
    for part in parts {
        if len(part) == 0 || len(part) > 3 { return false }
        if !regex_match("^[0-9]+$", part) { return false }
        if len(part) > 1 && starts_with(part, "0") { return false }
        if int(part) > 255 { return false }
    }
    return true
}
fn valid_slug(text: str) -> bool {
    return len(text) > 0 && len(text) <= 80
        && regex_match("^[a-z0-9]+(-[a-z0-9]+)*$", text)
}
fn valid_hex_color(text: str) -> bool {
    return regex_match("^#[0-9A-Fa-f]{6}$", text)
        || regex_match("^#[0-9A-Fa-f]{3}$", text)
}
fn valid_username(text: str) -> bool {
    return len(text) >= 3 && len(text) <= 30
        && regex_match("^[A-Za-z][A-Za-z0-9_.-]*$", text)
        && !contains(text, "..")
}
fn phone_id_normalize(text: str) -> str! {
    let digits = replace(replace(replace(replace(text,
        " ", ""), "-", ""), "(", ""), ")", "")
    if starts_with(digits, "+62") {
        digits = "0" + substr(digits, 3, len(digits))
    } else if starts_with(digits, "62") {
        digits = "0" + substr(digits, 2, len(digits))
    }
    if !regex_match("^08[0-9]{8,11}$", digits) {
        return err("not an Indonesian mobile number: " + text)
    }
    return ok("+62" + substr(digits, 1, len(digits)))
}
fn valid_phone_id(text: str) -> bool {
    if ok number = phone_id_normalize(text) { return len(number) > 0 }
    return false
}
"##;

const STD_MONEY: &str = r##"
// Money formatting with integer amounts only; no float rounding.
// Amounts are whole rupiah for IDR, or minor units (cents) for
// money_format. Splitting keeps the remainder in the first shares
// so the parts always add back up to the total.
fn money_group(amount: int, separator: str) -> str {
    let negative = amount < 0
    let digits = str(negative ? 0 - amount : amount)
    let out = ""
    let i = len(digits)
    while i > 0 {
        let start = i - 3
        if start < 0 { start = 0 }
        let chunk = substr(digits, start, i)
        out = out == "" ? chunk : chunk + separator + out
        i = start
    }
    return negative ? "-" + out : out
}
fn format_idr(amount: int) -> str {
    if amount < 0 { return "-Rp" + money_group(0 - amount, ".") }
    return "Rp" + money_group(amount, ".")
}
fn parse_idr(text: str) -> int! {
    let cleaned = trim(replace(replace(replace(text,
        "Rp", ""), ".", ""), " ", ""))
    let negative = starts_with(cleaned, "-")
    if negative { cleaned = substr(cleaned, 1, len(cleaned)) }
    if len(cleaned) == 0 || !regex_match("^[0-9]+$", cleaned) {
        return err("not a rupiah amount: " + text)
    }
    let value = int(cleaned)
    return ok(negative ? 0 - value : value)
}
fn money_format(cents: int, symbol: str) -> str {
    let negative = cents < 0
    let total = negative ? 0 - cents : cents
    let whole = total / 100
    let rest = total % 100
    let rest_text = rest < 10 ? "0" + str(rest) : str(rest)
    let sign = negative ? "-" : ""
    return sign + symbol + money_group(whole, ",") + "." + rest_text
}
fn money_split(amount: int, people: int) -> [int] {
    if people <= 0 { return [] }
    let base = amount / people
    let remainder = amount - base * people
    if remainder < 0 {
        base -= 1
        remainder = amount - base * people
    }
    let parts: [int] = []
    let i = 0
    while i < people {
        parts = append(parts, i < remainder ? base + 1 : base)
        i += 1
    }
    return parts
}
fn money_percent(amount: int, percent: int) -> int {
    let scaled = amount * percent
    if scaled >= 0 { return (scaled + 50) / 100 }
    return 0 - ((0 - scaled + 50) / 100)
}
"##;

const STD_GEO: &str = r##"
// Great-circle geography on a spherical Earth (radius 6371 km).
// Coordinates are decimal degrees; latitude -90..90, longitude
// -180..180. Bearings are degrees clockwise from north, 0..360.
fn geo_radians(degrees: float) -> float = degrees * pi() / 180.0
fn geo_valid(lat: float, lon: float) -> bool {
    return lat >= -90.0 && lat <= 90.0 && lon >= -180.0 && lon <= 180.0
}
fn geo_distance_km(lat1: float, lon1: float,
    lat2: float, lon2: float) -> float {
    let dlat = geo_radians(lat2 - lat1)
    let dlon = geo_radians(lon2 - lon1)
    let a = sin(dlat / 2.0) * sin(dlat / 2.0)
        + cos(geo_radians(lat1)) * cos(geo_radians(lat2))
        * sin(dlon / 2.0) * sin(dlon / 2.0)
    let clamped = a < 0.0 ? 0.0 : a > 1.0 ? 1.0 : a
    return 6371.0 * 2.0 * atan2(sqrt(clamped), sqrt(1.0 - clamped))
}
fn geo_distance_m(lat1: float, lon1: float,
    lat2: float, lon2: float) -> float {
    return geo_distance_km(lat1, lon1, lat2, lon2) * 1000.0
}
fn geo_bearing_deg(lat1: float, lon1: float,
    lat2: float, lon2: float) -> float {
    let dlon = geo_radians(lon2 - lon1)
    let y = sin(dlon) * cos(geo_radians(lat2))
    let x = cos(geo_radians(lat1)) * sin(geo_radians(lat2))
        - sin(geo_radians(lat1)) * cos(geo_radians(lat2)) * cos(dlon)
    let deg = atan2(y, x) * 180.0 / pi()
    return deg < 0.0 ? deg + 360.0 : deg
}
fn geo_midpoint(lat1: float, lon1: float,
    lat2: float, lon2: float) -> (float, float) {
    let dlon = geo_radians(lon2 - lon1)
    let bx = cos(geo_radians(lat2)) * cos(dlon)
    let by = cos(geo_radians(lat2)) * sin(dlon)
    let lat = atan2(sin(geo_radians(lat1)) + sin(geo_radians(lat2)),
        sqrt((cos(geo_radians(lat1)) + bx)
            * (cos(geo_radians(lat1)) + bx) + by * by))
    let lon = geo_radians(lon1) + atan2(by, cos(geo_radians(lat1)) + bx)
    return (lat * 180.0 / pi(), lon * 180.0 / pi())
}
"##;

const STD_SEMVER: &str = r##"
// Semantic versions (semver.org): MAJOR.MINOR.PATCH with an
// optional -prerelease. A leading "v" and +build metadata are
// accepted when parsing and dropped from the canonical form;
// build metadata never affects precedence. Each numeric part is
// at most 9 digits with no leading zero. Invalid input is false
// or an err result, never a crash.
record Semver {
    major: int,
    minor: int,
    patch: int,
    prerelease: str = ""
}
fn semver_number(text: str) -> int! {
    if len(text) == 0 || len(text) > 9
        || !regex_match("^[0-9]+$", text)
        || (len(text) > 1 && starts_with(text, "0")) {
        return err("bad version number: " + text)
    }
    return ok(int(text))
}
fn semver_parse(text: str) -> Semver! {
    let body = trim(text)
    if starts_with(body, "v") { body = substr(body, 1, len(body)) }
    let plus = split(body, "+")
    if len(plus) > 2 { return err("not a semantic version: " + text) }
    if len(plus) == 2 {
        if !regex_match("^[0-9A-Za-z-]+(\\.[0-9A-Za-z-]+)*$", plus[1]) {
            return err("not a semantic version: " + text)
        }
        body = plus[0]
    }
    let dash = split(body, "-")
    let core = split(dash[0], ".")
    if len(core) != 3 { return err("not a semantic version: " + text) }
    let numbers: [int] = []
    for part in core {
        if ok value = semver_number(part) {
            numbers = append(numbers, value)
        } else {
            return err("not a semantic version: " + text)
        }
    }
    let prerelease = ""
    if len(dash) > 1 {
        // Prerelease identifiers may contain "-" themselves.
        prerelease = substr(body, len(dash[0]) + 1, len(body))
        for ident in split(prerelease, ".") {
            if !regex_match("^[0-9A-Za-z-]+$", ident) {
                return err("not a semantic version: " + text)
            }
            if regex_match("^[0-9]+$", ident) {
                if ok value = semver_number(ident) {
                    if value < 0 {
                        return err("not a semantic version: " + text)
                    }
                } else {
                    return err("not a semantic version: " + text)
                }
            }
        }
    }
    return ok(Semver{major: numbers[0], minor: numbers[1],
        patch: numbers[2], prerelease: prerelease})
}
fn semver_valid(text: str) -> bool {
    if ok version = semver_parse(text) { return version.major >= 0 }
    return false
}
fn semver_format(version: Semver) -> str {
    let core = str(version.major) + "." + str(version.minor)
        + "." + str(version.patch)
    return version.prerelease == "" ? core
        : core + "-" + version.prerelease
}
fn semver_text_compare(a: str, b: str) -> int {
    let shared = len(a) < len(b) ? len(a) : len(b)
    for i in range(shared) {
        let diff = ord(substr(a, i, i + 1)) - ord(substr(b, i, i + 1))
        if diff != 0 { return diff < 0 ? -1 : 1 }
    }
    if len(a) == len(b) { return 0 }
    return len(a) < len(b) ? -1 : 1
}
fn semver_compare(a: str, b: str) -> int! {
    let left = Semver{major: 0, minor: 0, patch: 0}
    if ok parsed = semver_parse(a) { left = parsed }
    else { return err("not a semantic version: " + a) }
    let right = Semver{major: 0, minor: 0, patch: 0}
    if ok parsed = semver_parse(b) { right = parsed }
    else { return err("not a semantic version: " + b) }
    if left.major != right.major {
        return ok(left.major < right.major ? -1 : 1)
    }
    if left.minor != right.minor {
        return ok(left.minor < right.minor ? -1 : 1)
    }
    if left.patch != right.patch {
        return ok(left.patch < right.patch ? -1 : 1)
    }
    if left.prerelease == right.prerelease { return ok(0) }
    if left.prerelease == "" { return ok(1) }
    if right.prerelease == "" { return ok(-1) }
    let la = split(left.prerelease, ".")
    let ra = split(right.prerelease, ".")
    let shared = len(la) < len(ra) ? len(la) : len(ra)
    for i in range(shared) {
        if la[i] != ra[i] {
            let lnum = regex_match("^[0-9]+$", la[i])
            let rnum = regex_match("^[0-9]+$", ra[i])
            if lnum && rnum {
                return ok(int(la[i]) < int(ra[i]) ? -1 : 1)
            }
            if lnum { return ok(-1) }
            if rnum { return ok(1) }
            return ok(semver_text_compare(la[i], ra[i]))
        }
    }
    if len(la) == len(ra) { return ok(0) }
    return ok(len(la) < len(ra) ? -1 : 1)
}
"##;

const STD_UNITS: &str = r##"
// Human sizes and durations. Bytes use binary steps (1 KB =
// 1024 B) with one decimal, up to TB; durations are exact
// composites like "1h 30m 5s". The parsers accept what the
// formatters print, plus plain numbers (bytes / milliseconds)
// and decimals like "1.5 KB" or "1.5s", rounded to the nearest
// byte or millisecond. Garbage and negative input are err
// results, never a crash; negative values only format, with a
// leading "-".
fn units_number(text: str) -> [int] {
    let parts = split(text, ".")
    if len(parts) > 2 { return [] }
    if len(parts[0]) == 0 || len(parts[0]) > 15
        || !regex_match("^[0-9]+$", parts[0]) {
        return []
    }
    let frac = 0
    let digits = 0
    if len(parts) == 2 {
        if len(parts[1]) == 0 || len(parts[1]) > 6
            || !regex_match("^[0-9]+$", parts[1]) {
            return []
        }
        frac = int(parts[1])
        digits = len(parts[1])
    }
    return [int(parts[0]), frac, digits]
}
fn units_scaled(number: [int], unit: int) -> int! {
    if number[0] > 9000000000000000 / unit {
        return err("value too large")
    }
    let scale = 1
    for i in range(number[2]) { scale = scale * 10 }
    let extra = (number[1] * unit + scale / 2) / scale
    return ok(number[0] * unit + extra)
}
fn format_bytes(size: int) -> str {
    let units = ["B", "KB", "MB", "GB", "TB"]
    let negative = size < 0
    let value = negative ? 0 - size : size
    let unit = 1
    let index = 0
    while index < 4 && value >= unit * 1024 {
        unit = unit * 1024
        index += 1
    }
    let sign = negative ? "-" : ""
    if index == 0 { return sign + str(value) + " B" }
    let whole = value / unit
    let rest = value % unit
    let tenths = (rest * 10 + unit / 2) / unit
    if tenths == 10 {
        whole += 1
        tenths = 0
    }
    if whole == 1024 && index < 4 {
        return sign + "1 " + units[index + 1]
    }
    if tenths == 0 { return sign + str(whole) + " " + units[index] }
    return sign + str(whole) + "." + str(tenths) + " " + units[index]
}
fn parse_bytes(text: str) -> int! {
    let body = trim(text)
    let lowered = lower(body)
    let unit = 1
    let number_text = body
    if ends_with(lowered, "kb") {
        unit = 1024
        number_text = substr(body, 0, len(body) - 2)
    } else if ends_with(lowered, "mb") {
        unit = 1024 * 1024
        number_text = substr(body, 0, len(body) - 2)
    } else if ends_with(lowered, "gb") {
        unit = 1024 * 1024 * 1024
        number_text = substr(body, 0, len(body) - 2)
    } else if ends_with(lowered, "tb") {
        unit = 1024 * 1024 * 1024 * 1024
        number_text = substr(body, 0, len(body) - 2)
    } else if ends_with(lowered, "b") {
        number_text = substr(body, 0, len(body) - 1)
    }
    let number = units_number(trim(number_text))
    if len(number) == 0 { return err("not a byte size: " + text) }
    if ok value = units_scaled(number, unit) { return ok(value) }
    return err("byte size too large: " + text)
}
fn format_duration_ms(ms: int) -> str {
    let negative = ms < 0
    let rest = negative ? 0 - ms : ms
    let hours = rest / 3600000
    rest = rest % 3600000
    let minutes = rest / 60000
    rest = rest % 60000
    let seconds = rest / 1000
    let millis = rest % 1000
    let parts: [str] = []
    if hours > 0 { parts = append(parts, str(hours) + "h") }
    if minutes > 0 { parts = append(parts, str(minutes) + "m") }
    if seconds > 0 { parts = append(parts, str(seconds) + "s") }
    if millis > 0 || len(parts) == 0 {
        parts = append(parts, str(millis) + "ms")
    }
    return (negative ? "-" : "") + join(parts, " ")
}
fn parse_duration_ms(text: str) -> int! {
    let body = lower(trim(text))
    if len(body) == 0 { return err("not a duration: " + text) }
    let plain = units_number(body)
    if len(plain) > 0 {
        if ok value = units_scaled(plain, 1) { return ok(value) }
        return err("duration too large: " + text)
    }
    let total = 0
    let seen = false
    let i = 0
    while i < len(body) {
        while i < len(body) && substr(body, i, i + 1) == " " { i += 1 }
        if i >= len(body) { break }
        let start = i
        while i < len(body) {
            let c = substr(body, i, i + 1)
            let code = ord(c)
            if (code >= 48 && code <= 57) || c == "." { i += 1 }
            else { break }
        }
        if start == i { return err("not a duration: " + text) }
        let number = units_number(substr(body, start, i))
        if len(number) == 0 { return err("not a duration: " + text) }
        while i < len(body) && substr(body, i, i + 1) == " " { i += 1 }
        if i >= len(body) { return err("not a duration: " + text) }
        let unit = 0
        if substr(body, i, i + 1) == "m" && i + 1 < len(body)
            && substr(body, i + 1, i + 2) == "s" {
            unit = 1
            i += 2
        } else if substr(body, i, i + 1) == "s" {
            unit = 1000
            i += 1
        } else if substr(body, i, i + 1) == "m" {
            unit = 60000
            i += 1
        } else if substr(body, i, i + 1) == "h" {
            unit = 3600000
            i += 1
        } else {
            return err("not a duration: " + text)
        }
        if ok value = units_scaled(number, unit) {
            total += value
        } else {
            return err("duration too large: " + text)
        }
        if total > 9000000000000000 {
            return err("duration too large: " + text)
        }
        seen = true
    }
    if !seen { return err("not a duration: " + text) }
    return ok(total)
}
"##;



const STD_CACHE: &str = r##"
// Least-recently-used string cache with optional TTL. Time is a
// parameter (milliseconds) so callers and tests control the
// clock; ttl_ms <= 0 means entries never expire. Capacity <= 0
// means unbounded. get() refreshes recency and drops expired
// entries instead of returning them.
fn cache_put_str(xs: [str], at: int, value: str) -> [str] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn cache_put_int(xs: [int], at: int, value: int) -> [int] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
record Cache {
    keys: [str],
    vals: [str],
    expires: [int],
    capacity: int,
    ttl_ms: int,
    fn find(key: str) -> int {
        let i = 0
        while i < len(self.keys) {
            if self.keys[i] == key { return i }
            i += 1
        }
        return -1
    }
    fn drop_at(at: int) {
        self.keys = concat(slice(self.keys, 0, at),
            slice(self.keys, at + 1, len(self.keys)))
        self.vals = concat(slice(self.vals, 0, at),
            slice(self.vals, at + 1, len(self.vals)))
        self.expires = concat(slice(self.expires, 0, at),
            slice(self.expires, at + 1, len(self.expires)))
    }
    fn touch(at: int) {
        let key = self.keys[at]
        let value = self.vals[at]
        let expiry = self.expires[at]
        self.drop_at(at)
        self.keys = append(self.keys, key)
        self.vals = append(self.vals, value)
        self.expires = append(self.expires, expiry)
    }
    fn get(key: str, now_ms: int) -> str? {
        let at = self.find(key)
        if at < 0 { return none }
        if self.expires[at] > 0 && now_ms >= self.expires[at] {
            self.drop_at(at)
            return none
        }
        let value = self.vals[at]
        self.touch(at)
        return value
    }
    fn set(key: str, value: str, now_ms: int) {
        let expiry = self.ttl_ms > 0 ? now_ms + self.ttl_ms : 0
        let at = self.find(key)
        if at >= 0 {
            self.vals = cache_put_str(self.vals, at, value)
            self.expires = cache_put_int(self.expires, at, expiry)
            self.touch(at)
            return
        }
        self.keys = append(self.keys, key)
        self.vals = append(self.vals, value)
        self.expires = append(self.expires, expiry)
        if self.capacity > 0 {
            while len(self.keys) > self.capacity { self.drop_at(0) }
        }
    }
    fn del(key: str) -> bool {
        let at = self.find(key)
        if at < 0 { return false }
        self.drop_at(at)
        return true
    }
    fn size() -> int = len(self.keys)
    fn clear() {
        self.keys = []
        self.vals = []
        self.expires = []
    }
}
fn cache_new(capacity: int, ttl_ms: int) -> Cache {
    return Cache{keys: [], vals: [], expires: [],
        capacity: capacity, ttl_ms: ttl_ms}
}
"##;

const STD_RATELIMIT: &str = r##"
// Per-key token bucket rate limiter. Time is a parameter
// (milliseconds) so callers and tests control the clock. A new
// key starts with a full bucket; allow() refills by elapsed
// time, capped at capacity, and spends one token when allowed.
fn rl_put_float(xs: [float], at: int, value: float) -> [float] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn rl_put_int(xs: [int], at: int, value: int) -> [int] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
record RateLimit {
    keys: [str],
    tokens: [float],
    updated: [int],
    capacity: float,
    refill_per_sec: float,
    fn find(key: str) -> int {
        let i = 0
        while i < len(self.keys) {
            if self.keys[i] == key { return i }
            i += 1
        }
        return -1
    }
    fn refill(at: int, now_ms: int) {
        if now_ms > self.updated[at] {
            let gained = float(now_ms - self.updated[at]) / 1000.0
                * self.refill_per_sec
            let refilled = self.tokens[at] + gained
            if refilled > self.capacity { refilled = self.capacity }
            self.tokens = rl_put_float(self.tokens, at, refilled)
            self.updated = rl_put_int(self.updated, at, now_ms)
        }
    }
    fn ensure(key: str, now_ms: int) -> int {
        let at = self.find(key)
        if at >= 0 { return at }
        self.keys = append(self.keys, key)
        self.tokens = append(self.tokens, self.capacity)
        self.updated = append(self.updated, now_ms)
        return len(self.keys) - 1
    }
    fn allow(key: str, now_ms: int) -> bool {
        let at = self.ensure(key, now_ms)
        self.refill(at, now_ms)
        if self.tokens[at] >= 1.0 {
            self.tokens = rl_put_float(self.tokens, at,
                self.tokens[at] - 1.0)
            return true
        }
        return false
    }
    fn remaining(key: str, now_ms: int) -> float {
        let at = self.ensure(key, now_ms)
        self.refill(at, now_ms)
        return self.tokens[at]
    }
    fn reset(key: str) -> bool {
        let at = self.find(key)
        if at < 0 { return false }
        self.keys = concat(slice(self.keys, 0, at),
            slice(self.keys, at + 1, len(self.keys)))
        self.tokens = concat(slice(self.tokens, 0, at),
            slice(self.tokens, at + 1, len(self.tokens)))
        self.updated = concat(slice(self.updated, 0, at),
            slice(self.updated, at + 1, len(self.updated)))
        return true
    }
}
fn ratelimit_new(capacity: float, refill_per_sec: float) -> RateLimit {
    return RateLimit{keys: [], tokens: [], updated: [],
        capacity: capacity, refill_per_sec: refill_per_sec}
}
"##;

const STD_DIFF: &str = r##"
// Line diff by longest common subsequence. Output lines carry a
// two-character prefix: "  " unchanged, "- " removed, "+ "
// added. The table is quadratic in line count, which suits
// config and text files, not megabyte logs.
fn diff_lines(before: str, after: str) -> [str] {
    let a = before == "" ? [] : split(before, "\n")
    let b = after == "" ? [] : split(after, "\n")
    let n = len(a)
    let m = len(b)
    // dp[i][j] in a map keyed "i,j"; missing means 0.
    let dp: {str: int} = {}
    let i = n - 1
    while i >= 0 {
        let j = m - 1
        while j >= 0 {
            if a[i] == b[j] {
                dp[str(i) + "," + str(j)] =
                    map_get(dp, str(i + 1) + "," + str(j + 1), 0) + 1
            } else {
                let down = map_get(dp, str(i + 1) + "," + str(j), 0)
                let right = map_get(dp, str(i) + "," + str(j + 1), 0)
                dp[str(i) + "," + str(j)] = down > right ? down : right
            }
            j -= 1
        }
        i -= 1
    }
    let out: [str] = []
    let x = 0
    let y = 0
    while x < n && y < m {
        if a[x] == b[y] {
            out = append(out, "  " + a[x])
            x += 1
            y += 1
        } else if map_get(dp, str(x + 1) + "," + str(y), 0)
                >= map_get(dp, str(x) + "," + str(y + 1), 0) {
            out = append(out, "- " + a[x])
            x += 1
        } else {
            out = append(out, "+ " + b[y])
            y += 1
        }
    }
    while x < n {
        out = append(out, "- " + a[x])
        x += 1
    }
    while y < m {
        out = append(out, "+ " + b[y])
        y += 1
    }
    return out
}
fn diff_changed(before: str, after: str) -> bool = before != after
fn diff_count(before: str, after: str) -> int {
    let n = 0
    for line in diff_lines(before, after) {
        if !starts_with(line, "  ") { n += 1 }
    }
    return n
}
"##;

const STD_HEAP: &str = r##"
// Min-heap priority queue of strings. The smallest priority
// pops first (deadlines, distances); equal priorities pop in
// insertion order, so scheduling stays stable. push/pop are
// logarithmic; peek/size/empty are constant time.
fn heap_put_str(xs: [str], at: int, value: str) -> [str] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn heap_put_int(xs: [int], at: int, value: int) -> [int] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
record Heap {
    values: [str],
    priorities: [int],
    seqs: [int],
    next_seq: int,
    fn before(a: int, b: int) -> bool {
        if self.priorities[a] != self.priorities[b] {
            return self.priorities[a] < self.priorities[b]
        }
        return self.seqs[a] < self.seqs[b]
    }
    fn swap(a: int, b: int) {
        let value = self.values[a]
        let priority = self.priorities[a]
        let seq = self.seqs[a]
        self.values = heap_put_str(self.values, a, self.values[b])
        self.priorities = heap_put_int(self.priorities, a,
            self.priorities[b])
        self.seqs = heap_put_int(self.seqs, a, self.seqs[b])
        self.values = heap_put_str(self.values, b, value)
        self.priorities = heap_put_int(self.priorities, b, priority)
        self.seqs = heap_put_int(self.seqs, b, seq)
    }
    fn push(value: str, priority: int) {
        self.values = append(self.values, value)
        self.priorities = append(self.priorities, priority)
        self.seqs = append(self.seqs, self.next_seq)
        self.next_seq += 1
        let at = len(self.values) - 1
        while at > 0 {
            let parent = (at - 1) / 2
            if !self.before(at, parent) { break }
            self.swap(at, parent)
            at = parent
        }
    }
    fn pop() -> str? {
        if len(self.values) == 0 { return none }
        let value = self.values[0]
        let last = len(self.values) - 1
        if last == 0 {
            self.values = []
            self.priorities = []
            self.seqs = []
            return value
        }
        self.values = heap_put_str(self.values, 0, self.values[last])
        self.priorities = heap_put_int(self.priorities, 0,
            self.priorities[last])
        self.seqs = heap_put_int(self.seqs, 0, self.seqs[last])
        self.values = slice(self.values, 0, last)
        self.priorities = slice(self.priorities, 0, last)
        self.seqs = slice(self.seqs, 0, last)
        let at = 0
        while true {
            let left = at * 2 + 1
            let right = left + 1
            let best = at
            if left < len(self.values) && self.before(left, best) {
                best = left
            }
            if right < len(self.values) && self.before(right, best) {
                best = right
            }
            if best == at { break }
            self.swap(at, best)
            at = best
        }
        return value
    }
    fn peek() -> str? {
        if len(self.values) == 0 { return none }
        let value = self.values[0]
        return value
    }
    fn peek_priority() -> int? {
        if len(self.priorities) == 0 { return none }
        let priority = self.priorities[0]
        return priority
    }
    fn size() -> int = len(self.values)
    fn empty() -> bool = len(self.values) == 0
    fn clear() {
        self.values = []
        self.priorities = []
        self.seqs = []
    }
}
fn heap_new() -> Heap {
    return Heap{values: [], priorities: [], seqs: [], next_seq: 0}
}
"##;

const STD_BLOOM: &str = r##"
// Bloom filter for strings: has() may return a false positive
// but never a false negative for added text, which suits dedup
// and "probably seen" checks before an exact lookup. Positions
// come from double hashing over one SHA-256 digest. Roughly 10
// bits per expected item with 7 hashes gives about 1% false
// positives. bloom_new clamps size_bits to 64..1048576 and
// hashes to 1..16 (hashes <= 0 means 3), so a bad size cannot
// allocate without bound.
fn bloom_put_bool(xs: [bool], at: int, value: bool) -> [bool] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn bloom_blank(size_bits: int) -> [bool] {
    let bits: [bool] = []
    let i = 0
    while i < size_bits {
        bits = append(bits, false)
        i += 1
    }
    return bits
}
record Bloom {
    bits: [bool],
    hashes: int,
    added: int,
    fn positions(text: str) -> [int] {
        let size = len(self.bits)
        if size == 0 { return [] }
        let digest = sha256(bytes(text))
        let h1 = 0
        let i = 0
        while i < 8 {
            h1 = (h1 * 257 + digest[i]) % size
            i += 1
        }
        let h2 = 0
        while i < 16 {
            h2 = (h2 * 257 + digest[i]) % size
            i += 1
        }
        if size > 1 { h2 = h2 % (size - 1) + 1 } else { h2 = 1 }
        let rounds = self.hashes
        if rounds < 1 { rounds = 1 }
        if rounds > 16 { rounds = 16 }
        let out: [int] = []
        let k = 0
        while k < rounds {
            out = append(out, (h1 + k * h2) % size)
            k += 1
        }
        return out
    }
    fn add(text: str) {
        for at in self.positions(text) {
            self.bits = bloom_put_bool(self.bits, at, true)
        }
        self.added += 1
    }
    fn has(text: str) -> bool {
        if len(self.bits) == 0 { return false }
        for at in self.positions(text) {
            if !self.bits[at] { return false }
        }
        return true
    }
    fn count() -> int = self.added
    fn capacity() -> int = len(self.bits)
    fn load() -> float {
        if len(self.bits) == 0 { return 0.0 }
        let set = 0
        for bit in self.bits {
            if bit { set += 1 }
        }
        return float(set) / float(len(self.bits))
    }
    fn clear() {
        self.bits = bloom_blank(len(self.bits))
        self.added = 0
    }
}
fn bloom_new(size_bits: int, hashes: int) -> Bloom {
    let size = size_bits
    if size < 64 { size = 64 }
    if size > 1048576 { size = 1048576 }
    let rounds = hashes
    if rounds <= 0 { rounds = 3 }
    if rounds > 16 { rounds = 16 }
    return Bloom{bits: bloom_blank(size), hashes: rounds, added: 0}
}
"##;

const STD_TRIE: &str = r##"
// Trie (prefix tree) of strings for autocomplete and command
// completion. Matching is exact and case-sensitive, per code
// point. add() returns true only for a new word and ignores
// the empty word; del() unmarks a word but keeps its nodes, so
// shared prefixes survive. complete() returns matches sorted,
// with limit <= 0 meaning all of them.
fn trie_put_bool(xs: [bool], at: int, value: bool) -> [bool] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn trie_put_strs(xs: [[str]], at: int, value: [str]) -> [[str]] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn trie_put_ints(xs: [[int]], at: int, value: [int]) -> [[int]] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
record Trie {
    chars: [[str]],
    nodes: [[int]],
    ends: [bool],
    total: int,
    fn child(node: int, ch: str) -> int {
        let i = 0
        while i < len(self.chars[node]) {
            if self.chars[node][i] == ch {
                return self.nodes[node][i]
            }
            i += 1
        }
        return -1
    }
    fn walk(text: str) -> int {
        let node = 0
        let i = 0
        while i < len(text) {
            node = self.child(node, text[i])
            if node < 0 { return -1 }
            i += 1
        }
        return node
    }
    fn add(word: str) -> bool {
        if word == "" { return false }
        let node = 0
        let i = 0
        while i < len(word) {
            let ch = word[i]
            let next = self.child(node, ch)
            if next < 0 {
                next = len(self.ends)
                let no_chars: [str] = []
                let no_nodes: [int] = []
                self.chars = append(self.chars, no_chars)
                self.nodes = append(self.nodes, no_nodes)
                self.ends = append(self.ends, false)
                self.chars = trie_put_strs(self.chars, node,
                    append(self.chars[node], ch))
                self.nodes = trie_put_ints(self.nodes, node,
                    append(self.nodes[node], next))
            }
            node = next
            i += 1
        }
        if self.ends[node] { return false }
        self.ends = trie_put_bool(self.ends, node, true)
        self.total += 1
        return true
    }
    fn has(word: str) -> bool {
        if word == "" { return false }
        let node = self.walk(word)
        return node >= 0 && self.ends[node]
    }
    fn has_prefix(prefix: str) -> bool = self.walk(prefix) >= 0
    fn collect(node: int, prefix: str, out: [str]) -> [str] {
        if self.ends[node] { out = append(out, prefix) }
        let i = 0
        while i < len(self.chars[node]) {
            out = self.collect(self.nodes[node][i],
                prefix + self.chars[node][i], out)
            i += 1
        }
        return out
    }
    fn complete(prefix: str, limit: int) -> [str] {
        let node = self.walk(prefix)
        if node < 0 { return [] }
        let empty: [str] = []
        let found = sort(self.collect(node, prefix, empty))
        if limit > 0 && len(found) > limit {
            return slice(found, 0, limit)
        }
        return found
    }
    fn del(word: str) -> bool {
        if word == "" { return false }
        let node = self.walk(word)
        if node < 0 || !self.ends[node] { return false }
        self.ends = trie_put_bool(self.ends, node, false)
        self.total -= 1
        return true
    }
    fn size() -> int = self.total
    fn clear() {
        let no_chars: [str] = []
        let no_nodes: [int] = []
        self.chars = [no_chars]
        self.nodes = [no_nodes]
        self.ends = [false]
        self.total = 0
    }
}
fn trie_new() -> Trie {
    let no_chars: [str] = []
    let no_nodes: [int] = []
    return Trie{chars: [no_chars], nodes: [no_nodes],
        ends: [false], total: 0}
}
"##;

const STD_HASH: &str = r##"
// Non-cryptographic 32-bit hashes over the UTF-8 bytes of text,
// for bucketing, sharding, and cache keys. Not for passwords or
// integrity checks; use sha256/crc32 builtins for those. Results
// are unsigned 32-bit values held in an int.
fn hash_fnv1a(text: str) -> int {
    let raw = bytes(text)
    let h = 2166136261
    for i in range(len(raw)) {
        h = ((h ^ raw[i]) * 16777619) & 4294967295
    }
    return h
}
fn hash_djb2(text: str) -> int {
    let raw = bytes(text)
    let h = 5381
    for i in range(len(raw)) {
        h = (h * 33 + raw[i]) & 4294967295
    }
    return h
}
// FNV-1a as exactly 8 lowercase hex digits, zero padded, so it
// can be used directly in file names and cache keys.
fn hash_hex(text: str) -> str {
    let digits = "0123456789abcdef"
    let value = hash_fnv1a(text)
    let out = ""
    for i in range(8) {
        let digit = value % 16
        out = substr(digits, digit, digit + 1) + out
        value = value / 16
    }
    return out
}
// Stable bucket in 0..buckets for the same text; buckets <= 0
// yields 0 instead of dividing by zero.
fn hash_bucket(text: str, buckets: int) -> int {
    if buckets <= 0 { return 0 }
    return hash_fnv1a(text) % buckets
}
"##;

const STD_COLOR: &str = r##"
// RGB color helpers over "#rrggbb" text. Parsing also accepts
// "rrggbb" and the short "#rgb" form; invalid input yields []
// from color_parse and "" from the text-returning helpers.
fn color_clamp(value: int) -> int {
    if value < 0 { return 0 }
    if value > 255 { return 255 }
    return value
}
fn color_byte_hex(value: int) -> str {
    let digits = "0123456789abcdef"
    let v = color_clamp(value)
    return substr(digits, v / 16, v / 16 + 1) +
        substr(digits, v % 16, v % 16 + 1)
}
fn color_hex(r: int, g: int, b: int) -> str {
    return "#" + color_byte_hex(r) + color_byte_hex(g) + color_byte_hex(b)
}
fn color_digit(text: str, at: int) -> int {
    return index_of("0123456789abcdef", substr(text, at, at + 1))
}
fn color_parse(text: str) -> [int] {
    let body = lower(trim(text))
    if starts_with(body, "#") { body = substr(body, 1, len(body)) }
    if len(body) == 3 {
        body = substr(body, 0, 1) + substr(body, 0, 1) +
            substr(body, 1, 2) + substr(body, 1, 2) +
            substr(body, 2, 3) + substr(body, 2, 3)
    }
    if len(body) != 6 {
        let empty: [int] = []
        return empty
    }
    let out: [int] = []
    for i in range(3) {
        let hi = color_digit(body, i * 2)
        let lo = color_digit(body, i * 2 + 1)
        if hi < 0 || lo < 0 {
            let empty: [int] = []
            return empty
        }
        out = append(out, hi * 16 + lo)
    }
    return out
}
// Blend two colors: t = 0 gives a, t = 1 gives b, clamped.
fn color_mix(a: str, b: str, t: float) -> str {
    let from = color_parse(a)
    let to = color_parse(b)
    if len(from) != 3 || len(to) != 3 { return "" }
    let k = t
    if k < 0.0 { k = 0.0 }
    if k > 1.0 { k = 1.0 }
    let mixed: [int] = []
    for i in range(3) {
        mixed = append(mixed,
            int(float(from[i]) * (1.0 - k) + float(to[i]) * k + 0.5))
    }
    return color_hex(mixed[0], mixed[1], mixed[2])
}
// Perceived brightness 0.0 (black) to 1.0 (white).
fn color_brightness(r: int, g: int, b: int) -> float {
    return (0.299 * float(color_clamp(r)) +
        0.587 * float(color_clamp(g)) +
        0.114 * float(color_clamp(b))) / 255.0
}
// Readable text color on a background: black on light, white on
// dark, "" when the background does not parse.
fn color_text_on(background: str) -> str {
    let rgb = color_parse(background)
    if len(rgb) != 3 { return "" }
    if color_brightness(rgb[0], rgb[1], rgb[2]) > 0.6 {
        return "#000000"
    }
    return "#ffffff"
}
"##;


const STD_FUZZY: &str = r##"
// Approximate string matching by Levenshtein edit distance,
// counted per code point, for typo-tolerant lookup, "did you
// mean" suggestions, and deduplication. Matching is exact about
// case; lower() both sides first for case-insensitive use.
fn fuzzy_min3(a: int, b: int, c: int) -> int {
    let m = a
    if b < m { m = b }
    if c < m { m = c }
    return m
}
// Insertions, deletions, and substitutions needed to turn a
// into b; 0 when equal, len of the other when one is empty.
// Quadratic in the two lengths.
fn fuzzy_distance(a: str, b: str) -> int {
    let prev: [int] = []
    for j in range(len(b) + 1) {
        prev = append(prev, j)
    }
    for i in range(len(a)) {
        let cur: [int] = [i + 1]
        for j in range(len(b)) {
            let cost = 1
            if a[i] == b[j] { cost = 0 }
            cur = append(cur, fuzzy_min3(prev[j + 1] + 1,
                cur[j] + 1, prev[j] + cost))
        }
        prev = cur
    }
    return prev[len(b)]
}
// 1.0 for equal strings, 0.0 when nothing is shared; two empty
// strings are a perfect match.
fn fuzzy_similarity(a: str, b: str) -> float {
    let longest = len(a)
    if len(b) > longest { longest = len(b) }
    if longest == 0 { return 1.0 }
    return 1.0 - float(fuzzy_distance(a, b)) / float(longest)
}
// The candidate with the smallest distance to word, the first
// one on a tie, or none when there are no candidates.
fn fuzzy_closest(word: str, candidates: [str]) -> str? {
    if len(candidates) == 0 { return none }
    let best = 0
    let best_distance = fuzzy_distance(word, candidates[0])
    for i in range(1, len(candidates)) {
        let d = fuzzy_distance(word, candidates[i])
        if d < best_distance {
            best = i
            best_distance = d
        }
    }
    let value = candidates[best]
    return value
}
fn fuzzy_put_str(xs: [str], at: int, value: str) -> [str] {
    let out: [str] = []
    for i in range(len(xs)) {
        if i == at {
            out = append(out, value)
        } else {
            out = append(out, xs[i])
        }
    }
    return out
}
fn fuzzy_put_int(xs: [int], at: int, value: int) -> [int] {
    let out: [int] = []
    for i in range(len(xs)) {
        if i == at {
            out = append(out, value)
        } else {
            out = append(out, xs[i])
        }
    }
    return out
}
// Every candidate within max_distance edits of word, closest
// first; equal distances keep candidate order. A negative
// max_distance matches nothing.
fn fuzzy_matches(word: str, candidates: [str],
        max_distance: int) -> [str] {
    let names: [str] = []
    let dists: [int] = []
    if max_distance < 0 { return names }
    for i in range(len(candidates)) {
        let d = fuzzy_distance(word, candidates[i])
        if d <= max_distance {
            names = append(names, candidates[i])
            dists = append(dists, d)
        }
    }
    for i in range(len(names)) {
        for j in range(len(names) - 1 - i) {
            if dists[j] > dists[j + 1] {
                let name = names[j]
                names = fuzzy_put_str(names, j, names[j + 1])
                names = fuzzy_put_str(names, j + 1, name)
                let d = dists[j]
                dists = fuzzy_put_int(dists, j, dists[j + 1])
                dists = fuzzy_put_int(dists, j + 1, d)
            }
        }
    }
    return names
}
"##;

const STD_GLOB: &str = r##"
// Shell-style glob matching over code points: * matches any
// run (including empty), ? matches exactly one code point,
// [abc] and [a-z] match one code point from a set or range,
// [!abc] and [^abc] negate the set, and a backslash makes the
// next character literal. An unterminated [ is a literal [.
// Matching is case-sensitive and has no path separator rule:
// * crosses / like any other character.
record GlobPat {
    kinds: [int],
    lits: [str],
    classes: [str],
    negs: [bool],
}
fn glob_parse(pattern: str) -> GlobPat {
    let kinds: [int] = []
    let lits: [str] = []
    let classes: [str] = []
    let negs: [bool] = []
    let i = 0
    while i < len(pattern) {
        let ch = pattern[i]
        if ch == "\\" && i + 1 < len(pattern) {
            kinds = append(kinds, 0)
            lits = append(lits, pattern[i + 1])
            classes = append(classes, "")
            negs = append(negs, false)
            i += 2
        } else if ch == "*" {
            kinds = append(kinds, 2)
            lits = append(lits, "")
            classes = append(classes, "")
            negs = append(negs, false)
            i += 1
        } else if ch == "?" {
            kinds = append(kinds, 1)
            lits = append(lits, "")
            classes = append(classes, "")
            negs = append(negs, false)
            i += 1
        } else if ch == "[" {
            let j = i + 1
            let neg = false
            if j < len(pattern) &&
                    (pattern[j] == "!" || pattern[j] == "^") {
                neg = true
                j += 1
            }
            let start = j
            if j < len(pattern) && pattern[j] == "]" { j += 1 }
            while j < len(pattern) && pattern[j] != "]" {
                if pattern[j] == "\\" && j + 1 < len(pattern) {
                    j += 1
                }
                j += 1
            }
            if j >= len(pattern) {
                kinds = append(kinds, 0)
                lits = append(lits, "[")
                classes = append(classes, "")
                negs = append(negs, false)
                i += 1
            } else {
                let body = ""
                for k in range(start, j) {
                    body += pattern[k]
                }
                kinds = append(kinds, 3)
                lits = append(lits, "")
                classes = append(classes, body)
                negs = append(negs, neg)
                i = j + 1
            }
        } else {
            kinds = append(kinds, 0)
            lits = append(lits, ch)
            classes = append(classes, "")
            negs = append(negs, false)
            i += 1
        }
    }
    return GlobPat{kinds: kinds, lits: lits, classes: classes,
        negs: negs}
}
// UTF-8 byte order is code point order, so a bytewise
// comparison orders single code points for [a-z] ranges.
fn glob_str_le(a: str, b: str) -> bool {
    let raw_a = bytes(a)
    let raw_b = bytes(b)
    let n = len(raw_a)
    if len(raw_b) < n { n = len(raw_b) }
    for i in range(n) {
        if raw_a[i] != raw_b[i] { return raw_a[i] < raw_b[i] }
    }
    return len(raw_a) <= len(raw_b)
}
fn glob_class_has(body: str, ch: str) -> bool {
    let i = 0
    while i < len(body) {
        let lo = body[i]
        if lo == "\\" && i + 1 < len(body) {
            i += 1
            lo = body[i]
        }
        if i + 2 < len(body) && body[i + 1] == "-" {
            let hi = body[i + 2]
            let step = 3
            if hi == "\\" && i + 3 < len(body) {
                hi = body[i + 3]
                step = 4
            }
            if glob_str_le(lo, ch) && glob_str_le(ch, hi) { return true }
            i += step
        } else {
            if lo == ch { return true }
            i += 1
        }
    }
    return false
}
fn glob_token_match(pat: GlobPat, at: int, ch: str) -> bool {
    if pat.kinds[at] == 1 { return true }
    if pat.kinds[at] == 3 {
        let inside = glob_class_has(pat.classes[at], ch)
        if pat.negs[at] { return !inside }
        return inside
    }
    return pat.lits[at] == ch
}
fn glob_put_bool(xs: [bool], at: int, value: bool) -> [bool] {
    let out: [bool] = []
    for i in range(len(xs)) {
        if i == at {
            out = append(out, value)
        } else {
            out = append(out, xs[i])
        }
    }
    return out
}
// Whole-string match, dynamic programming over pattern tokens
// and text, so many * tokens stay polynomial.
fn glob_match(pattern: str, text: str) -> bool {
    let pat = glob_parse(pattern)
    let prev: [bool] = [true]
    for j in range(len(text)) {
        prev = append(prev, false)
    }
    for t in range(len(pat.kinds)) {
        let cur: [bool] = []
        for j in range(len(text) + 1) {
            cur = append(cur, false)
        }
        if pat.kinds[t] == 2 {
            for j in range(len(text) + 1) {
                if prev[j] || (j > 0 && cur[j - 1]) {
                    cur = glob_put_bool(cur, j, true)
                }
            }
        } else {
            for j in range(1, len(text) + 1) {
                if prev[j - 1] &&
                        glob_token_match(pat, t, text[j - 1]) {
                    cur = glob_put_bool(cur, j, true)
                }
            }
        }
        prev = cur
    }
    return prev[len(text)]
}
// The texts that match, in input order.
fn glob_filter(pattern: str, texts: [str]) -> [str] {
    let out: [str] = []
    for i in range(len(texts)) {
        if glob_match(pattern, texts[i]) {
            out = append(out, texts[i])
        }
    }
    return out
}
// True when any pattern matches the text.
fn glob_any(patterns: [str], text: str) -> bool {
    for i in range(len(patterns)) {
        if glob_match(patterns[i], text) { return true }
    }
    return false
}
// Escape text so it matches only itself as a pattern.
fn glob_escape(text: str) -> str {
    let out = ""
    for i in range(len(text)) {
        let ch = text[i]
        if ch == "*" || ch == "?" || ch == "[" || ch == "]" ||
                ch == "\\" {
            out += "\\"
        }
        out += ch
    }
    return out
}
"##;

const STD_STACK: &str = r##"
// LIFO stack of strings: the last value pushed pops first,
// which suits undo lists, backtracking, and expression
// evaluation. push/pop/peek are constant time (amortised for
// push); to_list and contains scan the whole stack.
record Stack {
    items: [str],
    fn push(text: str) { self.items = append(self.items, text) }
    fn pop() -> str? {
        if len(self.items) == 0 { return none }
        let value = self.items[len(self.items) - 1]
        self.items = slice(self.items, 0, len(self.items) - 1)
        return value
    }
    fn peek() -> str? {
        if len(self.items) == 0 { return none }
        let value = self.items[len(self.items) - 1]
        return value
    }
    fn size() -> int = len(self.items)
    fn empty() -> bool = len(self.items) == 0
    fn clear() { self.items = [] }
    // Bottom-to-top copy; the stack itself is unchanged.
    fn to_list() -> [str] = self.items
    fn contains(text: str) -> bool = text in self.items
}
fn stack_new() -> Stack = Stack{items: []}
// Stack holding items bottom-to-top, so the last item pops first.
fn stack_from(items: [str]) -> Stack = Stack{items: items}
"##;

const STD_GRAPH: &str = r##"
// Directed weighted graph with string nodes, for routes,
// dependencies, and reachability. Edges are stored once per
// ordered pair: adding the same edge again updates its weight
// and returns false. add_edge and link create missing endpoint
// nodes; queries never create nodes. Weights are clamped to
// zero or more so shortest_path (Dijkstra) stays valid.
// Traversal order is deterministic: neighbours are visited in
// edge insertion order, topo_sort breaks ties by node
// insertion order.
fn graph_put_str(xs: [str], at: int, value: str) -> [str] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn graph_put_int(xs: [int], at: int, value: int) -> [int] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn graph_put_bool(xs: [bool], at: int, value: bool) -> [bool] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
record Graph {
    nodes: [str],
    froms: [str],
    tos: [str],
    weights: [int],
    // True when the node was new, false when it already existed.
    fn add_node(name: str) -> bool {
        if name in self.nodes { return false }
        self.nodes = append(self.nodes, name)
        return true
    }
    fn has_node(name: str) -> bool = name in self.nodes
    fn node_count() -> int = len(self.nodes)
    fn edge_count() -> int = len(self.froms)
    // True for a new edge; a repeated edge updates the weight
    // and returns false. Negative weights clamp to 0.
    fn add_edge(from_name: str, to_name: str, weight: int) -> bool {
        self.add_node(from_name)
        self.add_node(to_name)
        let w = weight
        if w < 0 { w = 0 }
        for i in range(len(self.froms)) {
            if self.froms[i] == from_name && self.tos[i] == to_name {
                self.weights = graph_put_int(self.weights, i, w)
                return false
            }
        }
        self.froms = append(self.froms, from_name)
        self.tos = append(self.tos, to_name)
        self.weights = append(self.weights, w)
        return true
    }
    // Unweighted edge (weight 1), same rules as add_edge.
    fn link(from_name: str, to_name: str) -> bool {
        return self.add_edge(from_name, to_name, 1)
    }
    fn has_edge(from_name: str, to_name: str) -> bool {
        for i in range(len(self.froms)) {
            if self.froms[i] == from_name && self.tos[i] == to_name {
                return true
            }
        }
        return false
    }
    // Edge weight, or none when the edge does not exist.
    fn weight(from_name: str, to_name: str) -> int? {
        for i in range(len(self.froms)) {
            if self.froms[i] == from_name && self.tos[i] == to_name {
                let w = self.weights[i]
                return w
            }
        }
        return none
    }
    // Direct successors in edge insertion order.
    fn neighbors(name: str) -> [str] {
        let out: [str] = []
        for i in range(len(self.froms)) {
            if self.froms[i] == name {
                out = append(out, self.tos[i])
            }
        }
        return out
    }
    // Breadth-first visit order from start; [] for unknown start.
    fn bfs(start: str) -> [str] {
        if !(start in self.nodes) { return [] }
        let seen: [str] = [start]
        let order: [str] = []
        let head = 0
        while head < len(seen) {
            let cur = seen[head]
            head += 1
            order = append(order, cur)
            for nxt in self.neighbors(cur) {
                if !(nxt in seen) { seen = append(seen, nxt) }
            }
        }
        return order
    }
    // Depth-first preorder from start; [] for unknown start.
    fn dfs(start: str) -> [str] {
        if !(start in self.nodes) { return [] }
        let seen: [str] = []
        let order: [str] = []
        let todo: [str] = [start]
        while len(todo) > 0 {
            let cur = todo[len(todo) - 1]
            todo = slice(todo, 0, len(todo) - 1)
            if cur in seen { continue }
            seen = append(seen, cur)
            order = append(order, cur)
            let nexts = self.neighbors(cur)
            let i = len(nexts) - 1
            while i >= 0 {
                if !(nexts[i] in seen) {
                    todo = append(todo, nexts[i])
                }
                i -= 1
            }
        }
        return order
    }
    // True when a directed path from_name -> to_name exists.
    // A node reaches itself; unknown nodes reach nothing.
    fn reachable(from_name: str, to_name: str) -> bool {
        return to_name in self.bfs(from_name)
    }
    // Cheapest path by total weight (Dijkstra), endpoints
    // included; [] when unknown or unreachable, [from_name]
    // when both ends are the same known node.
    fn shortest_path(from_name: str, to_name: str) -> [str] {
        if !(from_name in self.nodes) { return [] }
        if !(to_name in self.nodes) { return [] }
        if from_name == to_name { return [from_name] }
        let n = len(self.nodes)
        let dist: [int] = []
        let prev: [str] = []
        let done: [bool] = []
        for i in range(n) {
            dist = append(dist, -1)
            prev = append(prev, "")
            done = append(done, false)
        }
        dist = graph_put_int(dist,
            array_index(self.nodes, from_name), 0)
        while true {
            let best = -1
            let best_dist = -1
            for i in range(n) {
                if !done[i] && dist[i] >= 0 &&
                        (best < 0 || dist[i] < best_dist) {
                    best = i
                    best_dist = dist[i]
                }
            }
            if best < 0 { break }
            done = graph_put_bool(done, best, true)
            if self.nodes[best] == to_name { break }
            for e in range(len(self.froms)) {
                if self.froms[e] == self.nodes[best] {
                    let at = array_index(self.nodes, self.tos[e])
                    let cand = best_dist + self.weights[e]
                    if dist[at] < 0 || cand < dist[at] {
                        dist = graph_put_int(dist, at, cand)
                        prev = graph_put_str(prev, at,
                            self.nodes[best])
                    }
                }
            }
        }
        let target = array_index(self.nodes, to_name)
        if dist[target] < 0 { return [] }
        let path: [str] = [to_name]
        let cur = to_name
        while cur != from_name {
            cur = prev[array_index(self.nodes, cur)]
            if cur == "" { return [] }
            path = append(path, cur)
        }
        return reverse(path)
    }
    // Total weight of shortest_path, or none when unreachable.
    fn distance(from_name: str, to_name: str) -> int? {
        let path = self.shortest_path(from_name, to_name)
        if len(path) == 0 { return none }
        let total = 0
        for i in range(len(path) - 1) {
            total += unwrap_or(self.weight(path[i], path[i + 1]), 0)
        }
        return total
    }
    // Kahn topological order, ties by node insertion order.
    // [] when the graph has a cycle (an empty graph is [] too;
    // use has_cycle to tell the two apart).
    fn topo_sort() -> [str] {
        let n = len(self.nodes)
        let indeg: [int] = []
        let taken: [bool] = []
        for i in range(n) {
            indeg = append(indeg, 0)
            taken = append(taken, false)
        }
        for e in range(len(self.tos)) {
            let at = array_index(self.nodes, self.tos[e])
            indeg = graph_put_int(indeg, at, indeg[at] + 1)
        }
        let order: [str] = []
        while len(order) < n {
            let progress = false
            for i in range(n) {
                if !taken[i] && indeg[i] == 0 {
                    taken = graph_put_bool(taken, i, true)
                    order = append(order, self.nodes[i])
                    progress = true
                    for e in range(len(self.froms)) {
                        if self.froms[e] == self.nodes[i] {
                            let at = array_index(self.nodes,
                                self.tos[e])
                            indeg = graph_put_int(indeg, at,
                                indeg[at] - 1)
                        }
                    }
                }
            }
            if !progress { return [] }
        }
        return order
    }
    fn has_cycle() -> bool = len(self.topo_sort()) != len(self.nodes)
    fn clear() {
        self.nodes = []
        self.froms = []
        self.tos = []
        self.weights = []
    }
}
fn graph_new() -> Graph {
    return Graph{nodes: [], froms: [], tos: [], weights: []}
}
"##;

const STD_UNIONFIND: &str = r##"
// Disjoint-set union (union-find) over string elements, for
// grouping, connectivity, and Kruskal-style merging. union
// creates missing elements; queries (find, connected, members)
// never do. find compresses paths and union attaches by rank,
// so operations are near-constant amortised time.
record UnionFind {
    parents: {str: str},
    ranks: {str: int},
    groups: int,
    // True when the element was new, false when it existed.
    fn add(name: str) -> bool {
        if map_has(self.parents, name) { return false }
        self.parents[name] = name
        self.ranks[name] = 0
        self.groups += 1
        return true
    }
    fn has(name: str) -> bool = map_has(self.parents, name)
    // Representative of name's set, or none when unknown.
    fn find(name: str) -> str? {
        if !map_has(self.parents, name) { return none }
        let root = name
        while self.parents[root] != root {
            root = self.parents[root]
        }
        let cur = name
        while self.parents[cur] != root {
            let next = self.parents[cur]
            self.parents[cur] = root
            cur = next
        }
        return root
    }
    // Merge the sets of a and b, creating them when missing.
    // True when two sets merged, false when already together.
    fn union(a: str, b: str) -> bool {
        self.add(a)
        self.add(b)
        let ra = unwrap_or(self.find(a), a)
        let rb = unwrap_or(self.find(b), b)
        if ra == rb { return false }
        if self.ranks[ra] < self.ranks[rb] {
            self.parents[ra] = rb
        } else if self.ranks[ra] > self.ranks[rb] {
            self.parents[rb] = ra
        } else {
            self.parents[rb] = ra
            self.ranks[ra] = self.ranks[ra] + 1
        }
        self.groups -= 1
        return true
    }
    // True when both are known and in the same set.
    fn connected(a: str, b: str) -> bool {
        if !map_has(self.parents, a) { return false }
        if !map_has(self.parents, b) { return false }
        return unwrap_or(self.find(a), a) ==
            unwrap_or(self.find(b), b)
    }
    // Number of disjoint sets.
    fn components() -> int = self.groups
    // Number of known elements.
    fn size() -> int = len(self.parents)
    // Every element in name's set, insertion order; [] when
    // name is unknown.
    fn members(name: str) -> [str] {
        if !map_has(self.parents, name) { return [] }
        let root = unwrap_or(self.find(name), name)
        let out: [str] = []
        for key in map_keys(self.parents) {
            if unwrap_or(self.find(key), key) == root { out = append(out, key) }
        }
        return out
    }
    fn clear() {
        self.parents = {}
        self.ranks = {}
        self.groups = 0
    }
}
fn unionfind_new() -> UnionFind {
    return UnionFind{parents: {}, ranks: {}, groups: 0}
}
"##;

const STD_DEQUE: &str = r##"
// Double-ended queue of strings: values enter and leave at
// either end, which suits work-stealing lists, sliding
// windows, and undo/redo buffers. Back operations and
// pop_front are constant time (amortised); push_front reuses
// space freed at the front when there is any and otherwise
// copies the queue. to_list and contains scan the live items.
fn deque_put_str(xs: [str], at: int, value: str) -> [str] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
record Deque {
    items: [str],
    head: int = 0,
    fn push_back(text: str) { self.items = append(self.items, text) }
    fn push_front(text: str) {
        if self.head > 0 {
            self.head -= 1
            self.items = deque_put_str(self.items, self.head, text)
        } else {
            self.items = concat([text], self.items)
        }
    }
    fn pop_front() -> str? {
        if self.size() == 0 { return none }
        let value = self.items[self.head]
        self.head += 1
        if self.size() == 0 {
            self.items = []
            self.head = 0
        } else if self.head > 1024 && self.head * 2 > len(self.items) {
            self.items = slice(self.items, self.head, len(self.items))
            self.head = 0
        }
        return value
    }
    fn pop_back() -> str? {
        if self.size() == 0 { return none }
        let value = self.items[len(self.items) - 1]
        self.items = slice(self.items, 0, len(self.items) - 1)
        if self.size() == 0 {
            self.items = []
            self.head = 0
        }
        return value
    }
    fn peek_front() -> str? {
        if self.size() == 0 { return none }
        return self.items[self.head]
    }
    fn peek_back() -> str? {
        if self.size() == 0 { return none }
        return self.items[len(self.items) - 1]
    }
    fn size() -> int = len(self.items) - self.head
    fn empty() -> bool = self.size() == 0
    fn clear() {
        self.items = []
        self.head = 0
    }
    // Front-to-back copy; the deque itself is unchanged.
    fn to_list() -> [str] = slice(self.items, self.head, len(self.items))
    fn contains(text: str) -> bool = text in self.to_list()
}
fn deque_new() -> Deque = Deque{items: []}
// Deque holding items front-to-back, so items[0] pops first
// from the front and the last item pops first from the back.
fn deque_from(items: [str]) -> Deque = Deque{items: items}
"##;

const STD_BITSET: &str = r##"
// Fixed-size set of bits addressed by index, for flags,
// permissions, sieve marks, and set operations over small
// integer domains. Out-of-range set/unset/flip return false
// and test returns false, so a stray index cannot grow or
// corrupt the set. bitset_new clamps size to 0..1048576, so
// a bad size cannot allocate without bound. and_with,
// or_with, and xor_with return a new bitset as wide as the
// wider operand, treating missing bits as false; neither
// operand changes.
fn bitset_put_bool(xs: [bool], at: int, value: bool) -> [bool] {
    return concat(concat(slice(xs, 0, at), [value]),
        slice(xs, at + 1, len(xs)))
}
fn bitset_filled(size: int, value: bool) -> [bool] {
    let bits: [bool] = []
    let i = 0
    while i < size {
        bits = append(bits, value)
        i += 1
    }
    return bits
}
record BitSet {
    bits: [bool],
    fn set(at: int) -> bool {
        if at < 0 || at >= len(self.bits) { return false }
        self.bits = bitset_put_bool(self.bits, at, true)
        return true
    }
    fn unset(at: int) -> bool {
        if at < 0 || at >= len(self.bits) { return false }
        self.bits = bitset_put_bool(self.bits, at, false)
        return true
    }
    fn flip(at: int) -> bool {
        if at < 0 || at >= len(self.bits) { return false }
        self.bits = bitset_put_bool(self.bits, at, !self.bits[at])
        return true
    }
    fn test(at: int) -> bool {
        if at < 0 || at >= len(self.bits) { return false }
        return self.bits[at]
    }
    fn count() -> int {
        let total = 0
        for bit in self.bits {
            if bit { total += 1 }
        }
        return total
    }
    fn size() -> int = len(self.bits)
    fn any() -> bool = self.count() > 0
    fn all() -> bool = len(self.bits) > 0 && self.count() == len(self.bits)
    fn none_set() -> bool = self.count() == 0
    fn clear() { self.bits = bitset_filled(len(self.bits), false) }
    fn fill(value: bool) { self.bits = bitset_filled(len(self.bits), value) }
    // Indices of the set bits, in increasing order.
    fn indices() -> [int] {
        let out: [int] = []
        let i = 0
        while i < len(self.bits) {
            if self.bits[i] { out = append(out, i) }
            i += 1
        }
        return out
    }
    fn combine(other: BitSet, mode: int) -> BitSet {
        let size = len(self.bits)
        if len(other.bits) > size { size = len(other.bits) }
        let out = BitSet{bits: bitset_filled(size, false)}
        let i = 0
        while i < size {
            let a = i < len(self.bits) ? self.bits[i] : false
            let b = i < len(other.bits) ? other.bits[i] : false
            let value = false
            if mode == 0 { value = a && b }
            if mode == 1 { value = a || b }
            if mode == 2 { value = a != b }
            if value { out.bits = bitset_put_bool(out.bits, i, true) }
            i += 1
        }
        return out
    }
    fn and_with(other: BitSet) -> BitSet = self.combine(other, 0)
    fn or_with(other: BitSet) -> BitSet = self.combine(other, 1)
    fn xor_with(other: BitSet) -> BitSet = self.combine(other, 2)
    fn equals(other: BitSet) -> bool {
        if len(self.bits) != len(other.bits) { return false }
        let i = 0
        while i < len(self.bits) {
            if self.bits[i] != other.bits[i] { return false }
            i += 1
        }
        return true
    }
}
fn bitset_new(size: int) -> BitSet {
    let clamped = size
    if clamped < 0 { clamped = 0 }
    if clamped > 1048576 { clamped = 1048576 }
    return BitSet{bits: bitset_filled(clamped, false)}
}
// Bitset of the given size with the listed indices set;
// out-of-range indices are ignored.
fn bitset_from(size: int, indices: [int]) -> BitSet {
    let out = bitset_new(size)
    for at in indices {
        out.set(at)
    }
    return out
}
"##;

const STD_DOTENV: &str = r##"
// .env text: KEY=value lines, blank lines and # comments
// skipped, an optional "export " prefix allowed, and the last
// value wins on duplicate keys. Keys must match
// [A-Za-z_][A-Za-z0-9_]* (at most 128 chars); lines without
// "=" or with an invalid key are skipped, so a stray line
// cannot abort the whole parse. Single-quoted values are
// literal; double-quoted values expand \n, \t, \r, \\, \",
// and \$ (any other escape keeps the escaped character), and
// text after the closing quote is ignored. In unquoted
// values a " #" starts an inline comment and a leading "#"
// makes the value empty. Input over 1 MiB parses as {}.
// dotenv_format writes keys in insertion order, skipping
// invalid keys, quoting only values that need it, so
// dotenv_parse(dotenv_format(env)) returns env.
fn dotenv_valid_key(key: str) -> bool {
    if len(key) == 0 || len(key) > 128 { return false }
    let first = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_"
    let rest = first + "0123456789"
    if index_of(first, substr(key, 0, 1)) < 0 { return false }
    let i = 1
    while i < len(key) {
        if index_of(rest, substr(key, i, i + 1)) < 0 { return false }
        i += 1
    }
    return true
}
fn dotenv_unquote(value: str) -> str {
    if starts_with(value, "'") {
        let end = index_of(substr(value, 1, len(value)), "'")
        if end < 0 { return substr(value, 1, len(value)) }
        return substr(value, 1, 1 + end)
    }
    if starts_with(value, "\"") {
        let out = ""
        let i = 1
        while i < len(value) {
            let ch = substr(value, i, i + 1)
            if ch == "\"" { return out }
            if ch == "\\" && i + 1 < len(value) {
                let esc = substr(value, i + 1, i + 2)
                if esc == "n" { out += "\n" }
                else if esc == "t" { out += "\t" }
                else if esc == "r" { out += "\r" }
                else { out += esc }
                i += 2
            } else {
                out += ch
                i += 1
            }
        }
        return out
    }
    if starts_with(value, "#") { return "" }
    let cut = index_of(value, " #")
    if cut >= 0 { value = substr(value, 0, cut) }
    return trim(value)
}
fn dotenv_parse(text: str) -> {str: str} {
    let out: {str: str} = {}
    if len(text) > 1048576 { return out }
    for raw in split(text, "\n") {
        let line = trim(raw)
        if line == "" || starts_with(line, "#") { continue }
        if starts_with(line, "export ") {
            line = trim(substr(line, 7, len(line)))
        }
        let eq = index_of(line, "=")
        if eq < 0 { continue }
        let key = trim(substr(line, 0, eq))
        if !dotenv_valid_key(key) { continue }
        let value = trim(substr(line, eq + 1, len(line)))
        out[key] = dotenv_unquote(value)
    }
    return out
}
fn dotenv_get(env: {str: str}, key: str, fallback: str) -> str {
    return map_get(env, key, fallback)
}
fn dotenv_quote(value: str) -> str {
    let needs = value != trim(value) || contains(value, " ") ||
        contains(value, "#") || contains(value, "\"") ||
        contains(value, "'") || contains(value, "$") ||
        contains(value, "\n") || contains(value, "\t") ||
        contains(value, "\r") || contains(value, "\\")
    if !needs { return value }
    let out = replace(value, "\\", "\\\\")
    out = replace(out, "\"", "\\\"")
    out = replace(out, "\n", "\\n")
    out = replace(out, "\t", "\\t")
    out = replace(out, "\r", "\\r")
    return "\"" + out + "\""
}
// One KEY=value line per valid key, in insertion order, with
// a trailing newline; "" for an empty (or all-invalid) map.
fn dotenv_format(env: {str: str}) -> str {
    let lines: [str] = []
    for key in map_keys(env) {
        if dotenv_valid_key(key) {
            lines = append(lines, key + "=" + dotenv_quote(env[key]))
        }
    }
    if len(lines) == 0 { return "" }
    return join(lines, "\n") + "\n"
}
"##;

const STD_ROMAN: &str = r##"
// Roman numerals for 1..3999 in canonical subtractive form
// (IV, IX, XL, XC, CD, CM), for chapter, volume, and regnal
// numbers. roman_encode returns "" outside 1..3999.
// roman_decode is strict: uppercase canonical text only, so
// "IIII", "IC", "VV", lowercase, and padded text all return
// [] instead of a guessed value; valid input returns [value].
fn roman_digit_value(ch: str) -> int {
    if ch == "I" { return 1 }
    if ch == "V" { return 5 }
    if ch == "X" { return 10 }
    if ch == "L" { return 50 }
    if ch == "C" { return 100 }
    if ch == "D" { return 500 }
    if ch == "M" { return 1000 }
    return 0
}
fn roman_encode(value: int) -> str {
    if value < 1 || value > 3999 { return "" }
    let amounts = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1]
    let symbols = ["M", "CM", "D", "CD", "C", "XC", "L", "XL",
        "X", "IX", "V", "IV", "I"]
    let out = ""
    let rest = value
    let i = 0
    while i < len(amounts) {
        while rest >= amounts[i] {
            out += symbols[i]
            rest -= amounts[i]
        }
        i += 1
    }
    return out
}
fn roman_decode(text: str) -> [int] {
    let empty: [int] = []
    if len(text) == 0 || len(text) > 15 { return empty }
    let total = 0
    let i = 0
    while i < len(text) {
        let here = roman_digit_value(substr(text, i, i + 1))
        if here == 0 { return empty }
        let next = 0
        if i + 1 < len(text) {
            next = roman_digit_value(substr(text, i + 1, i + 2))
        }
        if next > here { total -= here } else { total += here }
        i += 1
    }
    // Canonical check: re-encoding must reproduce the input.
    if roman_encode(total) != text { return empty }
    return [total]
}
fn roman_valid(text: str) -> bool = len(roman_decode(text)) == 1
"##;

fn std_module(path: &str) -> Option<&'static str> {
    match path {
        "std:queue" => Some(STD_QUEUE),
        "std:set" => Some(STD_SET),
        "std:http" => Some(STD_HTTP),
        "std:db" => Some(STD_DB),
        "std:https" => Some(STD_HTTPS),
        "std:task" => Some(STD_TASK),
        "std:csv" => Some(STD_CSV),
        "std:config" => Some(STD_CONFIG),
        "std:log" => Some(STD_LOG),
        "std:xml" => Some(STD_XML),
        "std:ws" => Some(STD_WS),
        "std:sql" => Some(STD_SQL),
        "std:ui" => Some(STD_UI),
        "std:ai" => Some(STD_AI),
        "std:image" => Some(STD_IMAGE),
        "std:audio" => Some(STD_AUDIO),
        "std:math" => Some(STD_MATH),
        "std:path" => Some(STD_PATH),
        "std:text" => Some(STD_TEXT),
        "std:time" => Some(STD_TIME),
        "std:uuid" => Some(STD_UUID),
        "std:base32" => Some(STD_BASE32),
        "std:jsonpath" => Some(STD_JSONPATH),
        "std:retry" => Some(STD_RETRY),
        "std:validate" => Some(STD_VALIDATE),
        "std:money" => Some(STD_MONEY),
        "std:geo" => Some(STD_GEO),
        "std:semver" => Some(STD_SEMVER),
        "std:units" => Some(STD_UNITS),
        "std:cache" => Some(STD_CACHE),
        "std:ratelimit" => Some(STD_RATELIMIT),
        "std:diff" => Some(STD_DIFF),
        "std:heap" => Some(STD_HEAP),
        "std:bloom" => Some(STD_BLOOM),
        "std:trie" => Some(STD_TRIE),
        "std:hash" => Some(STD_HASH),
        "std:color" => Some(STD_COLOR),
        "std:fuzzy" => Some(STD_FUZZY),
        "std:glob" => Some(STD_GLOB),
        "std:stack" => Some(STD_STACK),
        "std:graph" => Some(STD_GRAPH),
        "std:unionfind" => Some(STD_UNIONFIND),
        "std:deque" => Some(STD_DEQUE),
        "std:bitset" => Some(STD_BITSET),
        "std:dotenv" => Some(STD_DOTENV),
        "std:roman" => Some(STD_ROMAN),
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
        std: bool,
    }
    let mut map = diagnostic::SourceMap::default();
    let mut functions = Vec::new();
    let mut std_fns = std::collections::HashSet::new();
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
        std: false,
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
                    std: true,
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
                        format!("unknown std module '{}'; available: std:queue, std:set, std:http, std:db, std:https, std:task, std:csv, std:config, std:log, std:xml, std:ws, std:sql, std:ui, std:ai, std:image, std:audio, std:math, std:path, std:text, std:time, std:uuid, std:base32, std:jsonpath, std:retry, std:validate, std:money, std:geo, std:semver, std:units, std:cache, std:ratelimit, std:diff, std:heap, std:bloom, std:trie, std:hash, std:color, std:fuzzy, std:glob, std:stack, std:graph, std:unionfind, std:deque, std:bitset, std:dotenv, std:roman", import.path),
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
                    std: false,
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
            if work.std {
                std_fns.insert(f.name.clone());
            }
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
    Ok(Loaded { functions, std_fns, records, enums, consts, externs, map })
}

/// Entry source plus contents of every transitively imported file,
/// including std: modules: the full std source (and, transitively,
/// std: modules it imports, e.g. std:ai -> std:https) is part of
/// the material, so editing a std module invalidates the CLI cache
/// even when the compiler version does not change. Returns None
/// when an import cannot be read or names an unknown std: module;
/// the normal load path then reports the real error.
fn import_material(base_dir: &Path, entry_source: &str) -> Option<String> {
    fn scan(
        dir: &Path,
        source: &str,
        out: &mut String,
        seen: &mut Vec<PathBuf>,
        seen_std: &mut Vec<String>,
        depth: usize,
    ) -> Option<()> {
        if depth > 32 { return None; }
        out.push_str(source);
        out.push('\0');
        for line in source.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("import \"") else { continue };
            let Some(end) = rest.find('"') else { continue };
            let path = &rest[..end];
            if path.starts_with("std:") {
                let content = std_module(path)?;
                if seen_std.iter().any(|seen| seen == path) { continue; }
                seen_std.push(path.to_string());
                out.push_str(path);
                out.push('\0');
                // Std sources only import other std: modules, so
                // scanning the content with the same dir picks up
                // transitive std: imports (std:ai -> std:https).
                scan(dir, content, out, seen, seen_std, depth + 1)?;
                continue;
            }
            let full = dir.join(path);
            let canon = fs::canonicalize(&full).ok()?;
            if seen.contains(&canon) { continue; }
            seen.push(canon);
            let child = fs::read_to_string(&full).ok()?;
            scan(full.parent().unwrap_or(dir), &child, out, seen, seen_std, depth + 1)?;
        }
        Some(())
    }
    let mut out = String::new();
    scan(base_dir, entry_source, &mut out, &mut Vec::new(), &mut Vec::new(), 0)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_material_includes_std_source_not_just_name() {
        let material = import_material(
            Path::new("."),
            "import \"std:hash\"\nprint(hash_hex(\"hello\"))\n",
        )
        .unwrap();
        assert!(material.contains(std_module("std:hash").unwrap()));
    }

    #[test]
    fn import_material_includes_transitive_std_source() {
        // std:ai imports std:https, so both sources must be in the
        // cache material of a program that only names std:ai.
        let material =
            import_material(Path::new("."), "import \"std:ai\"\nprint(1)\n").unwrap();
        assert!(material.contains(std_module("std:ai").unwrap()));
        assert!(material.contains(std_module("std:https").unwrap()));
    }

    #[test]
    fn import_material_rejects_unknown_std_module() {
        assert!(import_material(Path::new("."), "import \"std:nope\"\nprint(1)\n").is_none());
    }

    #[test]
    fn hash_and_color_std_modules_registered() {
        assert!(std_module("std:hash").is_some());
        assert!(std_module("std:color").is_some());
        assert!(std_module("std:fuzzy").is_some());
        assert!(std_module("std:glob").is_some());
    }
}

fn pkg_command(sub: &str, rest: &[String]) -> Result<u8, String> { pkg::command(sub, rest) }
