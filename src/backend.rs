//! Native backends, by host:
//! - Linux x86-64: embedded TinyCC + static musl runtime object;
//!   `gw run` runs the same ELF as `gw build`.
//! - macOS and other Unix: the system `cc` compiles the generated C
//!   plus `runtime/gw.c` into a normal dynamic executable. There is
//!   no embedded TinyCC/musl payload on these hosts (see build.rs).
//! - Windows: the system C compiler (MinGW-w64 gcc or clang;
//!   MSVC `cl` does not take these flags) compiles the
//!   generated C plus `runtime/gw.c`, whose Win32 branch lives
//!   in `runtime/gw_platform.h`, into a normal `.exe` linked
//!   against ws2_32/advapi32. No embedded payload. The
//!   aarch64 cross target still refuses a Windows host.
use std::env;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::ffi::{c_char, c_int, c_void, CString};
use std::ffi::OsString;
use std::fs;
#[cfg(any(unix, windows))]
use std::io::ErrorKind;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
#[cfg(any(unix, windows))]
use std::process::{self, Command};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime.o"));
#[cfg(all(any(unix, windows), not(all(target_os = "linux", target_arch = "x86_64"))))]
const RUNTIME: &[u8] = &[];
// FFI programs link system libraries (glibc SDL2, libm, ...), which a
// static musl binary cannot do, so they are compiled from the runtime
// source with the system cc instead. Only extern programs pay this:
// they need cc and the named libraries on the build machine, and the
// result is a normal dynamic binary, not a standalone static one.
#[cfg(any(unix, windows))]
const RUNTIME_C: &str = include_str!("../runtime/gw.c");
#[cfg(any(unix, windows))]
const RUNTIME_H: &str = include_str!("../runtime/gw.h");
#[cfg(any(unix, windows))]
const RUNTIME_PLATFORM_H: &str =
    include_str!("../runtime/gw_platform.h");

#[cfg(not(any(unix, windows)))]
fn unsupported_native() -> String {
    "E_BUILD native run/build/test/eval is not supported on this \
     platform yet; gw check/fmt/lsp/wasm/emit-c/ast/signatures/\
     guide/pkg work here, and gw emit-c shows the generated C — \
     build and run programs on Linux, macOS, or Windows".into()
}

/// The scratch/cache executable name: Windows only runs a
/// file through CreateProcess under its `.exe` name.
#[cfg(any(unix, windows))]
fn program_name() -> &'static str {
    if cfg!(windows) { "program.exe" } else { "program" }
}

/// Mark a freshly linked or cached executable runnable.
#[cfg(unix)]
fn make_executable(path: &Path) {
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
}
/// Windows has no executable bit; the `.exe` name is the mark.
#[cfg(windows)]
fn make_executable(_path: &Path) {}

// See vendor/tcc.tar.bz2:libtcc.h. A state never escapes `tinycc` and the
// compiler CLI makes one compilation per process (libtcc has global state).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
type State = *mut c_void;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
extern "C" {
    fn tcc_new() -> State;
    fn tcc_delete(state: State);
    fn tcc_set_error_func(
        state: State,
        opaque: *mut c_void,
        func: extern "C" fn(*mut c_void, *const c_char),
    );
    fn tcc_set_options(state: State, options: *const c_char);
    fn tcc_set_output_type(state: State, kind: c_int) -> c_int;
    fn tcc_compile_string(state: State, code: *const c_char) -> c_int;
    fn tcc_add_file(state: State, file: *const c_char) -> c_int;
    fn tcc_output_file(state: State, file: *const c_char) -> c_int;
}

