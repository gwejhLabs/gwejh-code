//! The default backend takes only a generated translation unit and one
//! embedded relocatable object. `gw run` runs the same ELF as `gw build`.
use std::env;
use std::ffi::{c_char, c_int, c_void, CString, OsString};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime.o"));
// FFI programs link system libraries (glibc SDL2, libm, ...), which a
// static musl binary cannot do, so they are compiled from the runtime
// source with the system cc instead. Only extern programs pay this:
// they need cc and the named libraries on the build machine, and the
// result is a normal dynamic binary, not a standalone static one.
const RUNTIME_C: &str = include_str!("../runtime/gw.c");
const RUNTIME_H: &str = include_str!("../runtime/gw.h");

// See vendor/tcc.tar.bz2:libtcc.h. A state never escapes `tinycc` and the
// compiler CLI makes one compilation per process (libtcc has global state).
type State = *mut c_void;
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
extern "C" fn ignore_tcc_error(_opaque: *mut c_void, _message: *const c_char) {}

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

struct Scratch(PathBuf);

impl Scratch {
    fn new(parent: &Path) -> Result<Self, String> {
        for n in 0..1024 {
            let dir = parent.join(format!(".gw-{}-{n}", process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("E_IO {}: {e}", parent.display())),
            }
        }
        Err("E_IO no temporary directory available".into())
    }

    fn compile(&self, source: &str, release: bool, libs: &[String], ffi: bool) -> Result<PathBuf, String> {
        let obj = self.0.join("runtime.o");
        let exe = self.0.join("program");
        if ffi {
            return self.compile_ffi(source, libs);
        }
        fs::write(&obj, RUNTIME).map_err(io_error)?;
        if release {
            let input = self.0.join("program.c");
            fs::write(&input, source).map_err(io_error)?;
            let cc = env::var_os("CC").unwrap_or_else(|| "cc".into());
            let status = Command::new(&cc)
                .args([
                    "-std=c99",
                    "-O2",
                    "-fno-pie",
                    "-fno-stack-protector",
                    "-static",
                    "-nostdlib",
                    "-Wl,--gc-sections",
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
        Ok(exe)
    }
}

impl Scratch {
    fn compile_ffi(&self, source: &str, libs: &[String]) -> Result<PathBuf, String> {
        let exe = self.0.join("program");
        let input = self.0.join("program.c");
        let runtime = self.0.join("gw.c");
        fs::write(&input, source).map_err(io_error)?;
        fs::write(&runtime, RUNTIME_C).map_err(io_error)?;
        fs::write(self.0.join("gw.h"), RUNTIME_H).map_err(io_error)?;
        let cc = env::var_os("CC").unwrap_or_else(|| "cc".into());
        let mut cmd = Command::new(&cc);
        cmd.args([
            "-std=c99",
            "-O2",
            "-ffunction-sections",
            "-fdata-sections",
            "-Wl,--gc-sections",
        ])
        .arg(&input)
        .arg(&runtime)
        .arg("-o")
        .arg(&exe);
        for lib in libs {
            cmd.arg(lib_arg(lib));
        }
        // The runtime itself uses libm (fmod, isnan) under glibc.
        cmd.arg("-lm");
        let status = cmd
            .status()
            .map_err(|e| format!("E_BUILD FFI needs {cc:?} and libraries {libs:?}: {e}"))?;
        if !status.success() {
            return Err(format!(
                "E_BUILD {cc:?} failed; FFI needs the system libraries {libs:?} installed"
            ));
        }
        Ok(exe)
    }
}

/// `-l<name>` needs the development symlink (libSDL2.so); a machine
/// with only the runtime library (libSDL2-2.0.so.0) can still link by
/// path, and the binary records the library SONAME either way.
fn lib_arg(name: &str) -> OsString {
    const DIRS: [&str; 6] = [
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/usr/local/lib",
        "/usr/lib64",
        "/usr/lib",
        "/lib",
    ];
    for dir in DIRS {
        let exact = Path::new(dir).join(format!("lib{name}.so"));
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
                if file.starts_with(&prefix) && file.contains(".so") {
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

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn io_error(e: std::io::Error) -> String {
    format!("E_IO {e}")
}

pub fn run(source: &str, args: &[OsString], libs: &[String], ffi: bool) -> Result<u8, String> {
    let dir = Scratch::new(&env::temp_dir())?;
    let exe = dir.compile(source, false, libs, ffi)?;
    let status = Command::new(exe)
        .args(args)
        .status()
        .map_err(|e| format!("E_RUN {e}"))?;
    status
        .code()
        .map(|n| n as u8)
        .ok_or_else(|| format!("E_RUN {status}"))
}

pub fn build(
    source: &str,
    input: &Path,
    output: &Path,
    release: bool,
    libs: &[String],
    ffi: bool,
) -> Result<(), String> {
    let output = env::current_dir().map_err(io_error)?.join(output);
    if let Ok(dst) = fs::metadata(&output) {
        let same_file = |path: &Path| {
            fs::metadata(path).is_ok_and(|f| (f.dev(), f.ino()) == (dst.dev(), dst.ino()))
        };
        if !dst.is_file()
            || same_file(input)
            || env::current_exe().is_ok_and(|p| same_file(&p))
            || dst.mode() & 0o111 == 0
        {
            return Err(format!("E_IO refusing to overwrite {}", output.display()));
        }
    }
    // Keep the build next to the destination for atomic publication. Both the
    // original and a previous good build survive errors in either backend.
    let parent = output.parent().ok_or("E_IO invalid output path")?;
    let dir = Scratch::new(parent)?;
    let exe = dir.compile(source, release, libs, ffi)?;
    fs::rename(exe, output).map_err(io_error)
}
