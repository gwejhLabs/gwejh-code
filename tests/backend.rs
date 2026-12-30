use std::{
    env, fs,
    path::PathBuf,
    process::{self, Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};
#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;

const GW: &str = env!("CARGO_BIN_EXE_gw");
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("gw test {}-{n}", process::id()));
        fs::create_dir(&path).unwrap();
        Dir(path)
    }

    fn gw(&self, args: &[&str]) -> Output {
        Command::new(GW)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn quick_feedback_for_model_snippets() {
    let dir = Dir::new();
    let result = dir.gw(&["eval", "let xs = [1, 2, 3]; sum(x*x for x in xs)"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"14\n");
    let helper = dir.0.join("helper.gw");
    fs::write(&helper, "fn luas(p, l: int) = p * l").unwrap();
    assert!(dir.gw(&["check", "--lib", "helper.gw"]).status.success());
    assert!(!dir.gw(&["run", "helper.gw"]).status.success());
    fs::write(&helper, "fn luas(p, l: int) = p * true").unwrap();
    let bad = dir.gw(&["check", "--lib", "helper.gw"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("E213"));
}

#[test]
fn guide_matches_the_compiler_and_runs_offline() {
    let dir = Dir::new();
    let guide = dir.gw(&["guide"]);
    assert_eq!(guide.stdout, include_bytes!("../guide.gw"));
    fs::write(dir.0.join("guide.gw"), guide.stdout).unwrap();
    let run = Command::new(GW)
        .args(["run", "guide.gw"])
        .current_dir(&dir.0)
        .env_clear()
        .env("PATH", "")
        .env("TMPDIR", &dir.0)
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"sum=8\nNode{tag: iq, attrs: {id: abc, from: 628}, kids: [Node{tag: pair, attrs: {}, kids: []}]}\ntrue\ntrue\n-\n[id, from]\nid=abc\nfrom=628\ntrue\n1\n00ff6869425515\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n3.75\n0\n4\ntrue\n[]\n6\nhello Rina 6 X\n42 Status08.Done\n[.menu, menu]\n[a, b] [1, 2, 3] -\n");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn mini_guide_is_embedded_and_runnable() {
    let dir = Dir::new();
    let mini = dir.gw(&["guide", "--mini"]);
    assert!(mini.status.success());
    assert_eq!(mini.stdout, include_bytes!("../guide-mini.gw"));
    fs::write(dir.0.join("mini.gw"), mini.stdout).unwrap();
    let run = dir.gw(&["run", "mini.gw"]);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"628:1:5\n0\na\n3.0\n");
    assert!(!dir.gw(&["guide", "--unknown"]).status.success());
    assert!(!dir.gw(&["guide", "--mini", "--mini"]).status.success());
}

#[test]
fn builds_preserve_sources_and_last_good_output() {
    let dir = Dir::new();
    let src = dir.0.join("demo.gw");
    let app = dir.0.join("demo");
    fs::write(&src, "print(7)").unwrap();
    assert!(!dir
        .gw(&["build", "demo.gw", "-o", "demo.gw"])
        .status
        .success());
    assert_eq!(fs::read_to_string(&src).unwrap(), "print(7)");
    assert!(dir.gw(&["build", "demo.gw"]).status.success());
    let good = fs::read(&app).unwrap();
    assert!(good.starts_with(b"\x7fELF"));
    let bad_cc = Command::new(GW)
        .args(["build", "--release", "demo.gw"])
        .current_dir(&dir.0)
        .env("CC", "/nonexistent/compiler")
        .output()
        .unwrap();
    assert!(!bad_cc.status.success());
    assert_eq!(fs::read(&app).unwrap(), good);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

// Non-UTF-8 file names are a Unix byte-path concern; Windows paths
// cannot carry arbitrary bytes.
#[cfg(unix)]
#[test]
fn bom_and_non_utf8_paths_do_not_panic() {
    let dir = Dir::new();
    fs::write(dir.0.join("bom.gw"), "\u{feff}print(42)").unwrap();
    let out = dir.gw(&["run", "bom.gw"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");

    // env::args used to panic (abort) on any non-UTF-8 argument.
    let source = std::ffi::OsString::from_vec(b"bad-\xff.gw".to_vec());
    fs::write(dir.0.join(&source), "print(7)").unwrap();
    let out = Command::new(GW)
        .current_dir(&dir.0)
        .arg("run")
        .arg(&source)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"7\n");
    let app = std::ffi::OsString::from_vec(b"app-\xff".to_vec());
    let out = Command::new(GW)
        .current_dir(&dir.0)
        .args(["build"])
        .arg(&source)
        .arg("-o")
        .arg(&app)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let out = Command::new(dir.0.join(&app)).output().unwrap();
    assert_eq!(out.stdout, b"7\n");

    let out = Command::new(GW)
        .arg(std::ffi::OsString::from_vec(vec![0xff]))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!dir.gw(&["--help", "extra"]).status.success());
    assert!(!dir.gw(&["--version", "extra"]).status.success());
}

#[test]
fn json_mode_reports_cli_errors_as_json() {
    let dir = Dir::new();
    for args in [
        vec!["check", "--json"],
        vec!["check", "--json", "--unknown"],
        vec!["check", "x.gw", "--json", "extra"],
    ] {
        let out = dir.gw(&args);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.trim_start().starts_with('{'), "{args:?}: {err}");
        assert!(err.contains("\"code\":\"E_CLI\""), "{args:?}: {err}");
    }
    // Without --json the same misuse stays plain text.
    let out = dir.gw(&["check"]);
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("E_CLI "));
}

#[test]
fn backend_failure_does_not_leak_generated_c() {
    // TinyCC's value stack rejects a few hundred parameters; the release
    // backend accepts them. Either way, its internal <string> diagnostics
    // for the generated C must not reach the user.
    let dir = Dir::new();
    let params = (0..300)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let args = (0..300).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    fs::write(
        dir.0.join("many.gw"),
        format!("fn f({params}: int) = a299\nprint(f({args}))"),
    )
    .unwrap();
    let out = dir.gw(&["build", "many.gw", "-o", "many"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("<string>"), "{err}");
    if !out.status.success() {
        assert!(err.contains("E_BUILD"), "{err}");
    }
}

#[test]
fn release_and_default_agree_on_abi_and_branching() {
    let dir = Dir::new();
    let program = r#"
        fn words() = ["one", "two"]
        fn pick(xs: [str], yes: bool) = yes ? xs[0] : xs[1]
        fn fact(n: int) -> int = n <= 1 ? 1 : n * fact(n - 1)
        print(pick(words(), false) + str(fact(5)))
        print(sum(x * x for x in range(-4, 3) if x != 2))
        print(max(0, max(cumsum([-1, 4, 2]))))
    "#;
    fs::write(dir.0.join("a.gw"), program).unwrap();
    for release in [false, true] {
        let mut args = vec!["build", "a.gw", "-o", "my app"];
        if release {
            args.push("--release");
        }
        let build = dir.gw(&args);
        assert!(build.status.success(), "{build:?}");
        let app = Command::new(dir.0.join("my app")).output().unwrap();
        assert!(app.status.success(), "{app:?}");
        assert_eq!(app.stdout, b"two120\n31\n5\n");
    }
}

#[test]
fn discard_underscore_runs_and_emits() {
    let dir = Dir::new();
    let program = r#"
        fn f(_, _: int) -> int { return 7 }
        fn main() {
            let _ = 1
            let _ = "x"
            let total = 0
            for _ in [1, 2] { total += 1 }
            for _, _ in [3, 4] { total += 10 }
            for _ in range(3) { for _ in range(2) { total += 100 } }
            let maybe: int? = 5
            if let _ = maybe { total += 1000 }
            let _ = f(1, 2)
            print(total)
        }
    "#;
    fs::write(dir.0.join("discard.gw"), program).unwrap();
    let run = dir.gw(&["run", "discard.gw"]);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"1622\n");
    let wasm = dir.gw(&["wasm", "discard.gw"]);
    assert!(wasm.status.success(), "{wasm:?}");
    let wat = String::from_utf8_lossy(&wasm.stdout);
    assert!(!wat.contains("$_"), "{wat}");
    assert!(wat.contains("discard-param-0"), "{wat}");
}