// Generated C is an internal detail: report backend failure as E_BUILD
// instead of leaking TinyCC's own line numbers for the generated source.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
extern "C" fn ignore_tcc_error(_opaque: *mut c_void, message: *const c_char) {
    if std::env::var_os("GW_DEBUG_TCC").is_some() && !message.is_null() {
        eprintln!("tcc: {}", unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy());
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn tinycc(source: &str, object: &Path, executable: &Path) -> Result<(), String> {
    const TCC_OUTPUT_EXE: c_int = 2;
    let code = CString::new(source).map_err(|_| "E_BUILD NUL in generated code")?;
    let object = CString::new(object.as_os_str().as_bytes()).unwrap();
    let exe = CString::new(executable.as_os_str().as_bytes()).unwrap();
    // SAFETY: the FFI above matches the vendored library. All input strings
    // are NUL-terminated and kept alive until after tcc_delete.
    let success = unsafe {
        let state = tcc_new();
        if state.is_null() {
            return Err("E_BUILD can't start TinyCC".into());
        }
        tcc_set_error_func(state, std::ptr::null_mut(), ignore_tcc_error);
        tcc_set_options(state, c"-nostdinc -nostdlib -static".as_ptr());
        let ok = tcc_set_output_type(state, TCC_OUTPUT_EXE) == 0
            && tcc_compile_string(state, code.as_ptr()) == 0
            && tcc_add_file(state, object.as_ptr()) == 0
            && tcc_output_file(state, exe.as_ptr()) == 0;
        tcc_delete(state);
        ok
    };
    success
        .then_some(())
        .ok_or_else(|| "E_BUILD TinyCC failed".into())
}

#[cfg(any(unix, windows))]
struct Scratch(PathBuf);

#[cfg(any(unix, windows))]
impl Scratch {
    fn new(parent: &Path) -> Result<Self, String> {
        for n in 0..1024 {
            let dir = parent.join(format!(".gw-{}-{n}", process::id()));
            #[cfg(unix)]
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            builder.mode(0o700);
            #[cfg(not(unix))]
            let builder = fs::DirBuilder::new();
            match builder.create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("E_IO {}: {e}", parent.display())),
            }
        }
        Err("E_IO no temporary directory available".into())
    }

    fn compile(&self, source: &str, release: bool, libs: &[String], ffi: bool) -> Result<PathBuf, String> {
        let exe = self.0.join(program_name());
        let cache = cache_path(source, release, libs, ffi);
        if let Some(cached) = &cache {
            if valid_cached(cached) && fs::copy(cached, &exe).is_ok() {
                make_executable(&exe);
                return Ok(exe);
            }
        }
        let https = source.contains("gc_https_request /*gw-https*/");
        // Hosts without the embedded TinyCC/musl payload (macOS,
        // Linux aarch64, ...) always go through the system cc.
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        {
            let _ = ffi;
            // https dlopens libssl at runtime (runtime/gw.c);
            // nothing OpenSSL is linked, so the program builds
            // and starts without it and only the https call errs.
            let exe = self.compile_cc(source, libs, release, https)?;
            if let Some(cached) = &cache { store_cache(cached, &exe); }
            return Ok(exe);
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            if ffi || https {
                // The cc route is still required (the static
                // TinyCC/musl payload cannot dlopen), but no
                // libssl/libcrypto is linked: https dlopens it.
                let exe = self.compile_cc(source, libs, release, https)?;
                if let Some(cached) = &cache { store_cache(cached, &exe); }
                return Ok(exe);
            }
            let obj = self.0.join("runtime.o");
            fs::write(&obj, pruned_runtime(source).unwrap_or_else(|| RUNTIME.to_vec())).map_err(io_error)?;
            if release {
                let input = self.0.join("program.c");
                fs::write(&input, source).map_err(io_error)?;
                let cc = env::var_os("CC").unwrap_or_else(|| "cc".into());
                let status = Command::new(&cc)
                    .args([
                        "-std=c99",
                        "-w",
                        "-O3",
                        "-fno-pie",
                        "-fno-stack-protector",
                        "-static",
                        "-nostdlib",
                        "-Wl,--gc-sections",
                        "-Wl,-z,noexecstack",
                        "-s",
                    ])
                    .arg(input)
                    .arg(obj)
                    .arg("-o")
                    .arg(&exe)
                    .status()
                    .map_err(|e| format!("E_BUILD --release needs {cc:?}: {e}"))?;
                if !status.success() {
                    return Err(format!("E_BUILD {cc:?} failed"));
                }
            } else {
                tinycc(source, &obj, &exe)?;
            }
            if let Some(cached) = &cache { store_cache(cached, &exe); }
            Ok(exe)
        }
    }
}

#[cfg(any(unix, windows))]
impl Scratch {
    fn compile_cc(&self, source: &str, libs: &[String], release: bool, https: bool) -> Result<PathBuf, String> {
        let exe = self.0.join(program_name());
        let input = self.0.join("program.c");
        let runtime = self.0.join("gw.c");
        fs::write(&input, source).map_err(io_error)?;
        fs::write(&runtime, RUNTIME_C).map_err(io_error)?;
        fs::write(self.0.join("gw.h"), RUNTIME_H).map_err(io_error)?;
        fs::write(self.0.join("gw_platform.h"), RUNTIME_PLATFORM_H)
            .map_err(io_error)?;
        // MinGW-w64 provides gcc (and clang takes the same
        // flags); there is no `cc` alias by default on Windows.
        let cc = env::var_os("CC").unwrap_or_else(|| {
            if cfg!(windows) { "gcc".into() } else { "cc".into() }
        });
        let mut cmd = Command::new(&cc);
        // -w: generated C redeclares libc builtins for extern
        // records (puts/strlen/... with struct types), so cc
        // warns about builtin mismatches on every cache-miss
        // compile; those warnings are not program output and
        // must not leak into gw run stderr. gwc.gw passes -w
        // for the same reason. Errors still surface.
        cmd.args([
            "-std=c99",
            "-w",
            if release { "-O3" } else { "-O2" },
            "-ffunction-sections",
            "-fdata-sections",
        ]);
        // Dead-strip unused runtime sections with each linker's own
        // spelling; neither flag exists on the other platform.
        #[cfg(any(target_os = "linux", windows))]
        cmd.arg("-Wl,--gc-sections");
        #[cfg(target_os = "macos")]
        cmd.arg("-Wl,-dead_strip");
        let _ = https;
        cmd.arg(&input).arg(&runtime).arg("-o").arg(&exe);
        for lib in libs {
            cmd.arg(lib_arg(lib));
        }
        // The runtime itself uses libm (fmod, isnan) under glibc,
        // and dlopen/dlsym (the https and std:sql loaders) live
        // in libdl before glibc 2.34.
        cmd.arg("-lm");
        #[cfg(target_os = "linux")]
        cmd.arg("-ldl");
        // Winsock2 and RtlGenRandom (SystemFunction036).
        #[cfg(windows)]
        cmd.args(["-lws2_32", "-ladvapi32"]);
        #[cfg(target_os = "macos")]
        let cc_hint = " (install Xcode Command Line Tools: xcode-select --install, or set CC)";
        #[cfg(windows)]
        let cc_hint = " (install MinGW-w64 gcc or clang, or set CC; MSVC cl is not supported)";
        #[cfg(not(any(target_os = "macos", windows)))]
        let cc_hint = " (install a C compiler or set CC)";
        let status = cmd.status().map_err(|e| {
            format!("E_BUILD needs {cc:?}{cc_hint} and libraries {libs:?}: {e}")
        })?;
        if !status.success() {
            return Err(format!(
                "E_BUILD {cc:?} failed; the system libraries {libs:?} must be installed"
            ));
        }
        Ok(exe)
    }
}

/// `-l<name>` needs the development symlink (libSDL2.so /
/// libSDL2.dylib); a machine with only the runtime library can
/// still link by path, and the binary records the library's own
/// SONAME/install name either way. A leading `:` is GNU ld's
/// exact-soname syntax (`-l:libfoo.so.3`) and passes through.
/// Windows: the import library is found by the linker search
/// path; there is no soname file to point at.
#[cfg(windows)]
fn lib_arg(name: &str) -> OsString {
    OsString::from(format!("-l{}", name.trim_start_matches(':')))
}
#[cfg(unix)]
fn lib_arg(name: &str) -> OsString {
    if name.starts_with(':') {
        return OsString::from(format!("-l{name}"));
    }
    #[cfg(target_os = "macos")]
    const DIRS: [&str; 6] = [
        "/opt/homebrew/lib",
        "/usr/local/lib",
        "/opt/homebrew/opt/openssl@3/lib",
        "/usr/local/opt/openssl@3/lib",
        "/opt/homebrew/opt/openssl/lib",
        "/usr/local/opt/openssl/lib",
    ];
    #[cfg(not(target_os = "macos"))]
    const DIRS: [&str; 6] = [
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/usr/local/lib",
        "/usr/lib64",
        "/usr/lib",
        "/lib",
    ];
    #[cfg(target_os = "macos")]
    const EXT: &str = ".dylib";
    #[cfg(not(target_os = "macos"))]
    const EXT: &str = ".so";
    for dir in DIRS {
        let exact = Path::new(dir).join(format!("lib{name}{EXT}"));
        if exact.is_file() {
            return exact.into_os_string();
        }
    }
    let prefix = format!("lib{name}");
    let mut best: Option<PathBuf> = None;
    for dir in DIRS {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let file = entry.file_name();
                let file = file.to_string_lossy();
                if file.starts_with(&prefix) && file.contains(EXT) {
                    let path = entry.path();
                    if best
                        .as_ref()
                        .is_none_or(|old| path.as_os_str().len() < old.as_os_str().len())
                    {
                        best = Some(path);
                    }
                }
            }
        }
    }
    match best {
        Some(path) => path.into_os_string(),
        None => OsString::from(format!("-l{name}")),
    }
}

#[cfg(any(unix, windows))]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn io_error(e: std::io::Error) -> String {
    format!("E_IO {e}")
}

/// The `gw run --allow=...` sandbox grant: the capability
/// set in canonical form ("" for none) for GW_SANDBOX_ALLOW,
/// the optional --allow-fs path allowlist and --allow-net
/// host/port allowlist (unit-separator joined) for
/// GW_SANDBOX_FS / GW_SANDBOX_NET, and --sandbox-os for
/// GW_SANDBOX_OS. `None` at the run call site runs
/// unrestricted and clears every inherited marker, so it
/// never sandboxes a program the user did not ask to
/// sandbox (test/eval included).
pub struct SandboxGrant {
    pub allow: String,
    pub fs: Option<String>,
    pub net: Option<String>,
    pub os: bool,
}

impl SandboxGrant {
    pub fn apply(&self, command: &mut Command) {
        command.env("GW_SANDBOX_ALLOW", &self.allow);
        match &self.fs {
            Some(fs) => { command.env("GW_SANDBOX_FS", fs); }
            None => { command.env_remove("GW_SANDBOX_FS"); }
        }
        match &self.net {
            Some(net) => { command.env("GW_SANDBOX_NET", net); }
            None => { command.env_remove("GW_SANDBOX_NET"); }
        }
        if self.os {
            command.env("GW_SANDBOX_OS", "1");
        } else {
            command.env_remove("GW_SANDBOX_OS");
        }
    }
}

pub fn sandbox_clear(command: &mut Command) {
    command.env_remove("GW_SANDBOX_ALLOW");
    command.env_remove("GW_SANDBOX_FS");
    command.env_remove("GW_SANDBOX_NET");
    command.env_remove("GW_SANDBOX_OS");
}

pub fn run(source: &str, args: &[OsString], libs: &[String], ffi: bool, material: Option<&str>, allow: Option<&SandboxGrant>) -> Result<u8, String> {
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (source, args, libs, ffi, material, allow);
        return Err(unsupported_native());
    }
    #[cfg(any(unix, windows))]
    {
    let dir = Scratch::new(&env::temp_dir())?;
    let exe = dir.compile(source, false, libs, ffi)?;
    if let Some(material) = material { cli_cache_store(material, false, &exe); }
    let mut command = Command::new(exe);
    command.args(args);
    match allow {
        Some(grant) => grant.apply(&mut command),
        None => sandbox_clear(&mut command),
    }
    let status = command
        .status()
        .map_err(|e| format!("E_RUN {e}"))?;
    status
        .code()
        .map(|n| n as u8)
        .ok_or_else(|| format!("E_RUN {status}"))
    }
}

pub fn guard_output(input: &Path, output: &Path) -> Result<PathBuf, String> {
    let cwd = env::current_dir().map_err(io_error)?;
    let output = cwd.join(output);
    let input_abs = cwd.join(input);
    #[cfg(unix)]
    if let Ok(dst) = fs::metadata(&output) {
        let same_file = |path: &Path| {
            fs::metadata(path).is_ok_and(|f| (f.dev(), f.ino()) == (dst.dev(), dst.ino()))
        };
        if !dst.is_file()
            || same_file(&input_abs)
            || env::current_exe().is_ok_and(|p| same_file(&p))
            || dst.mode() & 0o111 == 0
        {
            return Err(format!("E_IO refusing to overwrite {}", output.display()));
        }
    }
    #[cfg(not(unix))]
    if let Ok(dst) = fs::metadata(&output) {
        // No inode/mode bits to compare: canonical paths catch the
        // input file and the running compiler itself.
        let canonical = fs::canonicalize(&output).ok();
        let same_file = |path: &Path| {
            canonical.is_some() && fs::canonicalize(path).ok() == canonical
        };
        if !dst.is_file()
            || same_file(&input_abs)
            || env::current_exe().is_ok_and(|p| same_file(&p))
        {
            return Err(format!("E_IO refusing to overwrite {}", output.display()));
        }
    }
    Ok(output)
}

pub fn build(
    source: &str,
    input: &Path,
    output: &Path,
    release: bool,
    libs: &[String],
    ffi: bool,
) -> Result<(), String> {
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (source, input, output, release, libs, ffi);
        return Err(unsupported_native());
    }
    #[cfg(any(unix, windows))]
    {
    let output = guard_output(input, output)?;
    // Keep the build next to the destination for atomic publication. Both the
    // original and a previous good build survive errors in either backend.
    let parent = output.parent().ok_or("E_IO invalid output path")?;
    let dir = Scratch::new(parent)?;
    let exe = dir.compile(source, release, libs, ffi)?;
    fs::rename(exe, output).map_err(io_error)
    }
}


// ---- cross target: aarch64 Linux, static musl, one command ----
// Toolchain search order: GW_AARCH64_CC (a compiler command, may contain
// spaces), zig (GW_ZIG, PATH, ~/.cache/gwejh-code/toolchains/zig/zig,
// /root/lab/toolchains/zig/zig), then aarch64-linux-musl-gcc /
// aarch64-linux-gnu-gcc in PATH. Nothing is downloaded implicitly.
#[cfg(unix)]
fn find_zig() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(z) = env::var_os("GW_ZIG") { candidates.push(PathBuf::from(z)); }
    candidates.push(PathBuf::from("zig"));
    if let Some(home) = env::var_os("HOME") {
        candidates.push(PathBuf::from(&home).join(".cache/gwejh-code/toolchains/zig/zig"));
    }
    candidates.push(PathBuf::from("/root/lab/toolchains/zig/zig"));
    candidates.into_iter().find(|c| {
        Command::new(c).arg("version").output()
            .is_ok_and(|o| o.status.success())
    })
}
pub fn build_aarch64(source: &str, input: &Path, output: &Path, libs: &[String]) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _ = (source, input, output, libs);
        return Err("E_BUILD --target aarch64 cross builds are not \
                    supported from a Windows host yet; native \
                    run/build work here".into());
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (source, input, output, libs);
        return Err(unsupported_native());
    }
    #[cfg(unix)]
    {
    // FFI: named libraries are linked for aarch64; libm works with the
    // static musl toolchain, other libraries must exist for aarch64 in
    // the toolchain sysroot or the link fails with a clear error.
    let output = guard_output(input, output)?;
    let parent = output.parent().ok_or("E_IO invalid output path")?;
    let dir = Scratch::new(parent)?;
    let prog = dir.0.join("program.c");
    let runtime = dir.0.join("gw.c");
    let header = dir.0.join("gw.h");
    let exe = dir.0.join("program");
    fs::write(&prog, source).map_err(io_error)?;
    fs::write(&runtime, RUNTIME_C).map_err(io_error)?;
    fs::write(&header, RUNTIME_H).map_err(io_error)?;
    fs::write(dir.0.join("gw_platform.h"), RUNTIME_PLATFORM_H)
        .map_err(io_error)?;
    let mut cmd;
    if let Some(cc) = env::var_os("GW_AARCH64_CC") {
        let parts: Vec<String> = cc.to_string_lossy().split_whitespace().map(str::to_owned).collect();
        let (head, tail) = parts.split_first().ok_or("E_BUILD GW_AARCH64_CC is empty")?;
        cmd = Command::new(head);
        cmd.args(tail);
    } else if let Some(zig) = find_zig() {
        cmd = Command::new(zig);
        cmd.args(["cc", "-target", "aarch64-linux-musl"]);
    } else if Command::new("aarch64-linux-musl-gcc").arg("--version").output().is_ok() {
        cmd = Command::new("aarch64-linux-musl-gcc");
    } else if Command::new("aarch64-linux-gnu-gcc").arg("--version").output().is_ok() {
        cmd = Command::new("aarch64-linux-gnu-gcc");
    } else {
        return Err("E_BUILD no aarch64 toolchain found; install zig (https://ziglang.org/download) or set GW_AARCH64_CC / GW_ZIG".into());
    }
    cmd.args(["-std=c99", "-w", "-O2", "-fno-pie", "-fno-stack-protector",
               "-ffunction-sections", "-fdata-sections",
               "-Wl,--gc-sections", "-static", "-s"])
        .arg(format!("-I{}", dir.0.display()))
        .arg(&prog).arg(&runtime).arg("-o").arg(&exe);
    for lib in libs {
        if lib != "m" { cmd.arg(format!("-l{lib}")); }
    }
    let status = cmd.arg("-lm")
        .status()
        .map_err(|e| format!("E_BUILD aarch64 compiler failed to start: {e}"))?;
    if !status.success() {
        return Err("E_BUILD aarch64 compilation failed".into());
    }
    // Verify the result really is an AArch64 ELF before publishing it.
    let head = fs::read(&exe).map_err(io_error)?;
    let is_aarch64 = head.len() > 20 && &head[0..4] == b"\x7fELF"
        && u16::from_le_bytes([head[18], head[19]]) == 183;
    if !is_aarch64 {
        return Err("E_BUILD compiler did not produce an AArch64 ELF".into());
    }
    fs::rename(exe, output).map_err(io_error)
    }
}

// ---- 0.9: build cache + dead runtime elimination ----
// Cache key covers compiler version, generated C, runtime bytes and
// link mode. GW_NO_CACHE=1 disables; GW_CACHE_DIR overrides location.
#[cfg(any(unix, windows))]
fn fnv(data: &[u8], mut h: u128) -> u128 {
    for &b in data { h ^= b as u128; h = h.wrapping_mul(0x0000000001000000000000000000013b); }
    h
}
#[cfg(any(unix, windows))]
fn cache_path(source: &str, release: bool, libs: &[String], ffi: bool) -> Option<PathBuf> {
    if env::var_os("GW_NO_CACHE").is_some() { return None; }
    let dir = env::var_os("GW_CACHE_DIR").map(PathBuf::from).or_else(|| {
        #[cfg(windows)]
        {
            env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("gwejh-code"))
        }
        #[cfg(target_os = "macos")]
        {
            env::var_os("HOME").map(|d| PathBuf::from(d).join("Library/Caches/gwejh-code"))
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            env::var_os("XDG_CACHE_HOME").map(|d| PathBuf::from(d).join("gwejh-code"))
                .or_else(|| env::var_os("HOME").map(|d| PathBuf::from(d).join(".cache/gwejh-code")))
        }
    })?;
    let mut h: u128 = 0x6c62272e07bb014262b821756295c58d;
    h = fnv(env!("CARGO_PKG_VERSION").as_bytes(), h);
    // Checker revision: a stricter checker must not reuse an
    // executable cached before it existed.
    h = fnv(b"checker-e234-1", h);
    // Emitter revision: generated-code layout changes (gc_arr
    // field order) are not covered by the runtime hashes below.
    h = fnv(b"emit-arr-layout-1", h);
    h = fnv(b"emit-mapkey-fused-1", h);
    h = fnv(b"emit-unique-tip-1", h);
    h = fnv(env::consts::OS.as_bytes(), h);
    h = fnv(env::consts::ARCH.as_bytes(), h);
    h = fnv(source.as_bytes(), h);
    // The runtime that will actually be linked: the embedded object
    // on Linux x86-64, the C source everywhere else.
    h = fnv(RUNTIME, h);
    // The C runtime too, on every platform: the ffi/https route
    // links it through cc even on Linux x86-64, so a runtime or
    // link-flag fix must not reuse a cached executable.
    h = fnv(RUNTIME_C.as_bytes(), h);
    h = fnv(RUNTIME_H.as_bytes(), h);
    h = fnv(RUNTIME_PLATFORM_H.as_bytes(), h);
    h = fnv(b"https-sql-dlopen-1", h);
    h = fnv(&[release as u8, ffi as u8], h);
    for l in libs { h = fnv(l.as_bytes(), h); }
    Some(dir.join(format!("{h:032x}-{}", source.len())))
}
#[cfg(any(unix, windows))]
fn valid_cached(p: &Path) -> bool {
    // Reject missing/truncated/corrupt entries; a bad cache is a miss.
    let Ok(mut f) = fs::File::open(p) else { return false };
    use std::io::Read;
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err()
        || !fs::metadata(p).is_ok_and(|m| m.len() > 4096)
    {
        return false;
    }
    // A cache entry from another OS (shared home, copied cache)
    // must miss, not exec-fail: check this host's executable magic.
    #[cfg(target_os = "linux")]
    {
        &magic == b"\x7fELF"
    }
    #[cfg(target_os = "macos")]
    {
        // Mach-O 32/64-bit and universal (fat) binaries, both orders.
        matches!(
            magic,
            [0xfe, 0xed, 0xfa, 0xce]
                | [0xce, 0xfa, 0xed, 0xfe]
                | [0xfe, 0xed, 0xfa, 0xcf]
                | [0xcf, 0xfa, 0xed, 0xfe]
                | [0xca, 0xfe, 0xba, 0xbe]
                | [0xbe, 0xba, 0xfe, 0xca]
        )
    }
    #[cfg(windows)]
    {
        magic[0] == b'M' && magic[1] == b'Z'
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        true
    }
}
#[cfg(any(unix, windows))]
fn store_cache(cached: &Path, exe: &Path) {
    let Some(parent) = cached.parent() else { return };
    if fs::create_dir_all(parent).is_err() { return; }
    let tmp = parent.join(format!(".tmp-{}-{:?}", process::id(), cached.file_name().unwrap_or_default()));
    if fs::copy(exe, &tmp).is_ok() {
        make_executable(&tmp);
        let _ = fs::rename(&tmp, cached);
    }
}

// Prune the embedded runtime object to sections reachable from the
// symbols the generated C references (plus crt entry/init sections),
// following relocations. Any parse surprise falls back to the full
// runtime, so pruning can only shrink, never break, a build.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn pruned_runtime(source: &str) -> Option<Vec<u8>> {
    let d = RUNTIME;
    if d.len() < 64 || &d[..4] != b"\x7fELF" || d[4] != 2 || d[5] != 1 { return None; }
    let u16at = |o: usize| -> Option<u16> { Some(u16::from_le_bytes(d.get(o..o+2)?.try_into().ok()?)) };
    let u32at = |o: usize| -> Option<u32> { Some(u32::from_le_bytes(d.get(o..o+4)?.try_into().ok()?)) };
    let u64at = |o: usize| -> Option<u64> { Some(u64::from_le_bytes(d.get(o..o+8)?.try_into().ok()?)) };
    let shoff = u64at(0x28)? as usize;
    let shentsize = u16at(0x3a)? as usize;
    let shnum = u16at(0x3c)? as usize;
    let shstrndx = u16at(0x3e)? as usize;
    if shentsize != 64 || shnum == 0 || shstrndx >= shnum { return None; }
    #[derive(Clone)]
    struct Sec { name: u32, typ: u32, flags: u64, addr: u64, off: u64, size: u64, link: u32, info: u32, align: u64, entsize: u64 }
    let mut secs = Vec::new();
    for i in 0..shnum {
        let o = shoff + i * 64;
        secs.push(Sec { name: u32at(o)?, typ: u32at(o+4)?, flags: u64at(o+8)?, addr: u64at(o+16)?,
            off: u64at(o+24)?, size: u64at(o+32)?, link: u32at(o+40)?, info: u32at(o+44)?,
            align: u64at(o+48)?, entsize: u64at(o+56)? });
    }
    let sec_name = |s: &Sec| -> String {
        let base = secs[shstrndx].off as usize + s.name as usize;
        let end = d[base..].iter().position(|&b| b == 0).map(|p| base + p).unwrap_or(d.len());
        String::from_utf8_lossy(&d[base..end]).into_owned()
    };
    let symtab = secs.iter().position(|s| s.typ == 2)?;
    let strtab = secs[symtab].link as usize;
    if strtab >= shnum { return None; }
    let nsyms = (secs[symtab].size / 24) as usize;
    let mut sym_name = Vec::with_capacity(nsyms);
    let mut sym_shndx = Vec::with_capacity(nsyms);
    for i in 0..nsyms {
        let o = secs[symtab].off as usize + i * 24;
        let nm = u32at(o)? as usize;
        sym_shndx.push(u16at(o + 6)?);
        if nm == 0 { sym_name.push(String::new()); continue; }
        let base = secs[strtab].off as usize + nm;
        let end = d[base..].iter().position(|&b| b == 0).map(|p| base + p)?;
        sym_name.push(String::from_utf8_lossy(&d[base..end]).into_owned());
    }
    // Roots: identifiers in generated C that name runtime symbols.
    let mut idents = std::collections::HashSet::new();
    let source = source.split("
const char gc_file").nth(1).unwrap_or(source);
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
            idents.insert(&source[start..i]);
        } else { i += 1; }
    }
    // Inline fast paths in gw.h call these only on the slow branch;
    // generated C names the wrapper, not the runtime symbol.
    let mut idents = idents;
    if idents.contains("gc_append_int") || idents.contains("gc_append_inplace") || idents.contains("gc_append_int_inplace") || idents.contains("gc_append_inplace_unique") || idents.contains("gc_append_int_inplace_unique") {
        idents.insert("gc_append");
    }
    if idents.contains("gc_concat_fast")
        || idents.contains("gc_concat_int_fast")
        || idents.contains("gc_int_concat_fast")
        || idents.contains("gc_concat_inplace")
        || idents.contains("gc_concat_int_inplace")
        || idents.contains("gc_concat_inplace_unique")
        || idents.contains("gc_concat_int_inplace_unique")
    {
        idents.insert("gc_concat");
    }
    if idents.contains("gc_mul_fast") { idents.insert("gc_mul"); }
    if idents.contains("gc_div_fast") || idents.contains("gc_mod_fast") {
        idents.insert("gc_div_zero");
    }
    idents.insert("gc_overflow");
    let mut keep = vec![false; shnum];
    for (idx, name) in sym_name.iter().enumerate() {
        if idents.contains(name.as_str()) || matches!(name.as_str(), "_start" | "gc_file" | "main" | "gc_depth" | "gc_depth_limit" | "gc_main_depth" | "gc_too_deep") {
            let sh = sym_shndx[idx] as usize;
            if sh < shnum && secs[sh].flags & 2 != 0 { keep[sh] = true; }
        }
    }
    for (idx, s) in secs.iter().enumerate() {
        let n = sec_name(s);
        if matches!(n.as_str(), ".init" | ".fini" | ".preinit_array" | ".init_array" | ".fini_array" | ".text" | ".rodata" | ".data" | ".bss" | ".note.GNU-stack")
            || s.flags & 0x8000000 != 0 { keep[idx] = true; }
    }
    loop {
        let mut changed = false;
        for s in secs.iter() {
            if s.typ == 4 && (s.info as usize) < shnum && keep[s.info as usize] {
                for j in 0..(s.size / 24) as usize {
                    let o = s.off as usize + j * 24;
                    let info = u64at(o + 8)?;
                    let sym = (info >> 32) as usize;
                    if sym < nsyms {
                        let sh = sym_shndx[sym] as usize;
                        if sh < shnum && secs[sh].flags & 2 != 0 && !keep[sh] {
                            keep[sh] = true; changed = true;
                        }
                    }
                }
            }
        }
        if !changed { break; }
    }
    // Emit: null, kept alloc sections, their relocations, symtab, strtab, shstrtab.
    let mut order: Vec<usize> = vec![0];
    // .note.GNU-stack is not alloc, but dropping it makes the
    // linker warn and mark the stack executable.
    for i in 1..shnum { if keep[i] && (secs[i].flags & 2 != 0 || sec_name(&secs[i]) == ".note.GNU-stack") { order.push(i); } }
    for i in 1..shnum { if secs[i].typ == 4 && (secs[i].info as usize) < shnum && keep[secs[i].info as usize] { order.push(i); } }
    order.push(symtab); order.push(strtab); order.push(shstrndx);
    let mut remap = vec![0u32; shnum];
    for (new, &old) in order.iter().enumerate() { remap[old] = new as u32; }
    let mut out = d[..64].to_vec();
    let mut headers: Vec<Sec> = Vec::new();
    for &old in &order {
        let mut s = secs[old].clone();
        if old == 0 { headers.push(s); continue; }
        if s.typ == 8 { // NOBITS: no file bytes
            s.off = out.len() as u64;
        } else {
            let align = s.align.max(1) as usize;
            while out.len() % align != 0 { out.push(0); }
            s.off = out.len() as u64;
            let start = secs[old].off as usize;
            let mut content = d.get(start..start + s.size as usize)?.to_vec();
            if old == symtab {
                // Drop symbols defined in pruned sections: left as
                // undefined they would make the linker demand them.
                let mut rebuilt = Vec::new();
                let mut locals = 0u32;
                for j in 0..nsyms {
                    let sh = sym_shndx[j];
                    let defined_kept = (sh as usize) < shnum && keep[sh as usize];
                    if j != 0 && sh != 0 && sh < 0xff00 && !defined_kept { continue; }
                    let mut entry = content[j*24..j*24+24].to_vec();
                    if defined_kept {
                        entry[6..8].copy_from_slice(&(remap[sh as usize] as u16).to_le_bytes());
                    }
                    if entry[4] >> 4 == 0 { locals += 1; }
                    rebuilt.extend_from_slice(&entry);
                }
                s.size = rebuilt.len() as u64;
                s.info = locals;
                content = rebuilt;
            }
            if secs[old].typ == 4 {
                // Remap symbol indices to the filtered symtab.
                let mut map = vec![0u32; nsyms];
                let mut next = 0u32;
                for j in 0..nsyms {
                    let sh = sym_shndx[j];
                    let defined_kept = (sh as usize) < shnum && keep[sh as usize];
                    if j == 0 || sh == 0 || sh >= 0xff00 || defined_kept {
                        map[j] = next; next += 1;
                    }
                }
                for j in 0..(content.len() / 24) {
                    let info = u64::from_le_bytes(content[j*24+8..j*24+16].try_into().unwrap());
                    let sym = (info >> 32) as usize;
                    let new_info = ((map.get(sym).copied().unwrap_or(0) as u64) << 32) | (info & 0xffffffff);
                    content[j*24+8..j*24+16].copy_from_slice(&new_info.to_le_bytes());
                }
            }
            out.extend_from_slice(&content);
        }
        if s.typ == 4 { s.info = remap[s.info as usize]; s.link = remap[symtab]; }
        if old == symtab { s.link = remap[strtab]; }
        headers.push(s);
    }
    while out.len() % 8 != 0 { out.push(0); }
    let new_shoff = out.len() as u64;
    for s in &headers {
        out.extend_from_slice(&s.name.to_le_bytes());
        out.extend_from_slice(&s.typ.to_le_bytes());
        out.extend_from_slice(&s.flags.to_le_bytes());
        out.extend_from_slice(&s.addr.to_le_bytes());
        out.extend_from_slice(&s.off.to_le_bytes());
        out.extend_from_slice(&s.size.to_le_bytes());
        out.extend_from_slice(&s.link.to_le_bytes());
        out.extend_from_slice(&s.info.to_le_bytes());
        out.extend_from_slice(&s.align.to_le_bytes());
        out.extend_from_slice(&s.entsize.to_le_bytes());
    }
    out[0x28..0x30].copy_from_slice(&new_shoff.to_le_bytes());
    out[0x3c..0x3e].copy_from_slice(&(order.len() as u16).to_le_bytes());
    out[0x3e..0x40].copy_from_slice(&(remap[shstrndx] as u16).to_le_bytes());
    if let Some(dump) = env::var_os("GW_PRUNE_DUMP") { let _ = fs::write(dump, &out); }
    if env::var_os("GW_DEBUG_PRUNE").is_some() { eprintln!("prune {} -> {} sections {}", d.len(), out.len(), order.len()); }
    Some(out)
}

/// CLI-level cache: keyed by entry source plus every imported file's
/// contents, so a repeat run/build skips load, check, emit and link.
#[cfg(any(unix, windows))]
pub fn cli_cache_lookup(material: &str, release: bool) -> Option<PathBuf> {
    let path = cache_path(material, release, &[], false)?;
    valid_cached(&path).then_some(path)
}
#[cfg(any(unix, windows))]
pub fn cli_cache_store(material: &str, release: bool, exe: &Path) {
    if let Some(path) = cache_path(material, release, &[], false) {
        store_cache(&path, exe);
    }
}
#[cfg(not(any(unix, windows)))]
pub fn cli_cache_lookup(_material: &str, _release: bool) -> Option<PathBuf> {
    None
}
#[cfg(not(any(unix, windows)))]
pub fn cli_cache_store(_material: &str, _release: bool, _exe: &Path) {}
