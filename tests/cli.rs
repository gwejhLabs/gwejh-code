use std::env::{self, consts::EXE_SUFFIX};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{self, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const GW: &str = env!("CARGO_BIN_EXE_gw");
const SOURCE: &str = "example.gw";

struct Project(PathBuf);

impl Project {
    fn new(source: &str) -> Self {
        let project = Self::empty();
        fs::write(project.0.join(SOURCE), source).unwrap();
        project
    }

    fn empty() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("gwejh-{}-{n}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{dir:?}: {e}"),
            }
        }
    }

    fn gw(&self, action: &str) -> Command {
        let mut cmd = Command::new(GW);
        cmd.current_dir(&self.0).args([action, SOURCE]);
        cmd
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn execute(cmd: &mut Command, success: bool) -> Output {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(out.status.code().is_some(), "{cmd:?}: {out:?}");
    assert_eq!(out.status.success(), success, "{cmd:?}: {out:?}");
    out
}

fn run(source: &str) -> String {
    let project = Project::new(source);
    let out = execute(&mut project.gw("run"), true);
    String::from_utf8(out.stdout).unwrap()
}


#[test]
fn help_lists_wasm_and_signatures() {
    let out = execute(Command::new(GW).arg("--help"), true);
    let help = String::from_utf8(out.stdout).unwrap();
    assert!(help.contains("gw wasm FILE"), "{help}");
    assert!(help.contains("gw signatures FILE"), "{help}");
}

#[test]
fn long_flat_chains_run_emit_and_wasm() {
    // No parser height limit on flat chains, and the checker,
    // C emitter, and Wasm backend walk the spine iteratively.
    let source = format!(
        "fn inc(n: int) -> int = n + 1\n\
         fn main() {{ let x: int? = none \
         print(1{}) print(0{}) print(x{} ?? 7) \
         print(len(\"x\"{}) ) }}\n",
        " + 1".repeat(1999),
        " |> inc".repeat(1999),
        " ?? x".repeat(1999),
        " + \"x\"".repeat(1999),
    );
    assert_eq!(run(&source), "2000\n1999\n7\n2000\n");
    let project = Project::new(&source);
    execute(&mut project.gw("check"), true);
    for action in ["emit-c", "wasm"] {
        let out = execute(&mut project.gw(action), true);
        assert!(!out.stdout.is_empty(), "{action}");
    }
    // True nesting is still rejected clearly.
    let deep = format!("fn main() {{ print({}1{}) }}", "(".repeat(60), ")".repeat(60));
    let project = Project::new(&deep);
    let out = execute(&mut project.gw("check"), false);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("too much nesting"), "{stderr}");
}

#[test]
fn closed_stdout_pipe_exits_quietly() {
    let mut source = String::new();
    for n in 0..2000 {
        source.push_str(&format!("fn f{n}() -> int = {n}\n"));
    }
    source.push_str("print(f0())\n");
    let project = Project::new(&source);
    for action in ["guide", "ast", "signatures", "wasm"] {
        let mut cmd = Command::new(GW);
        cmd.current_dir(&project.0).arg(action);
        if action != "guide" {
            cmd.arg(SOURCE);
        }
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{action}: {out:?}");
        assert!(out.stderr.is_empty(), "{action}: {out:?}");
    }
}

#[test]
fn version_identifies_gwejh_code() {
    let out = execute(Command::new(GW).arg("--version"), true);
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("Gwejh Code"));
}

#[test]
fn eval_and_check_stdin() {
    let out = execute(Command::new(GW).args(["eval", "print(1)"]), true);
    assert_eq!(out.stdout, b"1\n");
    for (source, valid) in [("print(1)", true), ("print(missing)", false)] {
        let project = Project::new(source);
        let input = fs::File::open(project.0.join(SOURCE)).unwrap();
        execute(Command::new(GW).args(["check", "-"]).stdin(input), valid);
    }
}

#[test]
fn cashier_uses_implicit_main() {
    let project = Project::new(include_str!("../examples/cashier.gw"));
    execute(&mut project.gw("check"), true);
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(out.stdout, b"Total: Rp31000\nFree shipping\n");
}

#[test]
fn built_rekap_runs_after_moving_without_source_or_gw_on_path() {
    let project = Project::new(include_str!("../examples/recap.gw"));
    let name = format!("rekap{EXE_SUFFIX}");
    execute(project.gw("build").args(["-o", &name]), true);
    let destination = Project::empty();
    let app = destination.0.join(&name);
    fs::rename(project.0.join(&name), &app).unwrap();
    drop(project);

    let mut cmd = Command::new(app);
    let out = execute(cmd.current_dir(&destination.0).env("PATH", ""), true);
    assert_eq!(out.stdout, b"Sold: 9\nNet sales: 6\n");
}

#[test]
fn strings_booleans_and_indexing() {
    let source = r#"
        fn greet(name: str) = "Hello, " + name
        let name = ["Lia", "Adi"];
        let present = [true, false]
        let i = 0
        while i < len(name) {
            if present[i] { print(greet(name[i])) } else { print("Absent: " + name[i]) }
            i = i + 1;
        }
        print(len("é🌱"))
        print("\"tea\"\t\\coffee\n")
        print(str(name[0] == "Lia") + "/" + str(present[1] != false))
    "#;
    assert_eq!(
        run(source),
        "Hello, Lia\nAbsent: Adi\n2\n\"tea\"\t\\coffee\n\ntrue/false\n"
    );
}

#[test]
fn literal_arrays_can_be_reused() {
    // Constant arrays use shared static data; every evaluation must still
    // observe the same immutable values, including MIN and embedded NULs.
    let source = r#"
        fn f() = [3, -1, 4]
        let total = 0
        let i = 0
        while i < 1000 { total += f()[1]; i += 1 }
        print(total)
        print(f())
        print(["a\0b", "é"])
        print([true, false])
        print([-9223372036854775808, 9223372036854775807])
    "#;
    assert_eq!(
        run(source),
        "-1000\n[3, -1, 4]\n[a\0b, é]\n[true, false]\n[-9223372036854775808, 9223372036854775807]\n"
    );
}

#[test]
fn range_excludes_the_end() {
    let source = r#"
        for i in range(3) { print(i) }
        for i in range(5, 7) { print(i) }
        for i in range(4, 4) { print(i) }
    "#;
    assert_eq!(run(source), "0\n1\n2\n5\n6\n");
}

#[test]
fn indexes_a_billion_element_range() {
    assert_eq!(run("print(range(1000000000)[45])"), "45\n");
}

#[test]
fn unicode_strings_preserve_embedded_nul() {
    let source = r#"
        let s = "é\0" + "🌱"
        print(len(s))
        print(s == "é\0🌱")
        print(s == "é\0🍃")
        print(s)
    "#;
    assert_eq!(run(source), "3\ntrue\nfalse\né\0🌱\n");
}

#[test]
fn ternary_is_right_associative_and_runs_only_the_selected_branch() {
    let source = r#"
        fn trace(n: int) -> int { print(n); return n }
        print(true ? trace(1) : false ? trace(2) : trace(3))
        print(false ? trace(4) : true ? trace(5) : trace(6))
    "#;
    assert_eq!(run(source), "1\n1\n5\n5\n");
}

#[test]
fn compound_assignments_use_the_whole_rhs() {
    let source = r#"
        let x = 10
        x += 3 * 4
        x -= 2
        x *= 1 + 2
        x /= 4
        x %= 6
        print(x)
    "#;
    assert_eq!(run(source), "3\n");
}

#[test]
fn stock_example_reports_reorder_quantity() {
    assert_eq!(
        run(include_str!("../examples/stock.gw")),
        "Sold: 20\nRemaining stock: 6\nReorder: 14\n"
    );
}

#[test]
fn reductions_filter_before_evaluating_the_body() {
    let source = r#"
        fn trace(n: int) -> int { print(n); return n }
        let number = [3, -1, 0, 4]
        print(sum(trace(x) * 2 for x in number if x > 0))
        print(min(12 / x for x in number if x > 0))
        print(max(len(s) for s in ["tea", "coffee"]))
        print(sum(x for x in number if x > 4))
    "#;
    assert_eq!(run(source), "3\n4\n14\n3\n6\n0\n");
}

#[test]
fn inclusive_cumsum_and_extrema() {
    let source = r#"
        let balance = cumsum([5, -8, 4])
        for n in balance { print(n) }
        print(min(balance))
        print(max(balance))
        print(min(8, 2))
        print(max(8, 2))
    "#;
    assert_eq!(run(source), "5\n-3\n1\n-3\n5\n2\n8\n");
}

#[test]
fn arguments_run_left_to_right_and_logic_short_circuits() {
    let source = r#"
        fn trace(n: int) -> int {
            print(n)
            return n
        }
        fn different(a, b: int) -> int = a - b
        print(different(trace(8), trace(3)))
        print(false && trace(1) == 1)
        print(true || trace(2) == 2)
    "#;
    assert_eq!(run(source), "8\n3\n5\nfalse\ntrue\n");
}

#[test]
fn check_rejects_invalid_programs_with_diagnostics() {
    for source in [
        "print(missing)",
        "let empty = []",
        "let campur = [1, false]",
        "let table = {}",
        "let a = [1, 2]\na[0] = 3",
        "fn repeat(n: int) = repeat(n)\nprint(repeat(1))",
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("check"), false);
        assert!(!out.stdout.is_empty() || !out.stderr.is_empty(), "{source}");
    }
}

#[test]
fn json_diagnostic_has_location_and_explanation() {
    let project = Project::new("let price = 42\nprint(price + false)");
    let out = execute(project.gw("check").arg("--json"), false);
    let data = if out.stdout.is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    let json = String::from_utf8(data).unwrap();
    assert!(json.trim_start().starts_with(['{', '[']), "{json}");
    for field in ["code", "line", "column", "file", "message"] {
        assert!(json.contains(&format!("\"{field}\"")), "{json}");
    }
    assert!(json.contains(SOURCE), "{json}");
}

#[test]
fn division_by_zero_points_to_the_operator() {
    let project = Project::new("print(1 / 0)");
    let out = execute(&mut project.gw("run"), false);
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("example.gw:1:9 R002 division by zero"), "{err}");
}

#[test]
fn deep_recursion_works_and_runaway_recursion_fails_cleanly() {
    // 99999 nested calls segfaulted on the default 8 MiB stack before the
    // runtime raised it; unbounded recursion must report R006, not crash.
    assert_eq!(
        run("fn f(n: int) -> int = n == 0 ? 0 : f(n - 1) + 1\nprint(f(99999))"),
        "99999\n"
    );
    let project = Project::new("fn f(n: int) -> int = f(n + 1)\nprint(f(0))");
    let out = execute(&mut project.gw("run"), false);
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("R006 recursion too deep"), "{err}");
}

#[test]
fn arithmetic_bounds_and_empty_extrema_fail_at_runtime() {
    for source in [
        "fn increment(n: int) -> int = n + 1\nprint(increment(9223372036854775807))",
        "fn divide(n: int) -> int = 10 / n\nprint(divide(0))",
        "fn baca(a: [int], i: int) -> int = a[i]\nprint(baca([1, 2], 2))",
        "fn baca(a: [int], i: int) -> int = a[i]\nprint(baca([1, 2], -1))",
        "let n = 9223372036854775807\nn += 1\nprint(n)",
        "print(sum(x for x in [9223372036854775807, 1]))",
        "print(cumsum([9223372036854775807, 1])[1])",
        "print(min(range(0)))",
        "print(max(range(0)))",
        "print(min(x for x in [1] if x > 1))",
        "print(max(x for x in [1] if x > 1))",
    ] {
        let project = Project::new(source);
        execute(&mut project.gw("check"), true);
        execute(&mut project.gw("run"), false);
    }
}

#[test]
fn foundation_bytes_bitwise_and_crypto_vectors() {
    let source = r#"
        print(hex(sha256(bytes("abc"))))
        print(0xff & 0x0f)
        print(1 << 10)
        let b = unhex("00ff10")
        print(len(b))
        print(b[1])
        print(hex(append(b, 0xab)))
        print(append([1, 2], 3))
        let k = unhex("00000000000000000000000000000000")
        let n = unhex("000000000000000000000000")
        print(hex(aes_gcm_encrypt(k, n, bytes(""), bytes(""))))
        let s = unhex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a")
        print(hex(x25519_public(s)))
        print(hex(hmac_sha256(bytes("key"), bytes("The quick brown fox jumps over the lazy dog"))))
    "#;
    assert_eq!(
        run(source),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n\
         15\n1024\n3\n255\n00ff10ab\n[1, 2, 3]\n\
         58e2fccefa7e3061367f1d57a4e7455a\n\
         8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a\n\
         f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8\n"
    );
}

#[test]
fn imports_files_args_and_input() {
    let project = Project::empty();
    fs::write(
        project.0.join("inside.gw"),
        "fn bonus() = 7\n",
    )
    .unwrap();
    fs::write(
        project.0.join("lib.gw"),
        "import \"inside.gw\"\nfn multiply(a, b: int) = a * b + bonus()\n",
    )
    .unwrap();
    fs::write(
        project.0.join(SOURCE),
        "import \"lib.gw\"\n\
         print(multiply(6, 7))\n\
         print(args())\n\
         print(input())\n\
         print(write_file(\"data.txt\", \"hello file\"))\n\
         print(read_file(\"data.txt\"))\n",
    )
    .unwrap();
    let mut cmd = project.gw("run");
    cmd.args(["--", "one", "two"]);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(b"input\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "49\n[one, two]\ninput\ntrue\nhello file\n"
    );
}

#[test]
fn whatsmeow_jid_binary_and_noise_modules() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // whatsmeow/ is gitignored local-only material; a fresh clone has
    // nothing to import, so only run where those modules exist.
    if !root.join("whatsmeow/binary.gw").exists() {
        return;
    }
    let project = Project::empty();
    let source = format!(
        "import \"{}/whatsmeow/binary.gw\"\n\
         import \"{}/whatsmeow/noise.gw\"\n\
         print(wm_jid_user(\"628123:4@s.whatsapp.net\"))\n\
         print(wm_is_group(\"120363@g.us\"))\n\
         let node = wm_node_text(\"message\", [\"id\"], [\"ABC123\"], \"hello\")\n\
         print(wm_node_tag(node))\n\
         print(wm_node_attr(node, \"id\"))\n\
         print(wm_node_content_string(node))\n\
         let a_secret = x25519_secret()\n\
         let b_secret = x25519_secret()\n\
         let a = wm_noise_mix_shared(wm_noise_start(bytes(\"WA\")), a_secret, x25519_public(b_secret))\n\
         let b = wm_noise_mix_shared(wm_noise_start(bytes(\"WA\")), b_secret, x25519_public(a_secret))\n\
         let enc = wm_noise_encrypt(a, 0, bytes(\"secret\"))\n\
         print(str(wm_noise_decrypt(b, 0, enc[3])[3]))\n",
        root.display(),
        root.display()
    );
    fs::write(project.0.join(SOURCE), source).unwrap();
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "628123\ntrue\nmessage\nABC123\nhello\nsecret\n"
    );
}

#[test]
fn records_are_typed_mutable_and_shared() {
    let source = r#"
        record Jid { user: str, server: str, device: int }
        fn label(j: Jid) = j.user + "@" + j.server
        fn bump(j: Jid) { j.device += 1 }
        let j = Jid{user: "62812", server: "s.whatsapp.net", device: 0}
        let alias = j
        bump(j)
        alias.device += 1
        print(label(j) + ":" + str(j.device))
        print(j)
        print(j == Jid{user: "62812", server: "s.whatsapp.net", device: 2})
        print(j != Jid{user: "62812", server: "lid", device: 2})
        print(str([j]))
    "#;
    assert_eq!(
        run(source),
        "62812@s.whatsapp.net:2\n\
         Jid{user: 62812, server: s.whatsapp.net, device: 2}\n\
         true\ntrue\n\
         [Jid{user: 62812, server: s.whatsapp.net, device: 2}]\n"
    );
}

#[test]
fn maps_keep_insertion_order_and_mutate() {
    let source = r#"
        let attrs = {"id": "abc", "type": "result"}
        attrs["from"] = "62812@s.whatsapp.net"
        attrs["id"] = "xyz"
        print(attrs)
        print(len(attrs))
        print(map_has(attrs, "id"))
        print(map_get(attrs, "missing", "-"))
        print(map_keys(attrs))
        print(map_values(attrs))
        for k in attrs { print(k + "=" + attrs[k]) }
        print(map_del(attrs, "type"))
        print(map_del(attrs, "type"))
        print(attrs)
        print(attrs == {"id": "xyz", "from": "62812@s.whatsapp.net"})
        let counts: {str: int} = {}
        counts["a"] = 1
        counts["a"] += 41
        print(counts["a"])
        let nested = {"outer": {"inner": 7}}
        nested["outer"]["inner"] += 1
        print(nested)
    "#;
    assert_eq!(
        run(source),
        "{id: xyz, type: result, from: 62812@s.whatsapp.net}\n\
         3\ntrue\n-\n[id, type, from]\n[xyz, result, 62812@s.whatsapp.net]\n\
         id=xyz\ntype=result\nfrom=62812@s.whatsapp.net\n\
         true\nfalse\n{id: xyz, from: 62812@s.whatsapp.net}\ntrue\n42\n\
         {outer: {inner: 8}}\n"
    );
}

#[test]
fn recursive_node_record_like_whatsmeow() {
    let source = r#"
        record Node { tag: str, attrs: {str: str}, kids: [Node], data: bytes }
        fn find(node: Node, tag: str) -> str {
            if node.tag == tag { return map_get(node.attrs, "id", "-") }
            for kid in node.kids {
                let found = find(kid, tag)
                if found != "-" { return found }
            }
            return "-"
        }
        let root = Node{tag: "iq", attrs: {"id": "1"}, kids: [], data: bytes("")}
        root.kids = append(root.kids, Node{tag: "pair", attrs: {"id": "2"}, kids: [], data: unhex("00ff")})
        root.kids[0].attrs["ref"] = "x"
        print(root)
        print(find(root, "pair"))
        print(root.kids[0].data)
        print(len(root.kids))
    "#;
    assert_eq!(
        run(source),
        "Node{tag: iq, attrs: {id: 1}, kids: [Node{tag: pair, attrs: {id: 2, ref: x}, kids: [], data: 00ff}], data: }\n\
         2\n00ff\n1\n"
    );
}

#[test]
fn map_grows_past_hash_table_and_missing_key_fails() {
    let source = r#"
        let m: {str: int} = {}
        for i in range(500) { m["k" + str(i)] = i * 2 }
        let total = 0
        for k in m { total += m[k] }
        print(len(m))
        print(total)
        print(m["k499"])
        for i in range(250) { map_del(m, "k" + str(i * 2)) }
        print(len(m))
        print(map_has(m, "k0"))
        print(m["k499"])
        m["k0"] = -1
        print(m["k0"])
        print(len(m))
    "#;
    assert_eq!(run(source), "500\n249500\n998\n250\nfalse\n998\n-1\n251\n");

    let project = Project::new("let m = {\"a\": 1}\nprint(m[\"b\"])");
    let out = execute(&mut project.gw("run"), false);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("R009 map has no key 'b'"), "{stderr}");
    assert!(stderr.contains(":2:"), "{stderr}");
}

#[test]
fn cyclic_record_prints_ellipsis_and_equals_itself() {
    let source = r#"
        record Link { name: str, next: [Link] }
        let a = Link{name: "a", next: []}
        a.next = append(a.next, a)
        print(a == a)
        let text = str(a)
        print(len(text) > 20)
        print(contains(text, "..."))
    "#;
    assert_eq!(run(source), "true\ntrue\ntrue\n");
}

#[test]
fn imported_records_and_functions() {
    let project = Project::empty();
    fs::write(
        project.0.join("jid.gw"),
        "record Jid { user: str, device: int }\n\
         fn jid_label(j: Jid) = j.user + \":\" + str(j.device)\n",
    )
    .unwrap();
    fs::write(
        project.0.join(SOURCE),
        "import \"jid.gw\"\n\
         let j = Jid{user: \"628\", device: 3}\n\
         print(jid_label(j))\n\
         print(j)\n",
    )
    .unwrap();
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "628:3\nJid{user: 628, device: 3}\n"
    );
}

#[test]
fn record_and_map_diagnostics_are_clear() {
    for (source, needle) in [
        (
            "record Jid { user: str, device: int }\nlet j = Jid{user: \"a\"}",
            "missing field(s): device",
        ),
        (
            "record Jid { user: str }\nlet j = Jid{user: \"a\"}\nprint(j.device)",
            "has no field 'device'",
        ),
        ("let m = {}", "annotate it, as in let m: {str:int} = {}"),
        ("let xs = [1]\nxs[0] = 2", "arrays and bytes are immutable"),
        ("print(Nope{x: 1})", "unknown record 'Nope'"),
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("check"), false);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains(needle), "{source}: {stderr}");
    }
}

#[test]
fn float_arithmetic_collections_and_conversions() {
    let source = r#"
        record Point { x: float, y: float }
        fn scale(p: Point, factor: float) -> float = (p.x + p.y) * factor
        let p = Point{x: 1.5, y: 2.25}
        p.x += 0.25
        print(p)
        print(scale(p, 2.0))
        print(7.0 / 2.0)
        print(7.5 % 2.0)
        print(1.0 / 0.0)
        print(0.0 / 0.0)
        print(-0.0)
        print(float(3))
        print(int(-2.9))
        print(float("2.5e2"))
        print([1.5, -2.5])
        print(sum([1.5, 2.5]))
        print(cumsum([0.5, 1.5, 2.0]))
        print(min([3.5, 1.5]) + max(2.5, 9.5))
        print(sum(v * 2.0 for v in [1.5, 2.5] if v > 2.0))
        let m: {str: float} = {}
        m["pi"] = 3.5
        print(m)
        print(m == {"pi": 3.5})
        print(0o600)
        print(2e3 + 1.25e-2)
    "#;
    assert_eq!(
        run(source),
        "Point{x: 1.75, y: 2.25}\n8.0\n3.5\n1.5\ninf\nnan\n-0.0\n3.0\n-2\n250.0\n\
         [1.5, -2.5]\n4.0\n[0.5, 2.0, 4.0]\n11.0\n5.0\n{pi: 3.5}\ntrue\n384\n2000.0125\n"
    );
    for source in ["print(1.5 + 1)", "let x: float = 1", ] {
        let project = Project::new(source);
        execute(&mut project.gw("check"), false);
    }
    // int(float) out of range and float(str) garbage fail cleanly.
    for source in [
        "print(int(1.0 / 0.0))",
        "print(int(9.3e18))",
        "print(float(\"abc\"))",
        "print(float(\"1e999\"))",
    ] {
        let project = Project::new(source);
        execute(&mut project.gw("run"), false);
    }
}

#[test]
fn decrypt_try_recovers_from_bad_auth_and_padding() {
    let source = r#"
        let k = unhex("00000000000000000000000000000000")
        let n = unhex("000000000000000000000000")
        let enc = aes_gcm_encrypt(k, n, bytes("hello"), bytes("aad"))
        let ok = aes_gcm_decrypt_try(k, n, enc, bytes("aad"))
        print(len(ok))
        print(str(ok[0]))
        print(len(aes_gcm_decrypt_try(k, n, enc, bytes("wrong"))))
        print(len(aes_gcm_decrypt_try(bytes("x"), n, enc, bytes("aad"))))
        print(len(aes_gcm_decrypt_try(k, bytes("x"), enc, bytes("aad"))))
        print(len(aes_gcm_decrypt_try(k, n, bytes("short"), bytes(""))))
        let empty = aes_gcm_decrypt_try(k, n, aes_gcm_encrypt(k, n, bytes(""), bytes("")), bytes(""))
        print(len(empty))
        print(len(empty[0]))
        let iv = unhex("00000000000000000000000000000000")
        let cbc = aes_cbc_encrypt(k, iv, bytes("secret123"))
        print(str(aes_cbc_decrypt_try(k, iv, cbc)[0]))
        print(len(aes_cbc_decrypt_try(k, iv, slice(cbc, 0, 15))))
        print(len(aes_cbc_decrypt_try(bytes("x"), iv, cbc)))
        // Corrupt the last block: padding check must fail, not abort.
        let broken = slice(cbc, 0, len(cbc) - 1) + append(bytes(""), cbc[len(cbc) - 1] ^ 0xff)
        print(len(aes_cbc_decrypt_try(k, iv, broken)) <= 1)
        print("still alive")
    "#;
    assert_eq!(
        run(source),
        "1\nhello\n0\n0\n0\n0\n1\n0\nsecret123\n0\n0\ntrue\nstill alive\n"
    );
    // The plain variants still abort on bad auth (programmer error path).
    let project = Project::new(
        "let k = unhex(\"00000000000000000000000000000000\")\n\
         let n = unhex(\"000000000000000000000000\")\n\
         print(aes_gcm_decrypt(k, n, aes_gcm_encrypt(k, n, bytes(\"x\"), bytes(\"\")), bytes(\"y\")))",
    );
    let out = execute(&mut project.gw("run"), false);
    assert!(String::from_utf8(out.stderr).unwrap().contains("gcm authentication failed"));
}

#[test]
fn atomic_file_save_chmod_rename_delete() {
    let project = Project::new(
        "print(make_dir(\"data/sub\"))\n\
         print(make_dir(\"data/sub\"))\n\
         print(write_bytes_atomic(\"data/sub/store.bin\", bytes(\"contents-v1\"), 0o600))\n\
         print(file_mode(\"data/sub/store.bin\"))\n\
         print(read_file(\"data/sub/store.bin\"))\n\
         print(write_bytes_atomic(\"data/sub/store.bin\", bytes(\"contents-v2-long\"), 0o640))\n\
         print(file_mode(\"data/sub/store.bin\"))\n\
         print(read_file(\"data/sub/store.bin\"))\n\
         print(chmod_file(\"data/sub/store.bin\", 0o600))\n\
         print(file_mode(\"data/sub/store.bin\"))\n\
         print(rename_file(\"data/sub/store.bin\", \"data/sub/store2.bin\"))\n\
         print(exists(\"data/sub/store.bin\"))\n\
         print(delete_file(\"data/sub/store2.bin\"))\n\
         print(delete_file(\"data/sub/store2.bin\"))\n\
         print(file_mode(\"data/sub/store2.bin\"))\n\
         print(write_file_atomic(\"data/notes.txt\", \"hello\", 0o644))\n\
         print(read_file(\"data/notes.txt\"))\n\
         print(write_bytes_atomic(\"not-found/x.bin\", bytes(\"x\"), 0o600))\n\
         print(chmod_file(\"data/notes.txt\", 99999))\n\
         print(rename_file(\"not-found\", \"data/x\"))\n",
    );
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "true\ntrue\ntrue\n384\ncontents-v1\ntrue\n416\ncontents-v2-long\ntrue\n384\n\
         true\nfalse\ntrue\nfalse\n-1\ntrue\nhello\nfalse\nfalse\nfalse\n"
    );
    // No temp files left behind, even after the failed atomic write.
    for dir in ["data", "data/sub"] {
        for entry in fs::read_dir(project.0.join(dir)).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.contains(".tmp."), "{dir}/{name}");
        }
    }
}

#[test]
fn tcp_event_loop_poll_timeout_and_nonblocking() {
    // One process, one thread: listener + two clients interleaved via
    // fd_poll, exactly the whatsmeow client shape (socket + timers).
    let source = r#"
        let listener = tcp_listen(0)
        let port = tcp_port(listener)
        print(port > 0)
        let a = tcp_connect_timeout("127.0.0.1", port, 2000)
        let b = tcp_connect_timeout("127.0.0.1", port, 2000)
        print(a >= 0 && b >= 0)
        print(tcp_poll(listener, 1000))
        let sa = tcp_accept(listener)
        let sb = tcp_accept(listener)
        print(sa >= 0 && sb >= 0)
        let t0 = now_ms()
        print(tcp_poll(sa, 150))
        print(now_ms() - t0 >= 100)
        print(len(tcp_recv_timeout(sa, 64, 50)))
        print(tcp_send(a, bytes("hello-a")))
        print(fd_poll([sa, sb], 1000))
        print(str(tcp_recv_timeout(sa, 64, 0)))
        print(fd_poll_write([b], 1000))
        print(tcp_send_nb(b, bytes("hello-b")))
        print(str(tcp_recv(sb, 64)))
        tcp_close(a)
        print(tcp_poll(sa, 1000))
        print(len(tcp_recv_timeout(sa, 64, 0)))
        let t1 = now_ms()
        print(tcp_connect_timeout("127.0.0.1", port, 2000) >= 0)
        print(now_ms() - t1 < 3000)
        print(tcp_set_nonblocking(b, true))
        print(len(tcp_recv_timeout(b, 64, 0)))
        print(tcp_set_nonblocking(b, false))
        print(fd_poll([], 10))
        let dead = tcp_listen(0)
        let dead_port = tcp_port(dead)
        tcp_close(dead)
        print(tcp_connect_timeout("127.0.0.1", dead_port, 500))
        print("done")
    "#;
    assert_eq!(
        run(source),
        "true\ntrue\n1\ntrue\n0\ntrue\n0\n7\n[1, 0]\nhello-a\n[1]\n7\nhello-b\n\
         1\n0\ntrue\ntrue\ntrue\n0\ntrue\n[]\n-1\ndone\n"
    );
}

#[test]
fn zlib_gzip_python_vectors_roundtrip_and_recovery() {
    // Hex vectors generated with Python zlib/gzip (level 6/0/9, a
    // named gzip member, and a multi-member gzip stream).
    let source = r#"
        fn flip(b: bytes, i: int) -> bytes =
            slice(b, 0, i) + append(bytes(""), b[i] ^ 0xff) + slice(b, i + 1, len(b))
        let hello = bytes("hello world")
        print(hex(zlib_compress(hello)[0]))
        print(hex(zlib_compress(hello, 0)[0]))
        print(hex(zlib_compress(hello, 9)[0]))
        print(hex(gzip_compress(hello)[0]))
        print(hex(zlib_compress(bytes(""))[0]))
        print(hex(gzip_compress(bytes(""))[0]))
        print(str(zlib_decompress(unhex("789ccb48cdc9c95728cf2fca4901001a0b045d"), 100)[0]))
        print(str(zlib_decompress(unhex("7801010b00f4ff68656c6c6f20776f726c641a0b045d"))[0]))
        print(str(gzip_decompress(unhex("1f8b08080000000002ff61707073746174652e62696e00cb48cdc9c95728cf2fca49010085114a0d0b000000"), 100)[0]))
        print(str(gzip_decompress(unhex("1f8b08000000000002ffcb48cdc9c9570000f6f981ed060000001f8b08000000000002ff2bcf2fca4901004311773a05000000"), 100)[0]))
        let empty = zlib_decompress(unhex("789c030000000001"), 0)
        print(len(empty))
        print(len(empty[0]))
        // Roundtrip data far past one stored block / window, every level.
        let data = bytes("node iq attrs id abc from 628@s.whatsapp.net ")
        while len(data) < 200000 { data = data + data }
        data = slice(data, 0, 200000)
        for level in [0, 1, 6, 9] {
            let packed = zlib_compress(data, level)[0]
            let back = zlib_decompress(packed, len(data))
            print(len(back) == 1 && back[0] == data)
            let gpacked = gzip_compress(data, level)[0]
            let gback = gzip_decompress(gpacked, len(data))
            print(len(gback) == 1 && gback[0] == data)
        }
        print(len(zlib_compress(data)[0]) < len(data) / 10)
        // Output cap is a hard anti-zip-bomb limit, exact cap succeeds.
        let packed = zlib_compress(data)[0]
        print(len(zlib_decompress(packed, len(data) - 1)))
        print(len(zlib_decompress(packed, -1)))
        print(len(zlib_decompress(packed, 2000000000)))
        // Corrupt/truncated/trailing input recovers as [], never aborts.
        let z = zlib_compress(hello)[0]
        print(len(zlib_decompress(flip(z, 5), 100)))
        print(len(zlib_decompress(flip(z, len(z) - 1), 100)))
        print(len(zlib_decompress(slice(z, 0, len(z) - 1), 100)))
        print(len(zlib_decompress(z + bytes("x"), 100)))
        print(len(zlib_decompress(bytes(""), 100)))
        print(len(zlib_decompress(unhex("78bb") + slice(z, 2, len(z)), 100)))
        let g = gzip_compress(hello)[0]
        print(len(gzip_decompress(flip(g, len(g) - 8), 100)))
        print(len(gzip_decompress(flip(g, len(g) - 1), 100)))
        print(len(gzip_decompress(flip(g, 0), 100)))
        print(len(gzip_decompress(slice(g, 0, len(g) - 1), 100)))
        print(len(gzip_decompress(g + bytes("x"), 100)))
        print(len(gzip_decompress(z, 100)))
        print(len(zlib_decompress(g, 100)))
        print(len(zlib_compress(hello, -1)))
        print(len(zlib_compress(hello, 10)))
        print(len(gzip_compress(hello, 99)))
        print("still alive")
    "#;
    assert_eq!(
        run(source),
        "789ccb48cdc9c95728cf2fca4901001a0b045d\n\
         7801010b00f4ff68656c6c6f20776f726c641a0b045d\n\
         78dacb48cdc9c95728cf2fca4901001a0b045d\n\
         1f8b08000000000000ffcb48cdc9c95728cf2fca49010085114a0d0b000000\n\
         789c030000000001\n\
         1f8b08000000000000ff03000000000000000000\n\
         hello world\nhello world\nhello world\nhello world\n1\n0\n\
         true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n\
         0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n\
         still alive\n"
    );
    for source in [
        "print(zlib_compress(\"x\"))",
        "print(zlib_decompress(bytes(\"\"), \"x\"))",
        "print(gzip_compress(bytes(\"\"), 1, 2))",
        "print(arena_reset(\"x\"))",
        "print(arena_mark(1))",
    ] {
        let project = Project::new(source);
        execute(&mut project.gw("check"), false);
    }
}

#[test]
fn arena_mark_reset_reclaims_loop_temporaries() {
    // Long-lived state is allocated before the mark; each iteration
    // builds a record/map/array/compressed node, keeps only an int,
    // and resets. Arena use must return exactly to the base, and the
    // pre-mark state must survive untouched. This is explicit reset,
    // not a GC: nothing allocated after a mark may be used past it.
    let source = r#"
        record Node { tag: str, attrs: {str: str}, kids: [Node] }
        record State { name: str, total: int }
        let state = State{name: "client", total: 0}
        let keep = {"id": "abc"}
        let base = arena_used()
        let i = 0
        while i < 20000 {
            let mark = arena_mark()
            let attrs = {"id": "x" + str(i), "from": "628@s.whatsapp.net"}
            let node = Node{tag: "iq", attrs: attrs, kids: []}
            node.kids = append(node.kids, Node{tag: "pair", attrs: {}, kids: []})
            let packed = zlib_compress(bytes(str(node)))[0]
            let back = zlib_decompress(packed, 10000)
            state.total += len(back[0]) + len(node.kids)
            if !arena_reset(mark) { print("reset failed") }
            i += 1
        }
        print(arena_used() == base)
        print(state.name)
        print(state.total > 20000)
        print(keep)
        // Nested marks: resetting the outer spends the inner too.
        let outer = arena_mark()
        let before = arena_used()
        let big = bytes("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        while len(big) < 50000 { big = big + big }
        print(arena_used() > before)
        let inner = arena_mark()
        let tmp = big + big
        print(len(tmp) > 50000)
        print(arena_reset(inner))
        print(arena_reset(inner))
        print(arena_reset(outer))
        print(arena_reset(outer))
        print(arena_used() == before)
        print(arena_reset(999999))
        print(arena_reset(0))
        print(arena_reset(-1))
        print(state)
        // Scratch buffers do not land in the arena: receiving a small
        // packet with a 64 KiB buffer and polling keep only the exact
        // result, not the whole buffer.
        let listener = tcp_listen(0)
        let client = tcp_connect("127.0.0.1", tcp_port(listener))
        let server = tcp_accept(listener)
        print(tcp_send(client, bytes("hello")))
        let before_recv = arena_used()
        let got = tcp_recv(server, 65536)
        print(str(got))
        print(arena_used() - before_recv < 1024)
        let before_poll = arena_used()
        print(fd_poll([server], 0))
        print(arena_used() - before_poll < 1024)
    "#;
    assert_eq!(
        run(source),
        "true\nclient\ntrue\n{id: abc}\ntrue\ntrue\ntrue\nfalse\ntrue\nfalse\n\
         true\nfalse\nfalse\nfalse\nState{name: client, total: 2128890}\n5\nhello\ntrue\n[0]\ntrue\n"
    );
}

#[test]
fn len_counts_codepoints_through_every_string_path() {
    let source = r#"
        let s = "héllo" + "🌏" + str(42)
        print(len(s))
        print(len(substr(s, 0, 7)))
        print(len(str(slice(bytes(s), 0, 6))))
        let b = bytes("é")
        b = append(b, 0x80)
        print(len(b))
        print(len(str(b)))
        let xs = ["🌏🌏", "ab"]
        print(len(xs[0]) + len(xs[1]))
        print(len(str([1, 2])))
        print(len(""))
    "#;
    assert_eq!(run(source), "8\n7\n5\n3\n1\n4\n6\n0\n");
}

#[test]
fn runtime_bounds_and_truncation_guards() {
    // int() parses the full i64 range, including the minimum.
    // A huge fd must not truncate to a real one (stdout), and an
    // out-of-range port must not wrap to a valid one.
    let source = r#"
        print(int("-9223372036854775808"))
        print(int("9223372036854775807"))
        tcp_close(4294967297)
        print("stdout alive")
        print(tcp_listen(65536))
        print(tcp_listen(-1))
        print(tcp_connect("127.0.0.1", 70000))
        print(tcp_poll(4294967297, 0))
        print(fd_poll([4294967297], 0))
        print(exists("nope\0/etc/passwd"))
        print(env("HOME\0X") == "")
    "#;
    assert_eq!(
        run(source),
        "-9223372036854775808\n9223372036854775807\nstdout alive\n-1\n-1\n-1\n-1\n[-1]\nfalse\ntrue\n"
    );
    // Embedded NUL in a float literal text is invalid, not a prefix.
    let project = Project::new("print(float(\"1.5\\0junk\"))");
    execute(&mut project.gw("run"), false);
}

#[test]
fn distinct_cyclic_records_fail_equality_cleanly() {
    let source = r#"
        record Link { name: str, next: [Link] }
        let a = Link{name: "a", next: []}
        a.next = append(a.next, a)
        let b = Link{name: "a", next: []}
        b.next = append(b.next, b)
        print(a == b)
    "#;
    let project = Project::new(source);
    let out = execute(&mut project.gw("run"), false);
    assert!(String::from_utf8(out.stderr).unwrap().contains("R010"));
}

#[test]
fn ffi_calls_libm_and_libc() {
    // Needs the system cc (like --release); skip where unavailable.
    if Command::new("cc").arg("--version").output().is_err() {
        return;
    }
    let source = r#"
        extern "m" fn sqrt(x: float) -> float
        extern "m" fn pow(x, y: float) -> float
        extern fn strcmp(a, b: str) -> int
        extern fn getenv(name: str) -> str
        print(sqrt(16.0))
        print(pow(2.0, 10.0))
        print(strcmp("abc", "abc"))
        print(strcmp("abc", "abd") < 0)
        print(len(getenv("GWEJH_FFI_MISSING_VAR_XYZ")))
    "#;
    assert_eq!(run(source), "4.0\n1024.0\n0\ntrue\n0\n");
}

#[test]
fn fondasi_08_methods_rest_pipe_optional_regex() {
    let source = r#"
        import "std:queue"
        enum Status { Pending, Done }
        record User {
            name: str,
            age: int = 0,
            fn greet(prefix: str = "hello") -> str = prefix + " " + self.name
        }
        fn total(...nums: int) -> int = sum(nums)
        fn parse_age(text: str) -> int! {
            let n = parse_int_try(text)
            if len(n) == 0 { return err("not a number") }
            return ok(n[0])
        }
        let u = User{name: "Rina", age: 20}
        print(u.greet())
        print(total(1, 2, 3), total(...[4, 5]))
        print("  x " |> trim() |> upper())
        let maybe: int? = none
        print(maybe ?? 42)
        print(Status.Done)
        match Status.Done { case Status.Done { print("done") } else { print("not yet") } }
        let (num, word) = (1, "one")
        print(num, word)
        print([x * 2 for x in [1, 2, 3] if x > 1])
        print(regex_find("^\\.([a-z]+) (.+)$", ".menu hello"))
        print(regex_match("(a+)+$", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!"))
        print(split("a,b", ","), sort([3, 1, 2]))
        if ok age = parse_age("33") { print(age) }
        let q = queue_new()
        q.push("one")
        print(q.pop() ?? "-")
        assert_eq(total(2, 3), 5)
    "#;
    assert_eq!(
        run(source),
        "hello Rina\n6 9\nX\n42\nStatus.Done\ndone\n1 one\n[4, 6]\n[.menu hello, menu, hello]\nfalse\n[a, b] [1, 2, 3]\n33\none\n"
    );
}

#[test]
fn match_binding_patterns_and_optional_subjects() {
    // Binding cases some(v) / ok(v) / err(e) bind the payload
    // (the same name may bind different types in sibling
    // cases), and equality cases match over optional, result,
    // and array subjects, natively and in the Wasm backend.
    let source = r#"
        fn main() {
            let maybe: int? = 41
            match maybe {
                case 41 { print("value") }
                case none { print("none") }
                else { print("other") }
            }
            match maybe {
                case some(v) { print(v + 1) }
                case none { print("none") }
            }
            let outcome: (int, str)! = err("bad")
            match outcome {
                case ok(v) { print(v) }
                case err(v) { print(v) }
            }
            let good: int! = ok(7)
            match good {
                case ok(7) { print("ok seven") }
                case ok(v) { print(v) }
                case err(e) { print(e) }
            }
            match maybe {
                case some(_) { print("discard") }
                else { print("no discard") }
            }
        }
    "#;
    assert_eq!(run(source), "value\n42\nbad\nok seven\ndiscard\n");
    let project = Project::new(source);
    let out = execute(&mut project.gw("wasm"), true);
    assert!(!out.stdout.is_empty());
    // A binding case against the wrong subject shape, and a
    // name already in use, are checker errors.
    for (bad, message) in [
        (
            "let x: int = 1\nmatch x { case some(v) { print(v) } }",
            "match case some(...) needs an optional T?, got int",
        ),
        (
            "let x: int? = 1\nmatch x { case ok(v) { print(v) } }",
            "match case ok(...) needs a result T!, got int?",
        ),
        (
            "let v = 1\nlet x: int? = 2\nmatch x { case some(v) { print(v) } }",
            "name 'v' already in use",
        ),
    ] {
        let project = Project::new(bad);
        let out = execute(&mut project.gw("check"), false);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains(message), "{stderr}");
    }
}

#[test]
fn match_exhaustiveness_is_checked() {
    // Every enum variant, bool literal, and optional/result
    // constructor must be covered, or an else arm with a body
    // must catch the rest; other subjects always need the else.
    // An exhaustive match whose arms all return returns on
    // every path.
    let source = r#"
        enum Color { Red, Blue }
        fn label(c: Color) -> str {
            match c {
                case Color.Red { return "red" }
                case Color.Blue { return "blue" }
            }
        }
        fn main() {
            print(label(Color.Blue))
            match true {
                case true { print("yes") }
                case false { print("no") }
            }
            match 1 {
                case 1 { print("one") }
                else { print("other") }
            }
        }
    "#;
    assert_eq!(run(source), "blue\nyes\none\n");
    for (bad, message) in [
        (
            "enum Color { Red, Blue, Green }\nlet c = Color.Red\nmatch c { case Color.Red { print(1) } }",
            "match is not exhaustive: missing Color.Blue, Color.Green",
        ),
        (
            "match true { case true { print(1) } }",
            "match is not exhaustive: missing false",
        ),
        (
            "let x: int? = 1\nmatch x { case some(v) { print(v) } }",
            "match is not exhaustive: missing none",
        ),
        (
            "let y: int! = ok(1)\nmatch y { case ok(v) { print(v) } }",
            "match is not exhaustive: missing err(...)",
        ),
        (
            "match 1 { case 1 { print(1) } }",
            "match is not exhaustive: cases cannot cover every value",
        ),
        (
            "enum Color { Red, Blue }\nmatch Color.Red { case Color.Red { print(1) } else { } }",
            "match is not exhaustive: missing Color.Blue",
        ),
    ] {
        let project = Project::new(bad);
        let out = execute(&mut project.gw("check"), false);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains(message), "{stderr}");
        assert!(stderr.contains("E211"), "{stderr}");
    }
}

#[test]
fn closures_capture_by_reference() {
    let out = run(
        "fn make_counter(start: int) -> fn() -> int {\n\
             let n = start\n\
             return fn() -> int { n += 1\n return n }\n\
         }\n\
         let a = make_counter(10)\n\
         let b = make_counter(100)\n\
         print(a(), a(), b())\n\
         let factor = 3\n\
         let scale = fn(x: int) = x * factor\n\
         factor = 4\n\
         print(scale(7))\n\
         let fns: [fn() -> int] = []\n\
         for i in range(3) { fns = append(fns, fn() -> int = i * 10) }\n\
         print(fns[0](), fns[1](), fns[2]())",
    );
    assert_eq!(out, "11 12 101\n28\n0 10 20\n");
}

#[test]
fn generics_monomorphize() {
    let out = run(
        "fn identity[T](x: T) -> T = x\n\
         fn first[T](xs: [T]) -> T = xs[0]\n\
         record Box[T] { value: T, fn get() -> T = self.value\n\
             fn map[U](f: fn(T) -> U) -> Box[U] = Box[U]{value: f(self.value)} }\n\
         print(identity(42), identity(\"hello\"), first([10, 20]))\n\
         let b: Box[int] = Box[int]{value: 5}\n\
         print(b.get(), b.map(fn(x: int) -> str = \"n=\" + str(x)).get())",
    );
    assert_eq!(out, "42 hello 10\n5 n=5\n");
}

#[test]
fn inheritance_interface_trait_dispatch() {
    let out = run(
        "interface Speaker { fn speak() -> str }\n\
         trait Greeter { fn name() -> str\n\
             fn greet() -> str = \"hello, \" + self.name() }\n\
         record Animal implements Speaker, Greeter { label: str,\n\
             fn name() -> str = self.label\n\
             fn speak() -> str = \"...\" }\n\
         record Dog extends Animal { breed: str,\n\
             fn speak() -> str = \"woof\" }\n\
         fn announce(s: Speaker) -> str = s.speak()\n\
         let d = Dog{label: \"Bimo\", breed: \"mixed\"}\n\
         let animals: [Animal] = [d]\n\
         print(d.greet(), announce(d), animals[0].speak())",
    );
    assert_eq!(out, "hello, Bimo woof woof\n");
}

#[test]
fn exceptions_throw_catch_finally() {
    let out = run(
        "fn risky(n: int) -> int {\n\
             if n < 0 { throw \"negative\" }\n\
             if n == 0 { throw 404 }\n\
             return n * 2 }\n\
         try { print(risky(-1)) } catch (e) { print(\"catch\", e) }\n\
         finally { print(\"finally\") }\n\
         try { risky(0) } catch (code: int) { print(\"code\", code) }",
    );
    assert_eq!(out, "catch negative\nfinally\ncode 404\n");
}

#[test]
fn async_await_spawn_channel_threads() {
    let out = run(
        "async fn work(n: int) -> int { sleep_ms(30); return n * n }\n\
         let a = work(6)\n\
         let b = work(7)\n\
         print(await a + await b)\n\
         let ch = channel[int]()\n\
         let p = spawn(fn() -> int { ch.send(10); ch.send(20); return 99 })\n\
         print(ch.recv(), ch.recv(), await p)",
    );
    assert_eq!(out, "85\n10 20 99\n");
}

#[test]
fn async_generic_and_future_channel_containers() {
    // Async generic instantiations yield Future[T]; futures and
    // channels stored in record fields, arrays, maps, tuples,
    // and optionals print as the generic record form and compare
    // by identity. Channel[void] queues a dummy value.
    let out = run(
        "async fn ident[T](x: T) -> T { return x }\n\
         async fn square(n: int) -> int { return n * n }\n\
         record Job { f: Future[int], ch: Channel[int] }\n\
         fn nothing() { print(\"n\") }\n\
         print(await ident[int](41), await ident[str](\"hi\"))\n\
         let job = Job{f: square(6), ch: channel[int]()}\n\
         job.ch.send(7)\n\
         print(await job.f, job.ch.recv(), job)\n\
         let fs = [square(3), square(4)]\n\
         print(await fs[0], await fs[1], fs)\n\
         let m: {str: Future[int]} = {\"a\": square(5)}\n\
         print(await m[\"a\"], m)\n\
         let pair = (square(8), channel[bool]())\n\
         print(await pair[0], pair)\n\
         let opt: Future[int]? = square(9)\n\
         print(await (opt ?? square(0)))\n\
         let ch = channel[void]()\n\
         print(ch.try_recv())\n\
         ch.send(nothing())\n\
         print(ch.try_recv())\n\
         ch.send(nothing())\n\
         ch.recv()\n\
         print(\"done\")",
    );
    assert_eq!(
        out,
        "41 hi\n36 7 Job{f: record, ch: record}\n9 16 [record, record]\n\
         25 {a: record}\n64 (record, record)\n81\nnone\nn\nsome(0)\nn\ndone\n"
    );
}

#[test]
fn spawn_data_race_rejected_and_channel_pattern_exact() {
    // Ten workers incrementing one captured record used to lose
    // updates (about 59k-60k of 100000); the checker now rejects
    // writing a captured variable inside spawn (E233), and the
    // channel pattern sums exactly.
    let out = run(
        "let done = channel[int]()\n\
         for w in range(10) {\n\
             let f = spawn(fn() -> int {\n\
                 let local = 0\n\
                 for i in range(10000) { local += 1 }\n\
                 done.send(local)\n\
                 return local }) }\n\
         let total = 0\n\
         for w in range(10) { total += done.recv() }\n\
         print(total)",
    );
    assert_eq!(out, "100000\n");
    for source in [
        "record Counter { n: int }\n\
         let counter = Counter{n: 0}\n\
         print(await spawn(fn() -> int { counter.n += 1; return counter.n }))",
        "record Counter { n: int }\n\
         async fn bump(c: Counter) -> int { c.n += 1; return c.n }\n\
         let counter = Counter{n: 0}\n\
         print(await bump(counter))",
        // Enclosing thread writes while the spawn reader may run.
        "record Counter { n: int }\n\
         let counter = Counter{n: 0}\n\
         let f = spawn(fn() -> int { sleep_ms(50); return counter.n })\n\
         counter.n += 1\n\
         print(await f)",
        // Stored handler called inside spawn writes its capture.
        "record Counter { n: int }\n\
         let counter = Counter{n: 0}\n\
         let jobs = [fn() -> int { counter.n += 1; return counter.n }]\n\
         print(await spawn(fn() -> int { return jobs[0]() }))",
        // Record used after sending it through a channel.
        "record Counter { n: int }\n\
         let ch = channel[Counter]()\n\
         let counter = Counter{n: 0}\n\
         ch.send(counter)\n\
         counter.n += 1",
        // Enclosing thread writes while a reader closure
        // captured by the spawn closure may still run: the
        // reader's captures stay live transitively.
        "record Counter { n: int }\n\
         let counter = Counter{n: 0}\n\
         let get = fn() -> int { return counter.n }\n\
         let f = spawn(fn() -> int = get())\n\
         counter.n += 1\n\
         print(await f)",
        // Stored field handler called inside spawn writes
        // its capture (E233, not the E217 the h.cb()
        // spelling gets outside spawn).
        "record Counter { n: int }\n\
         record Holder { cb: fn() -> int }\n\
         let counter = Counter{n: 0}\n\
         let h = Holder{cb: fn() -> int { counter.n += 1; return counter.n }}\n\
         let f = spawn(fn() -> int { return h.cb() })\n\
         print(await f)",
        // Array-element reader inside spawn: the enclosing
        // write names the spawn closure, like a direct
        // capture, so awaiting the future joins it.
        "record Counter { n: int }\n\
         let counter = Counter{n: 0}\n\
         let jobs = [fn() -> int { return counter.n }]\n\
         let f = spawn(fn() -> int { return jobs[0]() })\n\
         counter.n += 1\n\
         print(await f)",
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("check"), false);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains("E233 data race: 'counter'"), "{stderr}");
    }
    // Awaiting the reader first makes the write safe again.
    let out = run(
        "record Counter { n: int }\n\
         let counter = Counter{n: 41}\n\
         let f = spawn(fn() -> int { return counter.n })\n\
         print(await f)\n\
         counter.n += 1\n\
         print(counter.n)",
    );
    assert_eq!(out, "41\n42\n");
    // The scalar reader-closure variant is rejected too,
    // and awaiting an array-element reader joins it.
    let project = Project::new(
        "let total = 0\n\
         let get = fn() -> int { return total }\n\
         let f = spawn(fn() -> int = get())\n\
         total += 1\n\
         print(await f)",
    );
    let out = execute(&mut project.gw("check"), false);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("E233 data race: 'total'"), "{stderr}");
    let out = run(
        "record Counter { n: int }\n\
         let counter = Counter{n: 41}\n\
         let jobs = [fn() -> int { return counter.n }]\n\
         let f = spawn(fn() -> int { return jobs[0]() })\n\
         print(await f)\n\
         counter.n += 1\n\
         print(counter.n)",
    );
    assert_eq!(out, "41\n42\n");
}

#[test]
fn async_bool_void_and_optional_record() {
    // Future[bool] and Future[void] (async fn and spawn closure):
    // a void future is awaited for its effect, never as a value.
    // Record? wraps a record or none in let/return/field position.
    let out = run(
        "record Animal { label: str, age: int = 3 }\n\
         record Node { value: int, next: Node? = none }\n\
         async fn ready(n: int) -> bool { return n > 2 }\n\
         async fn work() { print(\"in work\") }\n\
         fn find(code: int) -> Animal? {\n\
             if code == 1 { return Animal{label: \"cat\", age: 4} }\n\
             return none }\n\
         print(await ready(5), await ready(1))\n\
         let f = work()\n\
         await f\n\
         print(\"after void\")\n\
         let g = spawn(fn() -> bool { return true })\n\
         print(await g)\n\
         let h = spawn(fn() { print(\"spawn void\") })\n\
         await h\n\
         let a: Animal? = find(1)\n\
         let b: Animal? = find(9)\n\
         print(a, b, is_none(a), is_none(b))\n\
         print(a ?? Animal{label: \"dog\"}, b ?? Animal{label: \"dog\"})\n\
         print(Node{value: 1, next: Node{value: 2}})",
    );
    assert_eq!(
        out,
        "true false\nin work\nafter void\ntrue\nspawn void\n\
         some(Animal{label: cat, age: 4}) none false true\n\
         Animal{label: cat, age: 4} Animal{label: dog, age: 3}\n\
         Node{value: 1, next: [Node{value: 2, next: []}]}\n"
    );
}

#[test]
fn future_await_is_idempotent_and_concurrent() {
    // Awaiting twice used to pthread_join twice and decrement the
    // worker count for another future, letting gc_collect run (and
    // free arena blocks) while that worker was still running.
    let out = run(
        "let a = spawn(fn() -> int { return 1 })\n\
         let b = spawn(fn() -> int { sleep_ms(300); return 2 })\n\
         print(await a, await a, gc_collect(), await b, await b)\n\
         let shared = spawn(fn() -> int { sleep_ms(50); return 10 })\n\
         let w1 = spawn(fn() -> int { return await shared + 1 })\n\
         let w2 = spawn(fn() -> int { return await shared + 2 })\n\
         print(await w1 + await w2 + await shared)\n\
         async fn failer() -> int { throw \"boom\" }\n\
         let f = failer()\n\
         try { print(await f) } catch (e) { print(\"first\", e) }\n\
         try { print(await f) } catch (e) { print(\"second\", e) }",
    );
    assert_eq!(out, "1 1 -1 2 2\n33\nfirst boom\nsecond boom\n");
}

#[test]
fn channel_and_future_values_are_gc_roots() {
    // A queued channel value and a finished-but-unawaited future
    // result used to be invisible to the collector, so gc_collect
    // freed their (dedicated, >8 KiB) arena blocks and recv/await
    // read freed memory. A finished future also no longer blocks
    // collection until it is awaited.
    let out = run(
        "let ch = channel[str]()\n\
         let p = spawn(fn() -> int { ch.send(repeat(\"x\", 20000)); return 0 })\n\
         print(await p)\n\
         print(gc_collect() >= 0)\n\
         let s = ch.recv()\n\
         print(len(s), s == repeat(\"x\", 20000))\n\
         let f = spawn(fn() -> str { return repeat(\"y\", 20000) })\n\
         let collected = false\n\
         for i in range(100) {\n\
             if gc_collect() >= 0 { collected = true; break }\n\
             sleep_ms(10) }\n\
         print(collected)\n\
         let t = await f\n\
         print(len(t), t == repeat(\"y\", 20000))",
    );
    assert_eq!(out, "0\ntrue\n20000 true\ntrue\n20000 true\n");
}

#[test]
fn nonblocking_future_and_channel_scheduler_primitives() {
    // ready/wait(0)/try_recv poll without blocking; wait/recv_timeout
    // block only up to their deadline; a closed, drained channel
    // throws from recv_timeout like recv, try_recv stays none. The
    // ack channel keeps the interleaving deterministic.
    let out = run(
        "async fn work(n: int, ms: int) -> int { sleep_ms(ms); return n * n }\n\
         let ch = channel[int]()\n\
         let ack = channel[int]()\n\
         print(ch.try_recv(), ch.len())\n\
         let t0 = now_ms()\n\
         print(ch.recv_timeout(30), now_ms() - t0 >= 30)\n\
         let a = work(6, 200)\n\
         let b = work(7, 10)\n\
         print(a.ready(), a.wait(0))\n\
         print(b.wait(2000), b.ready(), a.ready())\n\
         let p = spawn(fn() -> int { ch.send(10); ack.recv(); ch.send(20); ch.close(); return 99 })\n\
         print(ch.recv_timeout(2000), p.ready())\n\
         ack.send(1)\n\
         let rounds = 0\n\
         while !p.ready() && rounds < 1000000 { yield_now(); rounds += 1 }\n\
         print(p.ready(), ch.len())\n\
         print(ch.recv_timeout(1000), ch.try_recv())\n\
         try { print(ch.recv_timeout(10)) } catch (e) { print(\"closed\", e) }\n\
         print(await a, await b, await p)",
    );
    assert_eq!(
        out,
        "none 0\nnone true\nfalse false\ntrue true false\n\
         some(10) false\ntrue 1\nsome(20) none\n\
         closed recv on closed channel\n36 49 99\n"
    );
}

#[test]
fn select_recv_waits_on_several_channels() {
    // Timeout is (-1, none) in tuple slot form, scan order wins
    // when several channels are ready, a producer wakes a blocked
    // select, and every channel closed and drained throws.
    let out = run(
        "let a = channel[int]()\n\
         let b = channel[int]()\n\
         print(select_recv(a, b, 30))\n\
         b.send(20); a.send(10)\n\
         print(select_recv(a, b, 0))\n\
         print(select_recv(a, b, 0))\n\
         let p = spawn(fn() -> int { sleep_ms(40); b.send(99); return 1 })\n\
         let (i, v) = select_recv(a, b, 2000)\n\
         print(i, v, await p)\n\
         a.close(); b.close()\n\
         try { print(select_recv(a, b, 10)) } catch (e) { print(\"closed\", e) }\n\
         let s1 = channel[str]()\n\
         let s2 = channel[str]()\n\
         s2.send(\"hi\")\n\
         print(select_recv(s1, s2, 0))",
    );
    assert_eq!(
        out,
        "(-1, [])\n(0, [10])\n(1, [20])\n1 some(99) 1\n\
         closed recv on closed channel\n(1, [hi])\n"
    );
    // Mismatched element types and a non-channel are checker
    // errors, not runtime surprises.
    let project = Project::new(
        "let a = channel[int]()\nlet b = channel[str]()\n\
         print(select_recv(a, b, 0))",
    );
    let out = execute(&mut project.gw("check"), false);
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("must share one element type"), "{err}");
}

#[test]
fn arena_reset_refuses_while_worker_runs() {
    // Resetting under a running worker freed the blocks it was
    // allocating from and returning into. It now refuses (false,
    // mark stays valid) until no worker thunk is running.
    let out = run(
        "let mark = arena_mark()\n\
         let b = spawn(fn() -> str { sleep_ms(200); return repeat(\"z\", 20000) })\n\
         print(arena_reset(mark))\n\
         let s = await b\n\
         print(len(s), s == repeat(\"z\", 20000))",
    );
    assert_eq!(out, "false\n20000 true\n");
}

#[test]
fn gc_collect_frees_garbage_keeps_live() {
    let out = run(
        "record Node { value: int, next: Node? }\n\
         fn chain(n: int) -> Node {\n\
             let head = Node{value: 0, next: none}\n\
             for i in range(1, n) { head = Node{value: i, next: head} }\n\
             return head }\n\
         let keep = chain(100)\n\
         for round in range(10) { let junk = chain(2000) }\n\
         let freed = gc_collect()\n\
         print(freed > 0, keep.value)",
    );
    assert_eq!(out, "true 99\n");
}

#[test]
fn index_return_coerced_to_optional() {
    // return xs[0] in a str? context: the element cast must use
    // the container element type, not the optional wrapper type.
    let out = run(
        "fn first(xs: [str]) -> str? {\n\
             if len(xs) == 0 { return none }\n\
             return xs[0] }\n\
         fn pick(m: {str: int}) -> int? { return m[\"a\"] }\n\
         print(first([\"a\", \"b\"]), first([]), pick({\"a\": 7}))",
    );
    assert_eq!(out, "some(a) none some(7)\n");
}

#[test]
fn gc_collect_keeps_large_map_keys() {
    // Grouped marking must keep every map key/value reachable and
    // still free unrelated garbage blocks.
    let out = run(
        "let m: {str: int} = {}\n\
         for i in range(50000) { m[\"k\" + str(i)] = i }\n\
         let freed = gc_collect()\n\
         let total = 0\n\
         for i in range(50000) { total += map_get(m, \"k\" + str(i), -1) }\n\
         print(total, len(m))",
    );
    assert_eq!(out, "1249975000 50000\n");
}

#[test]
fn ffi_pointer_varargs_callback_struct() {
    let out = run(
        "record Div { quot: int, rem: int }\n\
         extern fn ldiv(numer: int, denom: int) -> Div\n\
         extern fn qsort(base: ptr, count: int, size: int, cmp: fn(ptr, ptr) -> int)\n\
         let xs = ptr_alloc(24)\n\
         ptr_write_int(xs, 0, 3); ptr_write_int(xs, 8, 1); ptr_write_int(xs, 16, 2)\n\
         qsort(xs, 3, 8, fn(a: ptr, b: ptr) -> int {\n\
             return ptr_read_int(a, 0) - ptr_read_int(b, 0) })\n\
         let d = ldiv(17, 5)\n\
         print(ptr_read_int(xs, 0), ptr_read_int(xs, 8), ptr_read_int(xs, 16), d.quot, d.rem)",
    );
    assert_eq!(out, "1 2 3 3 2\n");
}

#[test]
fn ffi_variadic_record_and_callback_fixed_args() {
    // A variadic extern has no wrapper, so its fixed record and
    // callback arguments must convert at the call site.
    let out = run(
        "record Pair { x: int, y: int }\n\
         record Div { quot: int, rem: int }\n\
         extern fn lldiv(p: Pair, ...args: ptr) -> Div\n\
         extern fn qsort(base: ptr, count: int, size: int, \
         cmp: fn(ptr, ptr) -> int, ...args: ptr)\n\
         let xs = ptr_alloc(24)\n\
         ptr_write_int(xs, 0, 3); ptr_write_int(xs, 8, 1); \
         ptr_write_int(xs, 16, 2)\n\
         qsort(xs, 3, 8, fn(a: ptr, b: ptr) -> int {\n\
             return ptr_read_int(a, 0) - ptr_read_int(b, 0) })\n\
         let d = lldiv(Pair{x: 17, y: 5})\n\
         print(ptr_read_int(xs, 0), ptr_read_int(xs, 8), \
         ptr_read_int(xs, 16), d.quot, d.rem)",
    );
    assert_eq!(out, "1 2 3 3 2\n");
}

#[test]
fn effects_needs_provide_and_move() {
    let out = run(
        "fn stamp() needs clock -> int { return now_ms() }\n\
         fn double(n: int) needs pure -> int { return n * 2 }\n\
         let xs = [1, 2, 3]\n\
         print(sum(move xs), double(21))\n\
         provide clock { print(stamp() > 0) }",
    );
    assert_eq!(out, "6 42\ntrue\n");
}

#[test]
fn strict_effects_flag_driver_commands() {
    // Exact declarations pass strict check and run.
    let ok = "fn stamp() needs clock -> int { return now_ms() }\n\
              fn main() needs io, clock { print(stamp() > 0) }";
    let project = Project::new(ok);
    execute(&mut project.gw("check").arg("--strict-effects"), true);
    let out = execute(&mut project.gw("run").arg("--strict-effects"), true);
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "true\n");
    execute(
        &mut project.gw("build").arg("--strict-effects").arg("-o").arg("prog"),
        true,
    );
    // Missing and unused declarations are rejected only
    // under the flag; the default is unchanged.
    for (source, code) in [
        (
            "fn load(p: str) -> str { return read_file(p) }\n\
             fn main() needs io { print(load(\"x\")) }",
            "E230",
        ),
        (
            "fn f() needs fs, io -> int { print(1) return 1 }\n\
             fn main() needs io, fs { print(f()) }",
            "E233",
        ),
        (
            "fn inner() -> str { return read_file(\"x\") }\n\
             fn outer() needs fs -> str { return inner() }\n\
             fn main() needs io, fs { print(outer()) }",
            "E230",
        ),
    ] {
        let project = Project::new(source);
        execute(&mut project.gw("check"), true);
        let out = execute(
            &mut project.gw("check").arg("--strict-effects"),
            false,
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(code), "{source:?}: {err}");
        let out = execute(
            &mut project.gw("run").arg("--strict-effects"),
            false,
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains(code));
    }
    // test and eval take the flag too, in any position
    // before --, once only; after -- it is a program
    // argument, not the flag.
    let project = Project::new(ok);
    let out = execute(&mut project.gw("test").arg("--strict-effects"), true);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "true\nok example.gw\n"
    );
    let bad = Project::new("fn main() { print(1) }");
    let out = execute(&mut bad.gw("test").arg("--strict-effects"), false);
    assert!(String::from_utf8_lossy(&out.stderr).contains("E230"));
    execute(
        &mut bad.gw("test").args(["--", "--strict-effects"]),
        true,
    );
    execute(
        &mut project
            .gw("run")
            .args(["--strict-effects", "--strict-effects"]),
        false,
    );
    let eval = |args: &[&str]| {
        let mut cmd = Command::new(GW);
        cmd.current_dir(&project.0).arg("eval").args(args);
        cmd
    };
    let out = execute(&mut eval(&["--strict-effects", "1 + 2"]), true);
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "3\n");
    let out = execute(&mut eval(&["print(9)", "--strict-effects"]), false);
    assert!(String::from_utf8_lossy(&out.stderr).contains("E230"));
    execute(&mut eval(&["--strict-effects"]), false);
}

#[test]
fn alias_move_is_rejected() {
    for source in [
        "let a = [1, 2]\nlet b = a\nprint(sum(move a))\nprint(sum(b))",
        "let a = [1, 2]\nlet b = a\nprint(sum(move b))\nprint(sum(a))",
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("check"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("E231"), "{source:?}: {err}");
    }
    // Reassignment breaks the alias.
    let out = run(
        "let a = [1, 2]\nlet b = a\nb = [9]\n\
         print(sum(move a))\nprint(sum(b))",
    );
    assert_eq!(out, "3\n9\n");
}

#[test]
fn ownership_revival_branch_loop_and_borrow_run() {
    let out = run(
        r#"
        fn consume(xs: [int]) -> int { return sum(xs) }
        let data = [1, 2, 3]
        print(sum(borrow data))
        print(consume(move data))
        data = [4, 5]
        let flag = true
        if flag { print(consume(move data)) } else { print(0) }
        data = [6, 7, 8]
        let i = 0
        while i < 2 {
            print(sum(move data))
            data = [i + 10]
            i += 1
        }
        print(sum(data))
        let total = flag ? sum(move data) : sum(move data)
        print(total)
        "#,
    );
    assert_eq!(out, "6\n6\n9\n21\n10\n11\n11\n");
    // The shipped example runs and prints the same story.
    let example = run(include_str!("../examples/ownership.gw"));
    assert_eq!(example, "6\n6\n6\n9\n21\n10\n11\n11\n11\n");
}

#[test]
fn ownership_use_after_move_is_rejected() {
    for (source, code) in [
        // Plain use after move, and compound assignment (reads old).
        ("let xs = [1]\nprint(sum(move xs))\nprint(sum(xs))", "E231"),
        ("let xs = [1]\nprint(sum(move xs))\nxs += [2]", "E231"),
        // Revival reads the moved value on the right-hand side.
        ("let xs = [1]\nprint(sum(move xs))\nxs = xs", "E231"),
        // Moved in every branch: if, match, ternary, and try.
        (
            "let xs = [1]\nlet c = true\nif c { print(sum(move xs)) } else { print(sum(move xs)) }\nprint(sum(xs))",
            "E231",
        ),
        (
            "let xs = [1]\nmatch len(xs) { case 1 { print(sum(move xs)) } else { print(sum(move xs)) } }\nprint(sum(xs))",
            "E231",
        ),
        (
            "let xs = [1]\nlet c = true\nlet y = c ? sum(move xs) : sum(move xs)\nprint(sum(xs))",
            "E231",
        ),
        (
            "let xs = [1]\ntry { print(sum(move xs)); throw \"x\" } catch (e) { print(sum(xs)) }",
            "E231",
        ),
        // Already moved before the branch and revived in only one.
        (
            "let xs = [1]\nlet c = true\nprint(sum(move xs))\nif c { xs = [2] }\nprint(sum(xs))",
            "E231",
        ),
        // Loop moves without revival: plain, conditional, break,
        // continue, for, and comprehension projection.
        (
            "let xs = [1]\nlet i = 0\nwhile i < 2 { print(sum(move xs)); i += 1 }",
            "E231",
        ),
        (
            "let xs = [1]\nlet i = 0\nwhile i < 2 { if i == 0 { print(sum(move xs)) }; i += 1 }",
            "E231",
        ),
        ("let xs = [1]\nwhile true { print(sum(move xs)); break }", "E231"),
        (
            "let xs = [1]\nlet i = 0\nwhile i < 2 { i += 1; print(sum(move xs)); continue }",
            "E231",
        ),
        ("let xs = [1]\nfor n in [1, 2] { print(sum(move xs) + n) }", "E231"),
        ("let xs = [1]\nlet ys = [sum(move xs) for n in [1, 2]]\nprint(ys)", "E231"),
        // Borrow conflicts inside one statement.
        ("let xs = [1]\nprint(sum(borrow xs) + sum(move xs))", "E232"),
        ("let xs = [1]\nxs = borrow xs", "E232"),
        ("let xs = [1]\nprint(sum(move xs))\nprint(sum(borrow xs))", "E231"),
        ("let xs = [1]\nprint(sum(borrow xs[0]))", "E232"),
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("check"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(code), "{source:?}: {err}");
    }
}

#[test]
fn stdlib_math_path_text_time_http() {
    let out = run(
        "import \"std:math\"\nimport \"std:path\"\nimport \"std:text\"\nimport \"std:http\"\n\
         print(math_mean([1.0, 2.0, 3.0, 4.0]), math_is_prime(97), math_factorial(5))\n\
         print(path_join(\"/srv\", \"a.gw\"), path_stem(\"/srv/a.gw\"), path_ext(\"/srv/a.gw\"))\n\
         print(text_slug(\"Hello World!\"), text_title(\"gwejh code\"))\n\
         let server = spawn(fn() -> int { return http_serve(18924, fn(m: str, p: str) -> str { return m + \" \" + p }, 1) })\n\
         sleep_ms(200)\n\
         let r = http_get(\"http://127.0.0.1:18924/hello\", 5000)\n\
         if ok text = r { print(http_status(text), http_body(text)) } else { print(\"failed\") }\n\
         print(await server)",
    );
    assert_eq!(out, "2.5 true 120\n/srv/a.gw a gw\nhello-world Gwejh Code\n200 GET /hello\n1\n");
}

#[test]
fn stdlib_http_router_query_headers() {
    let out = run(
        "import \"std:http\"\n\
         let router = http_router_new()\n\
         print(router.add(\"GET\", \"/hello/:name\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, p[\"name\"] + \"/\" + map_get(q, \"city\", \"?\")) }))\n\
         print(router.add(\"GET\", \"/file/*\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, p[\"wildcard\"]) }))\n\
         print(router.add(\"GET\", \"without-slash\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, \"x\") }))\n\
         let a = router.dispatch(\"GET\", \"/hello/rina%20a?city=bandung+raya&empty\", \"\", \"\")\n\
         print(a.status, a.body)\n\
         let b = router.dispatch(\"POST\", \"/hello/rina\", \"\", \"\")\n\
         print(b.status, b.body)\n\
         let c = router.dispatch(\"GET\", \"/file/a/b.txt\", \"\", \"\")\n\
         print(c.status, c.body)\n\
         let d = router.dispatch(\"GET\", \"/not-found\", \"\", \"\")\n\
         print(d.status)\n\
         print(http_header(\"Host: x\\r\\nX-Trace: abc\\r\\n\\r\\nX-Trace: body\", \"x-trace\"))\n\
         print(len(http_route_match(\"/a/:id\", \"/a/\")))\n\
         let server = spawn(fn() -> int { return router.serve(18926, 2) })\n\
         sleep_ms(200)\n\
         let r = http_get(\"http://127.0.0.1:18926/hello/dewi?city=surabaya\", 5000)\n\
         if ok text = r { print(http_status(text), http_body(text)) } else { print(\"failed\") }\n\
         let big = http_post(\"http://127.0.0.1:18926/hello/dewi\", repeat(\"x\", 1048577), \"text/plain\", 5000)\n\
         if ok text = big { print(http_status(text)) } else { print(big) }\n\
         print(await server)",
    );
    assert_eq!(
        out,
        "true\ntrue\nfalse\n200 rina a/bandung raya\n405 method not allowed\n200 a/b.txt\n404\nabc\n0\n200 dewi/surabaya\n413\n2\n"
    );
}

#[test]
fn tcp_reactor_scheduler_primitives() {
    // The reactor reports only ready fds as [fd, flags] pairs
    // (1 readable, 2 writable, 4 hangup); tcp_recv_nb separates
    // data / EOF / would-block, which a green task must tell apart.
    let source = r#"
        let listener = tcp_listen(0)
        let port = tcp_port(listener)
        let reactor = tcp_reactor_new()
        print(reactor > 0)
        print(tcp_reactor_add(reactor, listener, false))
        print(tcp_reactor_add(reactor, listener, false))
        print(tcp_reactor_wait(reactor, 50))
        let a = tcp_connect_timeout("127.0.0.1", port, 2000)
        let ready = tcp_reactor_wait(reactor, 2000)
        print(len(ready), ready[0] == listener, ready[1])
        let sa = tcp_accept(listener)
        tcp_set_nonblocking(sa, true)
        print(tcp_reactor_add(reactor, sa, false))
        print(len(tcp_recv_nb(sa, 64)))
        print(tcp_send(a, bytes("ping")))
        let ready2 = tcp_reactor_wait(reactor, 2000)
        print(len(ready2), ready2[0] == sa, ready2[1])
        let got = tcp_recv_nb(sa, 64)
        print(len(got), str(got[0]))
        print(tcp_reactor_mod(reactor, sa, true))
        let ready3 = tcp_reactor_wait(reactor, 2000)
        print(len(ready3), ready3[0] == sa, ready3[1] % 2, (ready3[1] / 2) % 2)
        print(tcp_reactor_mod(reactor, sa, false))
        tcp_close(a)
        let ready4 = tcp_reactor_wait(reactor, 2000)
        print(len(ready4), ready4[0] == sa, ready4[1] >= 4)
        let eof = tcp_recv_nb(sa, 64)
        print(len(eof), len(eof[0]))
        print(tcp_reactor_del(reactor, sa))
        print(tcp_reactor_del(reactor, sa))
        print(tcp_reactor_wait(999999, 0))
        print(tcp_reactor_add(999999, sa, false))
        tcp_reactor_close(reactor)
        tcp_reactor_close(reactor)
        print("done")
    "#;
    assert_eq!(
        run(source),
        "true\ntrue\nfalse\n[]\n2 true 1\ntrue\n0\n4\n2 true 1\n1 ping\ntrue\n2 true 0 1\ntrue\n2 true true\n1 0\ntrue\nfalse\n[]\nfalse\ndone\n"
    );
}

#[test]
fn http_scheduler_slow_clients_do_not_block_each_other() {
    // 50 clients send a partial head and hold; a sequential
    // server would sit in the first client's read while the
    // rest time out in the backlog. The cooperative scheduler
    // accepts and parks every task, then answers all of them.
    let out = run(
        "import \"std:http\"\n\
         let router = http_router_new()\n\
         router.add(\"GET\", \"/x\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, \"ok\") })\n\
         let server = spawn(fn() -> int { return router.serve(18931, 50) })\n\
         sleep_ms(200)\n\
         let fds: [int] = []\n\
         for i in range(50) {\n\
             let fd = tcp_connect_timeout(\"127.0.0.1\", 18931, 5000)\n\
             tcp_send(fd, bytes(\"GET /x HTTP/1.1\\r\\nHost: t\\r\\n\"))\n\
             fds = append(fds, fd)\n\
         }\n\
         sleep_ms(300)\n\
         let answered = 0\n\
         for fd in fds {\n\
             tcp_send(fd, bytes(\"\\r\\n\"))\n\
             let data = str(tcp_recv_timeout(fd, 4096, 5000))\n\
             if contains(data, \"200\") && contains(data, \"ok\") { answered += 1 }\n\
             tcp_close(fd)\n\
         }\n\
         print(answered)\n\
         print(await server)",
    );
    assert_eq!(out, "50\n50\n");
}

#[test]
fn ws_serve_echoes_and_client_frames_survive() {
    // Server and client in one program: a 200-byte message
    // exercises the 126 length tier and masked payload bytes
    // above 127 in both directions.
    let out = run(
        "import \"std:ws\"\n\
         let server = spawn(fn() -> int { return ws_serve(18932, fn(text: str) -> str { return \"echo:\" + text }, 2) })\n\
         sleep_ms(200)\n\
         let opened = ws_connect(\"127.0.0.1\", 18932, \"/\")\n\
         if ok client = opened {\n\
             print(client.send_text(\"hello\"))\n\
             print(client.recv_text(5000))\n\
             print(client.send_text(repeat(\"x\", 200)))\n\
             print(len(client.recv_text(5000)))\n\
             client.close()\n\
         } else { print(\"failed\") }\n\
         print(await server)\n\
         print(ws_serve(-1, fn(text: str) -> str { return text }, 1))",
    );
    assert_eq!(out, "true\necho:hello\ntrue\n205\n2\n-1\n");
}

#[test]
fn stdlib_sql_params_and_transaction() {
    let out = run(
        "import \"std:sql\"\n\
         let opened = sql_open(\"uji.db\")\n\
         if ok db = opened {\n\
             print(db.exec(\"CREATE TABLE item (id INTEGER PRIMARY KEY, name TEXT, stock INTEGER)\"))\n\
             print(db.tx(fn(tx: SqlDb) -> bool {\n\
                 if !tx.exec_params(\"INSERT INTO item (name, stock) VALUES (?, ?)\", [\"coffee'; DROP TABLE item; --\", \"12\"]) { return false }\n\
                 return tx.exec_params(\"INSERT INTO item (name, stock) VALUES (?, ?)\", [\"tea\", \"3\"])\n\
             }), db.last_insert_id())\n\
             print(db.tx(fn(tx: SqlDb) -> bool {\n\
                 tx.exec_params(\"INSERT INTO item (name, stock) VALUES (?, ?)\", [\"cancelled\", \"1\"])\n\
                 return false\n\
             }))\n\
             print(db.query_params(\"SELECT name, stock FROM item WHERE stock > ? ORDER BY id\", [\"2\"]))\n\
             print(db.exec_params(\"INSERT INTO item (name) VALUES (?, ?)\", [\"wrong\"]))\n\
             print(db.query_params(\"SELECT name FROM item WHERE name = ?\", [\"not-found\"]))\n\
             db.close()\n\
         } else { print(\"failed\") }",
    );
    assert_eq!(
        out,
        "true\ntrue 2\nfalse\n[[coffee'; DROP TABLE item; --, 12], [tea, 3]]\nfalse\n[]\n"
    );
}

#[test]
fn https_sql_missing_library_is_clear_err_not_exit() {
    // libssl/libsqlite3 are dlopened at the first call, never
    // linked: with GW_LIBSSL/GW_LIBSQLITE3 naming a library
    // that does not exist, the program still builds, starts,
    // and answers the clear unavailable err forms (the Wasm
    // stub answers the same shape), instead of failing to
    // link, failing to start, or exiting from the shim.
    let project = Project::new(
        "import \"std:https\"\n\
         import \"std:sql\"\n\
         print(https_get(\"https://example.com/\", 1000, 1000))\n\
         print(sql_open(\":memory:\"))\n\
         print(\"alive\")",
    );
    let out = execute(
        project
            .gw("run")
            .env("GW_LIBSSL", "/nonexistent/libssl.so")
            .env("GW_LIBSQLITE3", "/nonexistent/libsqlite3.so"),
        true,
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "err(https unavailable: libssl not found (install OpenSSL or set GW_LIBSSL to a bundled libssl))\n\
         err(sql unavailable: libsqlite3 not found (install SQLite or set GW_LIBSQLITE3 to a bundled libsqlite3))\n\
         alive\n"
    );
}

#[test]
fn stdlib_ui_uuid_base32_jsonpath() {
    let out = run(
        "import \"std:ui\"\nimport \"std:uuid\"\nimport \"std:base32\"\nimport \"std:jsonpath\"\n\
         print(ui_table([\"Name\", \"Stock\"], [[\"coffee\", \"12\"], [\"jasmine tea\"]]))\n\
         print(ui_select_render(\"Menu\", [\"Cashier\", \"Stock\"], 1))\n\
         print(ui_progress(15, 10, 10), ui_progress(-1, 10, 5), ui_spinner(5))\n\
         let id = uuid_new()\n\
         print(uuid_valid(id), substr(id, 14, 15), uuid_valid(uuid_nil()), uuid_valid(\"not-uuid\"))\n\
         print(base32_encode(bytes(\"f\")), base32_encode(bytes(\"fo\")), base32_encode(bytes(\"foo\")), base32_encode(bytes(\"foob\")), base32_encode(bytes(\"fooba\")), base32_encode(bytes(\"foobar\")))\n\
         let decoded = base32_decode(\"MZXW6YTBOI======\")\n\
         print(len(decoded) == 1 ? str(decoded[0]) : \"failed\", len(base32_decode(\"mzxw6===\")), len(base32_decode(\"MY=====\")), len(base32_decode(\"MY======MY======\")))\n\
         let doc = \"{\\\"shop\\\":{\\\"name\\\":\\\"Gwejh\\\",\\\"stock\\\":[3,7],\\\"average price\\\":12.5,\\\"open\\\":true}}\"\n\
         print(jsonpath_str(doc, \"$.shop.name\", \"?\"), jsonpath_int(doc, \"$.shop.stock[1]\", -1), jsonpath_float(doc, \"$.shop[\\\"average price\\\"]\", 0.0), jsonpath_bool(doc, \"$.shop.open\", false))\n\
         print(jsonpath_exists(doc, \"$.shop.address\"), jsonpath_str(doc, \"$.shop..name\", \"backup\"), jsonpath_int(doc, \"not-a-path\", -9))",
    );
    assert_eq!(
        out,
        "| Name        | Stock |\n|-------------|-------|\n| coffee      | 12    |\n| jasmine tea |       |\n\
         Menu\n  1. Cashier\n> 2. Stock\n[##########] 100% [-----] 0% /\n\
         true 4 true false\nMY====== MZXQ==== MZXW6=== MZXW6YQ= MZXW6YTB MZXW6YTBOI======\n\
         foobar 0 0 0\nGwejh 7 12.5 true\nfalse backup -9\n"
    );
    // ui_choose / ui_confirm read stdin.
    use std::io::Write;
    let project = Project::new(
        "import \"std:ui\"\nprint(ui_choose(\"Menu\", [\"Cashier\", \"Stock\"]))\nprint(ui_confirm(\"Continue?\"))\nprint(ui_choose(\"Menu\", [\"Cashier\"]))",
    );
    let mut child = project
        .gw("run")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"2\nyes\n9\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("Choose 1-2: 1\n"), "{text}");
    assert!(text.contains("[y/n] true\n"), "{text}");
    assert!(text.ends_with("Choose 1-1: -1\n"), "{text}");
}

#[test]
fn stdlib_validate_money_geo() {
    let project = Project::new(
        "import \"std:validate\"\nimport \"std:money\"\nimport \"std:geo\"\n\
         print(valid_email(\"rina@example.co.id\"), valid_email(\"rina@@x\"))\n\
         print(valid_url(\"https://example.com/a\"), valid_ipv4(\"999.1.1.1\"))\n\
         print(phone_id_normalize(\"0812-3456-7890\"))\n\
         print(format_idr(1234567), parse_idr(\"Rp1.234.567\"))\n\
         print(money_split(100000, 3), money_percent(150000, 11))\n\
         print(int(geo_distance_km(-6.2, 106.816666, -6.916667, 107.6)))",
    );
    let out = execute(&mut project.gw("run"), true);
    let text = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "true false",
        "ok(+6281234567890)",
        "Rp1.234.567 ok(1234567)",
        "[33334, 33333, 33333] 16500",
        "117",
    ] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
    // Unknown std module names list the new modules too.
    let bad = Project::new("import \"std:nope\"\nprint(1)");
    let out = execute(&mut bad.gw("check"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("std:validate"), "{err}");
}

#[test]
fn stdlib_semver_units() {
    let project = Project::new(
        "import \"std:semver\"\nimport \"std:units\"\n\
         print(semver_valid(\"1.5.8\"), semver_valid(\"01.2.3\"))\n\
         if ok v = semver_parse(\"v1.5.8+build.42\") { print(semver_format(v)) }\n\
         print(semver_compare(\"2.0.0\", \"2.0.0-rc.1\"))\n\
         print(semver_compare(\"1.0.0-beta.2\", \"1.0.0-beta.11\"))\n\
         print(semver_parse(\"not a version\"))\n\
         print(format_bytes(1536), format_bytes(1048575))\n\
         print(parse_bytes(\"1.5 KB\"), parse_bytes(\"xyz\"))\n\
         print(format_duration_ms(3661001))\n\
         print(parse_duration_ms(\"1h 30m\"), parse_duration_ms(\"1h 30\"))",
    );
    let out = execute(&mut project.gw("run"), true);
    let text = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "true false",
        "1.5.8",
        "ok(1)",
        "ok(-1)",
        "err(not a semantic version: not a version)",
        "1.5 KB 1 MB",
        "ok(1536) err(not a byte size: xyz)",
        "1h 1m 1s 1ms",
        "ok(5400000) err(not a duration: 1h 30)",
    ] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
    // Unknown std module names list the new modules too.
    let bad = Project::new("import \"std:nope\"\nprint(1)");
    let out = execute(&mut bad.gw("check"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("std:semver") && err.contains("std:units"), "{err}");
}

#[test]
fn wasm_strings_concat_len_eq() {
    let project = Project::new(
        "fn greet(name: str) -> str { return \"hello \" + name }\n\
         let message = greet(\"world\")\nprint(message)\nprint(len(message))\nprint(message == \"hello world\")",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    assert!(wat.contains("$print_str"), "{wat}");
    assert!(wat.contains("$str_concat"), "{wat}");
    assert!(wat.contains("(data (i32.const"), "{wat}");
    assert!(wat.contains("(memory (export \"memory\")"), "{wat}");
}

#[test]
fn wasm_int_arrays() {
    let project = Project::new(
        "let number = [10, 20, 30]\nprint(len(number))\nprint(number[1])\nprint(sum(number))\n\
         let total = 0\nfor x in number { total += x }\nprint(total)",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    assert!(wat.contains("$arr_alloc"), "{wat}");
    assert!(wat.contains("$arr_sum"), "{wat}");
}

#[test]
fn wasm_str_arrays() {
    let project = Project::new(
        "fn make() -> [str] { return [\"coffee\", \"tea\"] }\n\
         fn join(xs: [str], separator: str) -> str { let out = \"\"\n\
         for x in xs { if len(out) > 0 { out += separator }\nout += x }\nreturn out }\n\
         let drinks = make()\nprint(len(drinks))\nprint(drinks[1])\n\
         for i, name in drinks { print(i)\nprint(name) }\n\
         print(join(drinks, \"-\"))\nprint(join([], \"+\"))\n\
         let empty: [str] = []\nprint(len(empty))",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in ["$arr_alloc", "(param $xs i32)", "(result i32)"] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // Mixed and unsupported element types, and a non-int index,
    // are named errors, never invalid WAT.
    for (source, needle) in [
        ("let xs = [\"a\", 1]\nprint(xs[0])", "mixes str and int"),
        ("let xs = [(1, 2)]\nprint(len(xs))", "tuple"),
        ("let xs = [\"a\"]\nprint(xs[\"a\"])", "array index must be int"),
    ] {
        let bad = Project::new(source);
        let out = execute(&mut bad.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
}

#[test]
fn wasm_float_record_map() {
    let project = Project::new(
        "record Product { name: str, price: float, stock: int = 0, active: bool, \
         fn value() -> float = self.price * float(self.stock) }\n\
         fn make(name: str) -> Product { return Product{name: name, price: 12.5, stock: 4, active: true} }\n\
         let p = make(\"coffee\")\nprint(p.value())\nprint(-1.5 * 2.0 + 0.25)\n\
         print(7.5 % 2.0)\nprint(int(9.75))\nprint(float(3) / 2.0)\n\
         let stock = {\"apple\": 10}\nstock[\"apple\"] += 5\nstock[\"mango\"] = 7\n\
         print(len(stock))\nprint(stock[\"mango\"])\nprint(map_has(stock, \"apple\"))",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "$f64_to_str",
        "f64.mul",
        "f64.convert_i64_s",
        "i64.trunc_f64_s",
        "call $Product.value",
        "call $map_set",
        "call $map_get",
        "call $map_len",
    ] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
}

#[test]
fn wasm_results() {
    let project = Project::new(
        "fn divide(a: int, b: int) -> int! { if b == 0 { return err(\"divide zero\") } return ok(a / b) }\n\
         fn add(r: int!) -> int! { let n = try r\nreturn ok(n + 1) }\n\
         let good = divide(20, 4)\nprint(good)\nprint(divide(1, 0))\n\
         if ok n = good { print(n) } else { print(\"failed\") }\n\
         print(is_none(divide(1, 0)))\nprint(unwrap_or(divide(1, 0), -1))\n\
         print(add(good))\nprint(add(divide(1, 0)))\n\
         print(str(good == divide(20, 4)))",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in ["i32.const 16", "call ", "i32.load", "i32.store"] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // ok/err without a result type context is a named error.
    let bad = Project::new("let x = ok(1)\nprint(x)");
    let out = execute(&mut bad.gw("wasm"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("result type context"), "{err}");
}

#[test]
fn stdlib_cache_ratelimit_diff() {
    let out = run(
        "import \"std:cache\"\nimport \"std:ratelimit\"\n\
         import \"std:diff\"\n\
         let c = cache_new(2, 1000)\n\
         c.set(\"a\", \"one\", 0)\nc.set(\"b\", \"two\", 0)\n\
         print(c.get(\"a\", 10))\nc.set(\"c\", \"three\", 20)\n\
         print(is_none(c.get(\"b\", 30)))\n\
         print(is_none(c.get(\"a\", 2000)))\n\
         let limit = ratelimit_new(2.0, 1.0)\n\
         print(limit.allow(\"rina\", 0), limit.allow(\"rina\", 0), \
         limit.allow(\"rina\", 0), limit.allow(\"rina\", 1000))\n\
         for line in diff_lines(\"one\\ntwo\", \"one\\nTWO\") \
         { print(line) }",
    );
    for needle in ["some(one)", "true\ntrue", "true true false true",
                   "  one", "- two", "+ TWO"] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
}

#[test]
fn stdlib_heap_bloom_trie() {
    let out = run(
        "import \"std:heap\"\nimport \"std:bloom\"\n\
         import \"std:trie\"\n\
         let h = heap_new()\n\
         h.push(\"deploy\", 2)\nh.push(\"backup\", 1)\n\
         h.push(\"report\", 2)\nh.push(\"alert\", 0)\n\
         print(h.peek(), h.peek_priority(), h.size())\n\
         while !h.empty() { print(h.pop()) }\n\
         print(h.empty(), is_none(h.pop()))\n\
         let b = bloom_new(1024, 7)\n\
         b.add(\"coffee\")\nb.add(\"tea\")\n\
         print(b.has(\"coffee\"), b.has(\"milk\"), b.count())\n\
         b.clear()\nprint(b.has(\"coffee\"), b.count())\n\
         let t = trie_new()\n\
         print(t.add(\"menu\"), t.add(\"mention\"), \
         t.add(\"message\"), t.add(\"menu\"))\n\
         print(t.size(), t.has(\"message\"), t.has(\"mess\"), \
         t.has_prefix(\"men\"))\n\
         print(t.complete(\"me\", 0))\n\
         print(t.del(\"menu\"), t.has(\"menu\"), t.size())",
    );
    for needle in ["some(alert) some(0) 4", "some(alert)",
                   "some(backup)", "some(deploy)", "some(report)",
                   "true true", "true false 2", "false 0",
                   "true true true false", "3 true false true",
                   "[mention, menu, message]", "true false 2"] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
    // Order matters: equal priorities pop in insertion order.
    let deploy = out.find("some(deploy)").unwrap();
    let report = out.find("some(report)").unwrap();
    assert!(deploy < report, "stable tie order: {out}");
}

#[test]
fn wasm_float_bool_arrays() {
    let project = Project::new(
        "let score = [0.5, 1.25, 2.5]\nprint(sum(score))\n\
         print(score[1])\nlet flags = [true, false]\n\
         print(str(flags[0]))\nfor x in score { print(x) }",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in ["f64.store", "f64.load", "call $arr_sum_f64"] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // Native optional/result array literals must not panic.
    assert_eq!(
        run("let xs: [int]? = [1, 2]\nprint(xs)\n\
             let ys: [str]! = ok([\"a\"])\nprint(ys)"),
        "some([1, 2])\nok([a])\n"
    );
}

#[test]
fn wasm_unsupported_constructs_error_by_name() {
    for (source, needle) in [
        (
            "record P { x: int }\nlet a = P{x: 1}\nprint(a == P{x: 1})",
            "structural equality",
        ),
        (
            "let m: {str: (int, int)} = {}\nprint(m)",
            "{str:(int, int)}",
        ),
        ("import \"std:http\"\nprint(1)", "import"),
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
}

#[test]
fn wasm_float_map_print_str() {
    // Float and {str: int} map print/str, also inside arrays,
    // optionals, results, and records; examples/wasm9.gw is
    // the byte-identical native/Wasm run. Floats format
    // in-module (no env.print_f64 import), exactly as the
    // native %.15g runtime formatting.
    let source = "record Product { name: str, price: float, \
         stock: {str: int}, score: [float] = [1.5, 2.0], \
         backup: float? = none }\n\
         print(1.5)\nprint(2.0)\nprint(0.1 + 0.2)\n\
         print(1.0e15)\nprint(0.00001)\nprint(1.0 / 0.0)\n\
         print(0.0 / 0.0)\nprint(str(1.5) + \"!\")\n\
         let stock = {\"a\": 1, \"b\": 2}\nprint(stock)\n\
         stock[\"a\"] = 9\nstock[\"c\"] = 3\nprint(stock)\n\
         print(str(map_del(stock, \"a\")))\nstock[\"a\"] = 7\n\
         print(str(stock))\nlet empty: {str: int} = {}\n\
         print(empty)\nprint([1.5, 2.0, 0.1 + 0.2])\n\
         print([[1.5], []])\nprint([stock, empty])\n\
         let maybe: float? = 1.5\nprint(maybe)\n\
         let list: [float?] = [1.5, none]\nprint(list)\n\
         let maybe_map: {str: int}? = stock\nprint(maybe_map)\n\
         let result: float! = ok(2.0)\nprint(result)\n\
         print([result, err(\"failed\")])\n\
         let map_result: {str: int}! = ok(stock)\nprint(map_result)\n\
         let p = Product{name: \"coffee\", price: 2.0, stock: stock, \
         backup: 0.5}\nprint(p)\nprint([p])";
    let project = Project::new(source);
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "call $f64_to_str",
        "call $big_mul_small",
        "call $i64_to_str",
        "call $str_concat",
    ] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    assert!(!wat.contains("print_f64"), "{wat}");
    // The native output the Wasm print/str code reproduces.
    assert_eq!(
        run(source),
        "1.5\n2.0\n0.3\n1e+15\n1e-05\ninf\nnan\n1.5!\n\
         {a: 1, b: 2}\n{a: 9, b: 2, c: 3}\ntrue\n\
         {b: 2, c: 3, a: 7}\n{}\n[1.5, 2.0, 0.3]\n\
         [[1.5], []]\n[{b: 2, c: 3, a: 7}, {}]\n\
         some(1.5)\n[[1.5], []]\nsome({b: 2, c: 3, a: 7})\n\
         ok(2.0)\n[[2.0], [failed, failed]]\n\
         ok({b: 2, c: 3, a: 7})\n\
         Product{name: coffee, price: 2.0, \
         stock: {b: 2, c: 3, a: 7}, score: [1.5, 2.0], \
         backup: [0.5]}\n\
         [Product{name: coffee, price: 2.0, \
         stock: {b: 2, c: 3, a: 7}, score: [1.5, 2.0], \
         backup: [0.5]}]\n"
    );
}

#[test]
fn wasm_nested_optional_result_arrays() {
    // Nested arrays, [int?]/[int!], a record holding them, and
    // optionals/results holding arrays or a record all emit WAT;
    // examples/wasm8.gw is the byte-identical native/Wasm run.
    let project = Project::new(
        "enum Status { Pending, Done }\n\
         record Product { name: str, stock: int = 0 }\n\
         record Warehouse { primary: Product?, backup: Product!, \
         shelf: [[int]] = [[1, 2], []], score: [int?] = [none, 4], \
         result: [int!] }\n\
         fn total(xs: [[int]] = [[10], [20, 30]]) -> int { let t = 0\n\
         for row in xs { t += sum(row) }\nreturn t }\n\
         let matrix = [[1, 2], [3], []]\nprint(matrix)\n\
         print(total())\nprint(total(matrix))\n\
         print(append(matrix, [4])[3][0])\n\
         let maybe: [int?] = [1, none, 3]\nprint(maybe)\n\
         print(maybe[1] ?? -1)\nprint(append(maybe, none)[3] ?? -1)\n\
         print(append(maybe, 7)[3] ?? -1)\n\
         let result: [int!] = [ok(10), err(\"failed\")]\nprint(result)\n\
         print(append(result, err(\"again\"))[2])\n\
         let direct = [ok(1), err(\"x\")]\nprint(direct[1])\n\
         let status: [Status?] = [Status.Done, none]\nprint(status)\n\
         let g = Warehouse{primary: Product{name: \"coffee\", stock: 4}, \
         backup: ok(Product{name: \"tea\"}), result: [ok(5)]}\n\
         print(g.primary?.name ?? \"-\")\nprint(g.shelf[0][1])\n\
         print(g.score[1] ?? -1)\nprint(g.result[0])\n\
         let shelf: [[int]]? = [[5, 6], [7]]\nprint(shelf)\n\
         if let rows = shelf { print(rows[1][0]) }\n\
         let score: [int?]? = [1, none]\nprint(score)\n\
         let shelf_result: [[int]]! = ok([[8]])\nprint(shelf_result)\n\
         let score_result: [int!]! = ok([ok(3), err(\"e\")])\n\
         print(score_result)\n\
         let product: Product? = Product{name: \"milk\", stock: 3}\n\
         print(product)\n\
         let product_result: Product! = ok(Product{name: \"sugar\"})\n\
         print(product_result)\n\
         let list: [Product?] = [Product{name: \"coffee\"}, none]\n\
         print(list)\n\
         let same: [int?] = [1, none, 3]\n\
         print(str(maybe == same))\n\
         print(str(matrix == [[1, 2], [3], []]))",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in ["$arr_alloc", "$arr_append", "$str_concat", "(param $xs i32)"] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // The same program natively, for the container formatting
    // the Wasm print/str code reproduces.
    let out = execute(&mut project.gw("run"), true);
    let text = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "[[1, 2], [3], []]",
        "[[1], [], [3]]",
        "[[10], [failed, failed]]",
        "[[1], []]",
        "some([[5, 6], [7]])",
        "some([[1], []])",
        "ok([[8]])",
        "ok([[3], [e, e]])",
        "some(Product{name: milk, stock: 3})",
        "ok(Product{name: sugar, stock: 0})",
        "[[Product{name: coffee, stock: 0}], []]",
    ] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
    // A self-containing record print, slices, spread,
    // comprehensions, and map values other than
    // int/float/bool/str still error by name. (Containers
    // holding a float or a map
    // print exactly as natively; see the next test.)
    for (source, needle) in [
        (
            "record Node { v: int, kids: [Node] = [] }\n\
             print(Node{v: 1})",
            "print of Node",
        ),
        ("let xs = [[1], [2]]\nprint(len(xs[1:]))", "slice"),
        ("let xs = [[1]]\nprint(len([...xs, [2]]))", "spread"),
        ("print(len([ [x] for x in [1, 2] ]))", "comprehension"),
        (
            "let m: {str: (int, int)} = {}\nprint(m)",
            "{str:(int, int)}",
        ),
        ("let xs = [\"a\", 1]\nprint(xs[0])", "mixes str and int"),
        (
            "let xs: [[int]] = [[1], [\"a\"]]\nprint(xs[0][0])",
            "mixes int and str",
        ),
    ] {
        let bad = Project::new(source);
        let out = execute(&mut bad.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
}

#[test]
fn stdlib_hash_and_color() {
    let out = run(
        "import \"std:hash\"\nimport \"std:color\"\n\
         print(hash_fnv1a(\"\"), hash_hex(\"\"))\n\
         print(hash_fnv1a(\"a\"), hash_hex(\"a\"), hash_djb2(\"a\"))\n\
         print(hash_hex(\"hello\"), hash_bucket(\"hello\", 16), \
         hash_bucket(\"hello\", 0))\n\
         print(color_hex(255, 128, 0), color_hex(300, -1, 16))\n\
         print(color_parse(\"#ff8000\"), color_parse(\"f80\"), \
         color_parse(\"#xyz\"))\n\
         print(color_mix(\"#000000\", \"#ffffff\", 0.5), \
         color_mix(\"nope\", \"#ffffff\", 0.5) == \"\")\n\
         print(color_brightness(255, 255, 255) > 0.99, \
         color_brightness(0, 0, 0) < 0.01)\n\
         print(color_text_on(\"#ffffff\"), color_text_on(\"#111111\"), \
         color_text_on(\"nope\") == \"\")",
    );
    for needle in [
        "2166136261 811c9dc5",
        "3826002220 e40c292c 177670",
        "4f9f2cab 11 0",
        "#ff8000 #ff0010",
        "[255, 128, 0] [255, 136, 0] []",
        "#808080 true",
        "true true",
        "#000000 #ffffff true",
    ] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
}

#[test]
fn stdlib_fuzzy_and_glob() {
    let out = run(
        "import \"std:fuzzy\"\nimport \"std:glob\"\n\
         print(fuzzy_distance(\"kitten\", \"sitting\"), \
         fuzzy_distance(\"coffee\", \"coffee\"), fuzzy_distance(\"\", \"tea\"))\n\
         print(fuzzy_similarity(\"coffee\", \"coffee\"), \
         fuzzy_similarity(\"\", \"\"), fuzzy_similarity(\"abc\", \"xyz\"))\n\
         let menu = [\"coffee\", \"tea\", \"milk\", \"sugar\", \"coffer\"]\n\
         print(fuzzy_closest(\"coffx\", menu), fuzzy_closest(\"coffx\", []))\n\
         print(fuzzy_matches(\"coffx\", menu, 2))\n\
         print(fuzzy_matches(\"coffx\", menu, 0), \
         fuzzy_matches(\"coffx\", menu, -1))\n\
         print(glob_match(\"*.gw\", \"main.gw\"), glob_match(\"*.gw\", \"main.rs\"))\n\
         print(glob_match(\"coff?e\", \"coffee\"), glob_match(\"coff?e\", \"coff\"))\n\
         print(glob_match(\"[a-z]*.txt\", \"notes.txt\"), \
         glob_match(\"[!a-z]*\", \"9lives\"), glob_match(\"[0-9][0-9]\", \"42\"))\n\
         print(glob_match(\"a\\\\*b\", \"a*b\"), glob_match(\"a\\\\*b\", \"axb\"))\n\
         print(glob_match(\"*\", \"\"), glob_match(\"\", \"\"), glob_match(\"[\", \"[\"))\n\
         print(glob_filter(\"*.gw\", [\"main.gw\", \"lib.rs\", \"check.gw\"]))\n\
         print(glob_any([\"*.md\", \"*.txt\"], \"README.md\"), \
         glob_any([\"*.md\", \"*.txt\"], \"main.gw\"))\n\
         print(glob_escape(\"a*b?[x]\"), \
         glob_match(glob_escape(\"a*b?[x]\"), \"a*b?[x]\"))",
    );
    for needle in [
        "3 0 3",
        "1.0 1.0 0.0",
        "some(coffee) none",
        "[coffee, coffer]",
        "[] []",
        "true false",
        "true true true",
        "[main.gw, check.gw]",
        "a\\*b\\?\\[x\\] true",
    ] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
    // Unknown std module names list the new modules too.
    let bad = Project::new("import \"std:nope\"\nprint(1)");
    let out = execute(&mut bad.gw("check"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("std:fuzzy") && err.contains("std:glob"), "{err}");
}

#[test]
fn wasm_float_value_map() {
    // {str: float} maps: literal, index, assignment (plain and
    // compound), map_get/map_has/map_del/map_clear, map_values,
    // map_merge, `in`, for over keys, and print/str also inside
    // arrays, optionals, results, and records;
    // examples/wasm10.gw is the byte-identical native/Wasm run.
    // A float value crosses the i64 map slot as its bit pattern.
    let source = "record Score { name: str, value: {str: float}, \
         backup: {str: float} = {\"initial\": 0.5}, \
         fn get(key: str) -> float = \
         map_get(self.value, key, -1.0) }\n\
         fn make() -> {str: float} { return {\"x\": 1.5, \"y\": 2.0} }\n\
         fn total(value: {str: float}) -> float { let acc = 0.0\n\
         for key in value { acc += value[key] }\nreturn acc }\n\
         let value = {\"a\": 1.5, \"b\": 2.0}\nprint(value)\n\
         print(str(value) + \"!\")\nprint(value[\"a\"] + value[\"b\"])\n\
         value[\"a\"] = 9.25\nvalue[\"c\"] = 0.1 + 0.2\nprint(value)\n\
         value[\"a\"] += 0.75\nprint(value[\"a\"])\n\
         print(map_get(value, \"b\", 99.0))\n\
         print(map_get(value, \"z\", 99.0))\n\
         print(str(map_has(value, \"c\")) + \" \" + \
         str(\"c\" in value) + \" \" + str(\"z\" in value))\n\
         print(str(map_del(value, \"a\")))\nprint(value)\n\
         value[\"a\"] = 7.5\nprint(value)\nprint(len(value))\n\
         print(map_values(value))\nprint(sum(map_values(value)))\n\
         print(map_merge({\"a\": 1.5, \"b\": 2.0}, \
         {\"b\": 9.5, \"c\": 3.5}))\nprint(total(value))\n\
         for key in value { print(key + \"=\" + \
         str(value[key])) }\n\
         let empty: {str: float} = {}\nprint(empty)\n\
         print(len(empty))\nprint(make())\nprint(total(empty))\n\
         print([value, empty])\nprint(append([empty], value))\n\
         let maybe: {str: float}? = value\nprint(maybe)\n\
         let empty_maybe: {str: float}? = none\n\
         print(empty_maybe)\n\
         let list: [{str: float}?] = [value, none]\nprint(list)\n\
         let result: {str: float}! = ok(value)\nprint(result)\n\
         let failed: {str: float}! = err(\"empty\")\nprint(failed)\n\
         let s = Score{name: \"coffee\", value: value}\nprint(s)\n\
         print(s.get(\"b\"))\nprint(s.get(\"z\"))\nprint([s])\n\
         s.value[\"new\"] = 4.5\nprint(s.value)\nprint(s.backup)\n\
         map_clear(s.backup)\nprint(s.backup)";
    let project = Project::new(source);
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "call $map_set",
        "call $map_get",
        "call $map_get_or",
        "call $map_values",
        "call $map_merge",
        "i64.reinterpret_f64",
        "f64.reinterpret_i64",
        "call $f64_to_str",
    ] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // The native output the Wasm code reproduces.
    assert_eq!(
        run(source),
        "{a: 1.5, b: 2.0}\n{a: 1.5, b: 2.0}!\n3.5\n\
         {a: 9.25, b: 2.0, c: 0.3}\n10.0\n2.0\n99.0\n\
         true true false\ntrue\n{b: 2.0, c: 0.3}\n\
         {b: 2.0, c: 0.3, a: 7.5}\n3\n[2.0, 0.3, 7.5]\n9.8\n\
         {a: 1.5, b: 9.5, c: 3.5}\n9.8\nb=2.0\nc=0.3\na=7.5\n\
         {}\n0\n{x: 1.5, y: 2.0}\n0.0\n\
         [{b: 2.0, c: 0.3, a: 7.5}, {}]\n\
         [{}, {b: 2.0, c: 0.3, a: 7.5}]\n\
         some({b: 2.0, c: 0.3, a: 7.5})\nnone\n\
         [[{b: 2.0, c: 0.3, a: 7.5}], []]\n\
         ok({b: 2.0, c: 0.3, a: 7.5})\nerr(empty)\n\
         Score{name: coffee, value: {b: 2.0, c: 0.3, a: 7.5}, \
         backup: {initial: 0.5}}\n2.0\n-1.0\n\
         [Score{name: coffee, value: {b: 2.0, c: 0.3, a: 7.5}, \
         backup: {initial: 0.5}}]\n\
         {b: 2.0, c: 0.3, a: 7.5, new: 4.5}\n{initial: 0.5}\n{}\n"
    );
    // Mixed and unsupported map values still error by name.
    for (source, needle) in [
        ("let m = {\"a\": 1.5, \"b\": 2}\nprint(m)", "mixes float and int"),
        (
            "let m: {str: (int, int)} = {}\nprint(m)",
            "{str:(int, int)}",
        ),
    ] {
        let bad = Project::new(source);
        let out = execute(&mut bad.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
}


#[test]
fn wasm_bool_str_value_maps() {
    // {str: bool} and {str: str} maps: literal, index,
    // assignment (plain, plus compound += for str),
    // map_get/map_has/map_del/map_clear, map_values,
    // map_merge, `in`, for over keys, and print/str also inside
    // arrays, optionals, results, and records;
    // examples/wasm11.gw is the byte-identical native/Wasm run.
    // A bool or str value crosses the i64 map slot as its i32
    // in the low half.
    let source = "record Menu { name: str, open: {str: bool}, label: {str: str}, backup: {str: str} = {\"initial\": \"none\"}, fn get(key: str) -> str = map_get(self.label, key, \"-\") }\n\
         fn make_flags() -> {str: bool} { return {\"x\": true, \"y\": false} }\n\
         fn count_true(flags: {str: bool}) -> int { let n = 0\n\
         for key in flags { if flags[key] { n += 1 } }\n\
         return n }\n\
         let flags = {\"a\": true, \"b\": false}\n\
         print(flags)\n\
         print(str(flags) + \"!\")\n\
         flags[\"a\"] = false\n\
         flags[\"c\"] = true\n\
         print(flags)\n\
         print(str(map_get(flags, \"b\", true)))\n\
         print(str(map_get(flags, \"z\", true)))\n\
         print(str(map_has(flags, \"c\")) + \" \" + str(\"c\" in flags) + \" \" + str(\"z\" in flags))\n\
         print(str(map_del(flags, \"a\")))\n\
         flags[\"a\"] = true\n\
         print(flags)\n\
         print(len(flags))\n\
         print(map_values(flags))\n\
         print(map_merge({\"a\": true, \"b\": false}, {\"b\": true, \"c\": true}))\n\
         print(count_true(flags))\n\
         for key in flags { print(key + \"=\" + str(flags[key])) }\n\
         let empty_flags: {str: bool} = {}\n\
         print(empty_flags)\n\
         print(make_flags())\n\
         let names = {\"a\": \"coffee\", \"b\": \"tea\"}\n\
         print(names)\n\
         names[\"a\"] = \"milk\"\n\
         names[\"c\"] = \"sugar\"\n\
         names[\"a\"] += \"!\"\n\
         print(names)\n\
         print(names[\"a\"])\n\
         print(map_get(names, \"b\", \"none\"))\n\
         print(map_get(names, \"z\", \"none\"))\n\
         print(str(map_del(names, \"a\")))\n\
         names[\"a\"] = \"coffee\"\n\
         print(names)\n\
         print(len(names))\n\
         print(map_values(names))\n\
         print(map_merge({\"a\": \"one\", \"b\": \"two\"}, {\"b\": \"TWO\", \"c\": \"three\"}))\n\
         for key in names { print(key + \"=\" + names[key]) }\n\
         let empty_names: {str: str} = {}\n\
         print(empty_names)\n\
         print([flags, empty_flags])\n\
         print(append([empty_names], names))\n\
         let maybe: {str: bool}? = flags\n\
         print(maybe)\n\
         let empty_maybe: {str: str}? = none\n\
         print(empty_maybe)\n\
         let list: [{str: str}?] = [names, none]\n\
         print(list)\n\
         let result: {str: bool}! = ok(flags)\n\
         print(result)\n\
         let failed: {str: str}! = err(\"empty\")\n\
         print(failed)\n\
         let m = Menu{name: \"cafe\", open: flags, label: names}\n\
         print(m)\n\
         print(m.get(\"b\"))\n\
         print(m.get(\"z\"))\n\
         print([m])\n\
         m.open[\"new\"] = true\n\
         m.label[\"new\"] = \"fresh\"\n\
         print(m.open)\n\
         print(m.label)\n\
         print(m.backup)\n\
         map_clear(m.backup)\n\
         print(m.backup)";
    let project = Project::new(source);
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "call $map_set",
        "call $map_get",
        "call $map_get_or",
        "call $map_values",
        "call $map_merge",
        "i64.extend_i32_u",
        "i32.wrap_i64",
    ] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // The native output the Wasm code reproduces.
    assert_eq!(
        run(source),
        "{a: true, b: false}\n\
         {a: true, b: false}!\n\
         {a: false, b: false, c: true}\n\
         false\n\
         true\n\
         true true false\n\
         true\n\
         {b: false, c: true, a: true}\n\
         3\n\
         [false, true, true]\n\
         {a: true, b: true, c: true}\n\
         2\n\
         b=false\n\
         c=true\n\
         a=true\n\
         {}\n\
         {x: true, y: false}\n\
         {a: coffee, b: tea}\n\
         {a: milk!, b: tea, c: sugar}\n\
         milk!\n\
         tea\n\
         none\n\
         true\n\
         {b: tea, c: sugar, a: coffee}\n\
         3\n\
         [tea, sugar, coffee]\n\
         {a: one, b: TWO, c: three}\n\
         b=tea\n\
         c=sugar\n\
         a=coffee\n\
         {}\n\
         [{b: false, c: true, a: true}, {}]\n\
         [{}, {b: tea, c: sugar, a: coffee}]\n\
         some({b: false, c: true, a: true})\n\
         none\n\
         [[{b: tea, c: sugar, a: coffee}], []]\n\
         ok({b: false, c: true, a: true})\n\
         err(empty)\n\
         Menu{name: cafe, open: {b: false, c: true, a: true}, label: {b: tea, c: sugar, a: coffee}, backup: {initial: none}}\n\
         tea\n\
         -\n\
         [Menu{name: cafe, open: {b: false, c: true, a: true}, label: {b: tea, c: sugar, a: coffee}, backup: {initial: none}}]\n\
         {b: false, c: true, a: true, new: true}\n\
         {b: tea, c: sugar, a: coffee, new: fresh}\n\
         {initial: none}\n\
         {}\n"
    );
    // Mixed and unsupported map values still error by name.
    for (source, needle) in [
        (
            "let m = {\"a\": true, \"b\": \"x\"}\nprint(m)",
            "mixes bool and str",
        ),
        (
            "let m: {str: (int, int)} = {}\nprint(m)",
            "{str:(int, int)}",
        ),
    ] {
        let bad = Project::new(source);
        let out = execute(&mut bad.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
}


#[test]
fn wasm_container_value_maps() {
    // {str: T} maps for any supported value type T: [int],
    // record, enum, int?, nested {str: int}, and int! values.
    // Literal (including values that need the value type as
    // context, as in {"a": [1, none]} and {"y": none}), index,
    // assignment, append into a value, map_get/map_has/map_del/
    // map_clear, map_values, map_merge, `in`, for over keys,
    // and print/str also inside arrays, optionals, results, and
    // records; examples/wasm12.gw is the byte-identical
    // native/Wasm run. A container value crosses the i64 map
    // slot as its i32 in the low half, like an array element.
    let source = "record Item { name: str, qty: int }\n\
         record Shelf { name: str, groups: {str: [int]}, backup: {str: [str]} = {\"initial\": [\"none\"]}, fn first(key: str) -> int = map_get(self.groups, key, [0])[0] }\n\
         enum Status { Pending, Done }\n\
         fn make() -> {str: [int]} { return {\"x\": [1], \"y\": []} }\n\
         fn total(groups: {str: [int]}) -> int { let acc = 0\n\
         for key in groups { acc += sum(groups[key]) }\n\
         return acc }\n\
         let groups = {\"a\": [1, 2], \"b\": []}\n\
         print(groups)\n\
         print(str(groups) + \"!\")\n\
         print(groups[\"a\"][0] + len(groups[\"b\"]))\n\
         groups[\"a\"] = append(groups[\"a\"], 3)\n\
         groups[\"c\"] = [4, 5]\n\
         print(groups)\n\
         print(map_get(groups, \"b\", [9]))\n\
         print(map_get(groups, \"z\", [9]))\n\
         print(str(map_has(groups, \"c\")) + \" \" + str(\"c\" in groups) + \" \" + str(\"z\" in groups))\n\
         print(str(map_del(groups, \"a\")))\n\
         groups[\"a\"] = [7]\n\
         print(groups)\n\
         print(len(groups))\n\
         print(map_values(groups))\n\
         print(map_merge({\"a\": [1], \"b\": [2]}, {\"b\": [9], \"c\": [3]}))\n\
         print(total(groups))\n\
         for key in groups { print(key + \"=\" + str(groups[key])) }\n\
         let empty: {str: [int]} = {}\n\
         print(empty)\n\
         print(make())\n\
         print(total(empty))\n\
         let items = {\"x\": Item{name: \"pen\", qty: 3}}\n\
         print(items)\n\
         items[\"x\"].qty = 4\n\
         print(items[\"x\"].name + \" \" + str(items[\"x\"].qty))\n\
         print(map_get(items, \"z\", Item{name: \"-\", qty: 0}).name)\n\
         let states = {\"x\": Status.Done, \"y\": Status.Pending}\n\
         print(states)\n\
         print(str(states[\"x\"]) + \" \" + str(int(states[\"y\"])))\n\
         let maybe: {str: int?} = {\"x\": 5, \"y\": none}\n\
         print(maybe)\n\
         print(maybe[\"x\"] ?? 0)\n\
         print(maybe[\"y\"] ?? 9)\n\
         maybe[\"x\"] = none\n\
         print(map_values(maybe))\n\
         let nested = {\"x\": {\"y\": 1}, \"z\": {}}\n\
         print(nested)\n\
         nested[\"z\"][\"w\"] = 3\n\
         print(nested)\n\
         print(map_get(nested, \"q\", {\"r\": 4}))\n\
         let results: {str: int!} = {\"x\": ok(5), \"y\": err(\"bad\")}\n\
         print(results)\n\
         print(unwrap_or(results[\"y\"], 9))\n\
         let plain: {str: [int?]} = {\"a\": [1, none], \"b\": [2]}\n\
         print(plain)\n\
         print([groups, empty])\n\
         print(append([empty], groups))\n\
         let maybe_groups: {str: [int]}? = groups\n\
         print(maybe_groups)\n\
         let list: [{str: [int]}?] = [groups, none]\n\
         print(list)\n\
         let result: {str: [int]}! = ok(groups)\n\
         print(result)\n\
         let failed: {str: [int]}! = err(\"empty\")\n\
         print(failed)\n\
         let s = Shelf{name: \"top\", groups: groups}\n\
         print(s)\n\
         print(s.first(\"a\"))\n\
         print(s.first(\"z\"))\n\
         print([s])\n\
         s.groups[\"new\"] = [6]\n\
         print(s.groups)\n\
         print(s.backup)\n\
         map_clear(s.backup)\n\
         print(s.backup)";
    let project = Project::new(source);
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "call $map_set",
        "call $map_get",
        "call $map_get_or",
        "call $map_values",
        "call $map_merge",
        "i64.extend_i32_u",
        "i32.wrap_i64",
    ] {
        assert!(wat.contains(needle), "missing {needle}: {wat}");
    }
    // The native output the Wasm code reproduces.
    assert_eq!(
        run(source),
        "{a: [1, 2], b: []}\n\
         {a: [1, 2], b: []}!\n\
         1\n\
         {a: [1, 2, 3], b: [], c: [4, 5]}\n\
         []\n\
         [9]\n\
         true true false\n\
         true\n\
         {b: [], c: [4, 5], a: [7]}\n\
         3\n\
         [[], [4, 5], [7]]\n\
         {a: [1], b: [9], c: [3]}\n\
         16\n\
         b=[]\n\
         c=[4, 5]\n\
         a=[7]\n\
         {}\n\
         {x: [1], y: []}\n\
         0\n\
         {x: Item{name: pen, qty: 3}}\n\
         pen 4\n\
         -\n\
         {x: 1, y: 0}\n\
         Status.Done 0\n\
         {x: [5], y: []}\n\
         5\n\
         9\n\
         [[], []]\n\
         {x: {y: 1}, z: {}}\n\
         {x: {y: 1}, z: {w: 3}}\n\
         {r: 4}\n\
         {x: [5], y: [bad, bad]}\n\
         9\n\
         {a: [[1], []], b: [[2]]}\n\
         [{b: [], c: [4, 5], a: [7]}, {}]\n\
         [{}, {b: [], c: [4, 5], a: [7]}]\n\
         some({b: [], c: [4, 5], a: [7]})\n\
         [[{b: [], c: [4, 5], a: [7]}], []]\n\
         ok({b: [], c: [4, 5], a: [7]})\n\
         err(empty)\n\
         Shelf{name: top, groups: {b: [], c: [4, 5], a: [7]}, backup: {initial: [none]}}\n\
         7\n\
         0\n\
         [Shelf{name: top, groups: {b: [], c: [4, 5], a: [7]}, backup: {initial: [none]}}]\n\
         {b: [], c: [4, 5], a: [7], new: [6]}\n\
         {initial: [none]}\n\
         {}\n"
    );
    // Mixed values, unsupported value types, map equality, and
    // printing a record that contains itself through a map
    // still error by name; using such a record without printing
    // it works.
    for (source, needle) in [
        (
            "let m = {\"a\": [1], \"b\": [\"x\"]}\nprint(m)",
            "mixes int and str",
        ),
        (
            "let m = {\"a\": 1, \"b\": \"x\"}\nprint(m)",
            "map mixes int and str values",
        ),
        (
            "let m: {str: (int, int)} = {}\nprint(m)",
            "{str:(int, int)}",
        ),
        (
            "let m = {\"a\": [1]}\nprint(m == m)",
            "structural equality on {str:[int]}",
        ),
        (
            "record Node { kids: {str: Node} }\n\
             let n = Node{kids: {}}\nprint(n)",
            "print of Node is not supported yet",
        ),
    ] {
        let bad = Project::new(source);
        let out = execute(&mut bad.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
    let project = Project::new(
        "record Node { kids: {str: Node} }\n\
         let n = Node{kids: {}}\nprint(len(n.kids))",
    );
    execute(&mut project.gw("wasm"), true);
}

#[test]
fn stdlib_stack_graph_and_unionfind() {
    let out = run(
        "import \"std:stack\"\nimport \"std:graph\"\n\
         import \"std:unionfind\"\n\
         let s = stack_new()\n\
         print(s.empty(), s.pop(), s.peek())\n\
         s.push(\"first\")\ns.push(\"second\")\ns.push(\"third\")\n\
         print(s.size(), s.peek(), s.to_list(), s.contains(\"second\"))\n\
         print(s.pop(), s.pop(), s.size(), s.empty())\n\
         let t = stack_from([\"x\", \"y\"])\n\
         print(t.pop(), t.to_list())\nt.clear()\n\
         print(t.empty(), t.size())\n\
         let g = graph_new()\n\
         print(g.add_edge(\"home\", \"market\", 4), \
         g.add_edge(\"home\", \"station\", 2), \
         g.add_edge(\"station\", \"market\", 1))\n\
         print(g.add_edge(\"market\", \"office\", 3), \
         g.add_edge(\"station\", \"office\", 7), \
         g.add_edge(\"office\", \"park\", 2))\n\
         print(g.add_node(\"home\"), g.add_edge(\"home\", \"market\", 4), \
         g.node_count(), g.edge_count())\n\
         print(g.has_node(\"park\"), g.has_node(\"moon\"), \
         g.has_edge(\"station\", \"market\"), \
         g.has_edge(\"market\", \"station\"))\n\
         print(g.weight(\"station\", \"market\"), \
         g.weight(\"market\", \"station\"), g.neighbors(\"home\"), \
         g.neighbors(\"park\"))\n\
         print(g.bfs(\"home\"))\nprint(g.dfs(\"home\"))\n\
         print(g.bfs(\"moon\"), g.reachable(\"home\", \"park\"), \
         g.reachable(\"park\", \"home\"), g.reachable(\"home\", \"home\"))\n\
         print(g.shortest_path(\"home\", \"park\"), \
         g.distance(\"home\", \"park\"))\n\
         print(g.shortest_path(\"park\", \"home\"), \
         g.distance(\"park\", \"home\"), \
         g.shortest_path(\"home\", \"home\"), \
         g.distance(\"home\", \"home\"))\n\
         print(g.topo_sort(), g.has_cycle())\n\
         let cyclic = graph_new()\ncyclic.link(\"x\", \"y\")\n\
         cyclic.link(\"y\", \"x\")\n\
         print(cyclic.topo_sort(), cyclic.has_cycle(), \
         cyclic.reachable(\"x\", \"y\"))\n\
         let u = unionfind_new()\n\
         print(u.union(\"a\", \"b\"), u.union(\"b\", \"c\"), u.add(\"d\"), \
         u.union(\"e\", \"f\"))\n\
         print(u.components(), u.size(), u.connected(\"a\", \"c\"), \
         u.connected(\"a\", \"d\"), u.connected(\"a\", \"ghost\"))\n\
         print(u.members(\"a\"), u.members(\"e\"), \
         u.members(\"ghost\"), u.union(\"a\", \"c\"), u.components())\n\
         print(u.has(\"d\"), u.has(\"ghost\"), u.find(\"ghost\"))",
    );
    for needle in [
        "true none none",
        "3 some(third) [first, second, third] true",
        "some(third) some(second) 1 false",
        "some(y) [x]",
        "true 0",
        "true true true",
        "false false 5 6",
        "true false true false",
        "some(1) none [market, station] []",
        "[home, market, station, office, park]",
        "[home, market, office, park, station]",
        "[] true false true",
        "[home, station, market, office, park] some(8)",
        "[] none [home] some(0)",
        "[home, station, market, office, park] false",
        "[] true true",
        "3 6 true false false",
        "[a, b, c] [e, f] [] false 3",
        "true false none",
    ] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
    // Unknown std module names list the new modules too.
    let bad = Project::new("import \"std:nope\"\nprint(1)");
    let out = execute(&mut bad.gw("check"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("std:stack") && err.contains("std:graph")
            && err.contains("std:unionfind"),
        "{err}"
    );
}

#[test]
fn stdlib_deque_and_bitset() {
    let out = run(
        "import \"std:deque\"\nimport \"std:bitset\"\n\
         let d = deque_new()\n\
         print(d.empty(), d.pop_front(), d.pop_back())\n\
         d.push_back(\"middle\")\nd.push_front(\"front\")\n\
         d.push_back(\"back\")\n\
         print(d.size(), d.peek_front(), d.peek_back(), d.to_list())\n\
         print(d.contains(\"middle\"), d.contains(\"missing\"))\n\
         print(d.pop_front(), d.pop_back(), d.to_list(), d.size())\n\
         d.push_front(\"again\")\n\
         print(d.to_list(), d.pop_front(), d.pop_front(), d.empty())\n\
         let e = deque_from([\"a\", \"b\", \"c\"])\n\
         print(e.pop_back(), e.to_list())\ne.clear()\n\
         print(e.empty(), e.size(), e.peek_front())\n\
         let flags = bitset_new(8)\n\
         print(flags.size(), flags.count(), flags.any(), \
         flags.none_set())\n\
         print(flags.set(1), flags.set(3), flags.set(8), \
         flags.set(-1))\n\
         print(flags.test(1), flags.test(2), flags.test(99), \
         flags.indices())\n\
         print(flags.flip(1), flags.flip(2), flags.indices(), \
         flags.count())\n\
         print(flags.unset(3), flags.indices(), flags.all())\n\
         let other = bitset_from(10, [2, 4, 9, 99])\n\
         print(other.indices(), other.size())\n\
         print(flags.or_with(other).indices(), \
         flags.and_with(other).indices())\n\
         print(flags.xor_with(other).indices(), flags.indices())\n\
         print(flags.equals(bitset_from(8, [2])), \
         flags.equals(other))\n\
         flags.fill(true)\nprint(flags.all(), flags.count())\n\
         flags.clear()\n\
         print(flags.none_set(), flags.count(), bitset_new(-3).size())",
    );
    for needle in [
        "true none none",
        "3 some(front) some(back) [front, middle, back]",
        "true false",
        "some(front) some(back) [middle] 1",
        "[again, middle] some(again) some(middle) true",
        "some(c) [a, b]",
        "true 0 none",
        "8 0 false true",
        "true true false false",
        "true false false [1, 3]",
        "true true [2, 3] 2",
        "true [2] false",
        "[2, 4, 9] 10",
        "[2, 4, 9] [2]",
        "[4, 9] [2]",
        "true false",
        "true 8",
        "true 0 0",
    ] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
    // Unknown std module names list the new modules too.
    let bad = Project::new("import \"std:nope\"\nprint(1)");
    let out = execute(&mut bad.gw("check"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("std:deque") && err.contains("std:bitset"),
        "{err}"
    );
}

#[test]
fn stdlib_dotenv_and_roman() {
    let out = run(
        "import \"std:dotenv\"\nimport \"std:roman\"\n\
         let env = dotenv_parse(\"# app\\nHOST=localhost\\n\
         PORT=8080 # dev\\nexport NAME=\\\"my app\\\"\\n\
         TOKEN='a$b #c'\\nBAD-KEY=x\\nnoequals\\nEMPTY=\\n\
         HOST=example.org\\nESC=\\\"a\\\\nb\\\"\\nHASH=#gone\\n\")\n\
         print(dotenv_get(env, \"HOST\", \"?\"), \
         dotenv_get(env, \"PORT\", \"?\"), len(env))\n\
         print(dotenv_get(env, \"NAME\", \"?\"), \
         dotenv_get(env, \"TOKEN\", \"?\"))\n\
         print(dotenv_get(env, \"MISSING\", \"fallback\"), \
         dotenv_get(env, \"HASH\", \"?\"))\n\
         print(dotenv_valid_key(\"A_1\"), dotenv_valid_key(\"1A\"), \
         dotenv_valid_key(\"\"))\n\
         let text = dotenv_format(env)\n\
         print(dotenv_parse(text) == env, len(dotenv_format({})))\n\
         print(roman_encode(1), roman_encode(4), roman_encode(49))\n\
         print(roman_encode(2026), roman_encode(3999), \
         roman_encode(0), roman_encode(4000))\n\
         print(roman_decode(\"MMXXVI\"), roman_decode(\"XLIX\"), \
         roman_decode(\"MMMCMXCIX\"))\n\
         print(roman_decode(\"IIII\"), roman_decode(\"IC\"), \
         roman_decode(\"xiv\"), roman_decode(\"\"))\n\
         print(roman_valid(\"XIV\"), roman_valid(\"VV\"), \
         roman_valid(\"\"))",
    );
    for needle in [
        "example.org 8080 7",
        "my app a$b #c",
        "fallback ",
        "true false false",
        "true 0",
        "I IV XLIX",
        "MMXXVI MMMCMXCIX",
        "[2026] [49] [3999]",
        "[] [] [] []",
        "true false false",
    ] {
        assert!(out.contains(needle), "missing {needle}: {out}");
    }
    // Unknown std module names list the new modules too.
    let bad = Project::new("import \"std:nope\"\nprint(1)");
    let out = execute(&mut bad.gw("check"), false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("std:dotenv") && err.contains("std:roman"),
        "{err}"
    );
}

#[test]
fn run_cmd_large_input_is_fed_while_output_is_drained() {
    // Regression: stdin used to be written before stdout/stderr were
    // read, so a child echoing more than a pipe buffer deadlocked and
    // truncated, and a child that exited without reading its input
    // killed the parent with SIGPIPE. Feeding and draining must
    // interleave under one deadline; output past the cap is drained
    // and discarded, and the exit-code semantics stay as documented.
    let out = run(r#"
        let input = repeat("y", 200000)
        let early = run_cmd_input(["/bin/true"], input, 5000, 4096)
        print(early[0], len(early[1]), len(early[2]))
        let echoed = run_cmd_input(["/bin/cat"], input, 5000, 300000)
        print(echoed[0], len(echoed[1]), echoed[1] == input, len(echoed[2]))
        let to_err = run_cmd_input(["/bin/sh", "-c", "cat >&2"], input, 5000, 300000)
        print(to_err[0], len(to_err[1]), len(to_err[2]), to_err[2] == input)
        let capped = run_cmd_input(["/bin/cat"], input, 5000, 1000)
        print(capped[0], len(capped[1]))
        let missing = run_cmd(["/nonexistent/gw-missing"], 5000, 4096)
        print(missing[0])
        let signaled = run_cmd(["/bin/sh", "-c", "kill -TERM $$"], 5000, 4096)
        print(signaled[0])
        let slow = run_cmd(["/bin/sleep", "5"], 200, 4096)
        print(slow[0], slow[2])
    "#);
    assert_eq!(
        out,
        "0 0 0\n0 200000 true 0\n0 0 200000 true\n0 1000\n127\n143\n-1 timeout\n"
    );
}

#[test]
fn bindgen_generates_checkable_gw_and_component_wat() {
    let project = Project::empty();
    let wit = project.0.join("calculator.wit");
    fs::write(&wit, include_str!("../examples/wit/calculator.wit")).unwrap();

    let generated = project.0.join("calculator.gw");
    let out = execute(
        Command::new(GW).args(["bindgen"]).arg(&wit).arg("-o").arg(&generated),
        true,
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("wrote"));
    let gw = fs::read_to_string(&generated).unwrap();
    assert!(gw.contains("fn math_add(a: int, b: int) -> int"), "{gw}");
    assert!(gw.contains("record Point { x: int, y: int }"), "{gw}");
    // The generated stubs are ordinary .gw: the checker proves them.
    execute(Command::new(GW).arg("check").arg("--lib").arg(&generated), true);

    let wat_path = project.0.join("calculator.wat");
    execute(
        Command::new(GW)
            .args(["bindgen", "--component"])
            .arg(&wit)
            .arg("-o")
            .arg(&wat_path),
        true,
    );
    let wat = fs::read_to_string(&wat_path).unwrap();
    assert!(wat.contains("(component"), "{wat}");
    assert!(wat.contains("(canon lift (core func $core-func"), "{wat}");
    assert!(wat.contains("(export \"math\" (instance"), "{wat}");
    assert!(wat.contains("(import \"wasi:io/poll@0.2.0\" (instance"), "{wat}");
    let out = execute(
        Command::new(GW).args(["bindgen", "--validate"]).arg(&wat_path),
        true,
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("component structure ok"),
        "{out:?}"
    );
    // Broken WAT is refused, not waved through.
    fs::write(&wat_path, "(component (export \"a\" (func $f))").unwrap();
    execute(
        Command::new(GW).args(["bindgen", "--validate"]).arg(&wat_path),
        false,
    );
}

#[test]
fn bindgen_header_generates_checkable_extern_wrapper() {
    let project = Project::empty();
    let header = project.0.join("demo.h");
    fs::write(
        &header,
        "#define DEMO_ANSWER 42\n\
         typedef struct DemoPoint { double x; double y; } DemoPoint;\n\
         enum DemoMode { DEMO_FAST, DEMO_SLOW = 4 };\n\
         extern double sqrt(double x);\n\
         extern const char *demo_name(void);\n\
         extern float demo_ratio(void);\n",
    )
    .unwrap();
    let generated = project.0.join("demo.gw");
    let out = execute(
        Command::new(GW)
            .args(["bindgen", "--lib", "m"])
            .arg(&header)
            .arg("-o")
            .arg(&generated),
        true,
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("wrote"));
    let gw = fs::read_to_string(&generated).unwrap();
    assert!(gw.contains("const DEMO_ANSWER = 42"), "{gw}");
    assert!(gw.contains("record DemoPoint { x: float, y: float }"), "{gw}");
    assert!(gw.contains("const DEMO_SLOW = 4"), "{gw}");
    assert!(gw.contains("extern \"m\" fn sqrt(x: float) -> float"), "{gw}");
    assert!(gw.contains("extern \"m\" fn demo_name() -> str"), "{gw}");
    // C float (f32) by value is outside the subset, named
    // in a skipped comment instead of guessed.
    assert!(gw.contains("skipped: return type: C float (f32)"), "{gw}");
    execute(Command::new(GW).arg("check").arg("--lib").arg(&generated), true);
    // The wrapper is callable: append a main and run it
    // against libm.
    let mut program = gw.clone();
    program.push_str("print(sqrt(144.0), DEMO_ANSWER)\n");
    fs::write(&generated, program).unwrap();
    let out = execute(Command::new(GW).arg("run").arg(&generated), true);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "12.0 42\n");
    // --lib only takes a header, --component only WIT.
    execute(
        Command::new(GW).args(["bindgen", "--lib", "m", "x.wit"]),
        false,
    );
    execute(
        Command::new(GW).args(["bindgen", "--component"]).arg(&header),
        false,
    );
}

#[test]
fn bindgen_header_includes_macros_and_layout() {
    let project = Project::empty();
    let sub = project.0.join("sub");
    let inc = project.0.join("inc");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&inc).unwrap();
    fs::write(
        sub.join("types.h"),
        "#pragma once\n#define DEMO_MAX 64\n\
         struct Rect { int x; int y; int w; int h; };\n\
         struct Flags { unsigned a:3; unsigned b:5; int c; };\n",
    )
    .unwrap();
    fs::write(inc.join("extra.h"), "int demo_extra(void);\n").unwrap();
    let header = project.0.join("demo.h");
    fs::write(
        &header,
        "#include \"sub/types.h\"\n#include <extra.h>\n\
         #if defined(DEMO_NEW) && DEMO_NEW\n\
         int demo_new_api(struct Rect *r);\n\
         #else\n\
         int demo_old_api(void);\n\
         #endif\n",
    )
    .unwrap();
    let generated = project.0.join("demo.gw");
    execute(
        Command::new(GW)
            .args(["bindgen", "--lib", "demo", "-I"])
            .arg(&inc)
            .arg("-DDEMO_NEW=1")
            .arg(&header)
            .arg("-o")
            .arg(&generated),
        true,
    );
    let gw = fs::read_to_string(&generated).unwrap();
    assert!(gw.contains("const DEMO_MAX = 64"), "{gw}");
    assert!(gw.contains("// layout: Rect size=16 align=4"), "{gw}");
    assert!(gw.contains("fn Flags_b(p: ptr) -> int"), "{gw}");
    assert!(
        gw.contains("extern \"demo\" fn demo_extra() -> int"),
        "{gw}"
    );
    assert!(gw.contains("demo_new_api"), "{gw}");
    assert!(!gw.contains("demo_old_api"), "{gw}");
    execute(Command::new(GW).arg("check").arg("--lib").arg(&generated), true);
    // Accessors read/write the C layout bytes.
    let mut program = gw.clone();
    program.push_str(
        "let p = ptr_alloc(16)\nlet q = ptr_alloc(16)\n\
         Rect_set_x(p, 0 - 5)\nRect_set_h(p, 9)\n\
         Flags_set_a(q, 5)\nFlags_set_b(q, 17)\n\
         print(Rect_x(p), Rect_h(p), Flags_a(q), Flags_b(q), ptr_read_byte(q, 0))\n",
    );
    fs::write(&generated, program).unwrap();
    let out = execute(Command::new(GW).arg("run").arg(&generated), true);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "-5 9 5 17 141\n");
    // Header-only flags are refused on WIT, bad macro
    // names are refused anywhere.
    execute(
        Command::new(GW).args(["bindgen", "-DDEMO_NEW", "x.wit"]),
        false,
    );
    execute(
        Command::new(GW).args(["bindgen", "-D", "9BAD"]).arg(&header),
        false,
    );
}

#[test]
fn pkg_publish_local_registry_roundtrip() {
    let project = Project::empty();
    let registry = project.0.join("registry");
    let make_pkg = |dir: &str, version: &str, body: &str| {
        let path = project.0.join(dir);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("gwejh.json"),
            format!(
                "{{\"name\":\"demo-lib\",\"version\":\"{version}\",\"dependencies\":{{}}}}"
            ),
        )
        .unwrap();
        fs::write(path.join("lib.gw"), body).unwrap();
        path
    };
    let v1 = make_pkg("pkg-v1", "0.1.0", "fn demo_value() -> int = 1\n");
    let v2 = make_pkg("pkg-v2", "0.2.0", "fn demo_value() -> int = 2\n");
    for pkg in [&v1, &v2] {
        let out = execute(
            Command::new(GW)
                .args(["pkg", "publish"])
                .arg(pkg)
                .arg("--registry")
                .arg(&registry)
                .args(["--description-en", "Demo library"]),
            true,
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("published demo-lib"));
    }
    assert!(registry.join("registry.json").exists());
    assert!(registry.join("packages/demo-lib/0.2.0/lib.gw").exists());

    // Republishing changed content under the same version is refused.
    fs::write(v2.join("lib.gw"), "fn demo_value() -> int = 99\n").unwrap();
    let out = execute(
        Command::new(GW)
            .args(["pkg", "publish"])
            .arg(&v2)
            .arg("--registry")
            .arg(&registry),
        false,
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("immutable"),
        "{out:?}"
    );
    fs::write(v2.join("lib.gw"), "fn demo_value() -> int = 2\n").unwrap();

    // A consumer searches, adds (newest version wins, hash checked
    // against the index), verifies, and imports the package.
    let consumer = project.0.join("consumer");
    fs::create_dir_all(&consumer).unwrap();
    let index_url = format!("file://{}", registry.join("registry.json").display());
    let out = execute(
        Command::new(GW)
            .current_dir(&consumer)
            .env("GW_REGISTRY", &index_url)
            .args(["pkg", "search", "demo"]),
        true,
    );
    let found = String::from_utf8(out.stdout).unwrap();
    assert!(found.contains("demo-lib 0.2.0"), "{found}");
    let out = execute(
        Command::new(GW)
            .current_dir(&consumer)
            .env("GW_REGISTRY", &index_url)
            .args(["pkg", "add", "demo-lib"]),
        true,
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("added demo-lib 0.2.0"),
        "{out:?}"
    );
    execute(
        Command::new(GW).current_dir(&consumer).args(["pkg", "verify"]),
        true,
    );
    fs::write(
        consumer.join("main.gw"),
        "import \"pkg:demo-lib/lib.gw\"\nprint(demo_value())\n",
    )
    .unwrap();
    let out = execute(
        Command::new(GW).current_dir(&consumer).args(["run", "main.gw"]),
        true,
    );
    assert_eq!(out.stdout, b"2\n");
}

// ---- sandbox: gw run --allow=fs,net,env,process ----
// Parity with gwc (f42931e): the granted set reaches the
// program in GW_SANDBOX_ALLOW and the runtime refuses every
// ungranted capability fail-closed (R012) before the
// operation starts; without --allow the program is
// unrestricted and an inherited marker is cleared.

fn sandbox_run(project: &Project, allow: &[&str]) -> Output {
    let mut cmd = Command::new(GW);
    cmd.current_dir(&project.0)
        .env("GW_SANDBOX_PROBE", "yes")
        .arg("run");
    for flag in allow {
        cmd.arg(flag);
    }
    cmd.arg(SOURCE);
    cmd.output().unwrap()
}

#[test]
fn sandbox_grant_and_deny_per_capability() {
    let cases: [(&str, &str, &str); 5] = [
        (
            "fs",
            "fn main() { print(write_file(\"out.txt\", \"hi\")) print(read_file(\"out.txt\")) }",
            "hi",
        ),
        (
            "env",
            "fn main() { print(env(\"GW_SANDBOX_PROBE\")) }",
            "yes",
        ),
        (
            "net",
            "fn main() { let fd = tcp_listen(0) print(tcp_port(fd) > 0) tcp_close(fd) }",
            "true",
        ),
        (
            "process",
            "fn main() { let r = run_cmd([\"/bin/echo\", \"hi\"], 5000, 1024) print(trim(r[1])) }",
            "hi",
        ),
        (
            "process",
            "fn main() { let p = ptr_alloc(8) ptr_write_int(p, 0, 42) print(ptr_read_int(p, 0)) }",
            "42",
        ),
    ];
    for (cap, source, want) in cases {
        let project = Project::new(source);
        let denied = sandbox_run(&project, &["--allow=none"]);
        assert!(!denied.status.success(), "{cap}: {denied:?}");
        let stderr = String::from_utf8_lossy(&denied.stderr);
        assert!(
            stderr.contains(&format!(
                "R012 sandbox: {cap} capability not allowed; grant it with gw run --allow={cap}"
            )),
            "{cap}: {stderr}"
        );
        let granted = sandbox_run(&project, &[&format!("--allow={cap}")]);
        assert!(granted.status.success(), "{cap}: {granted:?}");
        assert!(
            String::from_utf8_lossy(&granted.stdout).contains(want),
            "{cap}: {granted:?}"
        );
        // Without --allow the same program is unrestricted.
        let plain = sandbox_run(&project, &[]);
        assert!(plain.status.success(), "{cap}: {plain:?}");
    }
}

#[test]
fn sandbox_extern_and_env_set_are_gated() {
    let project = Project::new(
        "extern fn getenv(name: str) -> str\n\
         fn main() { print(len(getenv(\"GW_SANDBOX_MISSING_XYZ\"))) }",
    );
    let denied = sandbox_run(&project, &["--allow=env"]);
    assert!(!denied.status.success(), "{denied:?}");
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("process capability not allowed"),
        "{denied:?}"
    );
    let granted = sandbox_run(&project, &["--allow=process"]);
    assert!(granted.status.success(), "{granted:?}");
    assert_eq!(granted.stdout, b"0\n");

    // env_set cannot widen the grant parsed at startup.
    let project = Project::new(
        "fn main() { print(env_set(\"GW_SANDBOX_ALLOW\", \"fs\")) \
         print(read_file(\"out.txt\")) }",
    );
    fs::write(project.0.join("out.txt"), "hi").unwrap();
    let denied = sandbox_run(&project, &["--allow=env"]);
    assert!(!denied.status.success(), "{denied:?}");
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("fs capability not allowed"),
        "{denied:?}"
    );
}

#[test]
fn sandbox_cli_misuse_is_e_cli_before_anything_runs() {
    let project = Project::new("fn main() { print(\"ran\") }");
    for args in [
        vec!["run", "--allow=bogus", SOURCE],
        vec!["run", "--allow=", SOURCE],
        vec!["run", "--allow"],
        vec!["run", "--allow=none,fs", SOURCE],
        vec!["run", "--allow=fs", "--allow=none", SOURCE],
        vec!["run", "--allow=none", "--allow=fs", SOURCE],
        vec!["run", "--allow=fs,", SOURCE],
        vec!["run", "--allow=FS", SOURCE],
        vec!["build", "--allow=fs", SOURCE],
        vec!["test", "--allow=none", SOURCE],
        vec!["check", "--allow=none", SOURCE],
    ] {
        let out = execute(
            Command::new(GW).current_dir(&project.0).args(&args),
            false,
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("E_CLI"),
            "{args:?}: {out:?}"
        );
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    }
}

#[test]
fn sandbox_none_accumulate_and_program_args() {
    let project = Project::new("fn main() { print(1 + 2) print(args()) }");
    let out = sandbox_run(&project, &["--allow=none"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains('3'));

    // Repeatable, comma lists accumulate, space form works,
    // duplicates fold into the canonical grant.
    let project = Project::new(
        "fn main() { print(write_file(\"o.txt\", env(\"GW_SANDBOX_PROBE\"))) \
         print(read_file(\"o.txt\")) }",
    );
    let out = sandbox_run(&project, &["--allow", "fs", "--allow=env,fs"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("yes"));

    // Everything after -- is a program argument, not a grant.
    let project = Project::new("fn main() { print(read_file(\"o.txt\")) }");
    let out = execute(
        Command::new(GW)
            .current_dir(&project.0)
            .args(["run", "--allow=none", SOURCE, "--", "--allow=fs"]),
        false,
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("fs capability not allowed"),
        "{out:?}"
    );
}

#[test]
fn sandbox_inherited_marker_never_sandboxes_unasked() {
    let project = Project::new("fn main() { print(env(\"GW_SANDBOX_PROBE\")) }");
    // Inherited empty marker, no --allow: unrestricted.
    let out = execute(
        Command::new(GW)
            .current_dir(&project.0)
            .env("GW_SANDBOX_ALLOW", "")
            .env("GW_SANDBOX_PROBE", "yes")
            .args(["run", SOURCE]),
        true,
    );
    assert_eq!(out.stdout, b"yes\n");
    // An explicit grant replaces the inherited marker.
    let out = execute(
        Command::new(GW)
            .current_dir(&project.0)
            .env("GW_SANDBOX_ALLOW", "env")
            .env("GW_SANDBOX_PROBE", "yes")
            .args(["run", "--allow=fs", SOURCE]),
        false,
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("env capability not allowed"),
        "{out:?}"
    );
}

#[test]
fn sandbox_stdin_and_cache_respect_the_grant() {
    let project = Project::new(
        "fn main() { print(write_file(\"o.txt\", \"hi\")) print(read_file(\"o.txt\")) }",
    );
    // Same source back to back: whichever compile cache path
    // serves the run, the grant in force decides.
    for (allow, ok) in [
        (vec!["--allow=none"], false),
        (vec!["--allow=fs"], true),
        (vec!["--allow=none"], false),
        (vec![], true),
    ] {
        let out = sandbox_run(&project, &allow);
        assert_eq!(out.status.success(), ok, "{allow:?}: {out:?}");
    }
    for (allow, ok) in [("--allow=none", false), ("--allow=fs", true)] {
        let input = fs::File::open(project.0.join(SOURCE)).unwrap();
        let out = execute(
            Command::new(GW)
                .current_dir(&project.0)
                .args(["run", allow, "-"])
                .stdin(input),
            ok,
        );
        if !ok {
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains("fs capability not allowed"),
                "{out:?}"
            );
        }
    }
}

#[test]
fn sandbox_built_binary_marker() {
    let project = Project::new(
        "fn main() { print(write_file(\"o.txt\", \"hi\")) print(read_file(\"o.txt\")) }",
    );
    let name = format!("sandboxed{EXE_SUFFIX}");
    execute(project.gw("build").args(["-o", &name]), true);
    let app = project.0.join(&name);
    // No marker: unrestricted, as a plain build always was.
    let out = execute(Command::new(&app).current_dir(&project.0), true);
    assert!(String::from_utf8_lossy(&out.stdout).contains("hi"));
    for (marker, ok, needle) in [
        ("", false, "fs capability not allowed"),
        ("fs", true, "hi"),
        ("bogus", false, "R012 sandbox: invalid GW_SANDBOX_ALLOW 'bogus'"),
        ("fs,fs", false, "invalid GW_SANDBOX_ALLOW 'fs,fs'"),
        ("fs,", false, "invalid GW_SANDBOX_ALLOW 'fs,'"),
    ] {
        let out = execute(
            Command::new(&app)
                .current_dir(&project.0)
                .env("GW_SANDBOX_ALLOW", marker),
            ok,
        );
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(text.contains(needle), "{marker}: {text}");
    }
}

// ---- sandbox stage 2: --allow-fs / --allow-net / --sandbox-os ----

#[test]
fn sandbox_fs_allowlist_paths() {
    let project = Project::new(
        "fn main() { print(write_file(\"allowed/out.txt\", \"hi\")) \
         print(read_file(\"allowed/out.txt\")) \
         print(make_dir(\"allowed/sub/deep\")) }",
    );
    fs::create_dir(project.0.join("allowed")).unwrap();
    fs::create_dir(project.0.join("outside")).unwrap();
    fs::write(project.0.join("outside/secret.txt"), "secret").unwrap();
    let out = sandbox_run(&project, &["--allow-fs=allowed"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("hi"));

    // Outside, dot-dot, and absolute escapes are refused
    // before the operation, with the grant hint.
    for source in [
        "fn main() { print(read_file(\"outside/secret.txt\")) }",
        "fn main() { print(read_file(\"allowed/../outside/secret.txt\")) }",
        "fn main() { print(write_file(\"outside/new.txt\", \"x\")) }",
        "fn main() { print(rename_file(\"allowed/out.txt\", \"outside/out.txt\")) }",
        "fn main() { print(copy_file(\"outside/secret.txt\", \"allowed/copy.txt\")) }",
        "fn main() { print(list_dir(\"outside\")) }",
        "fn main() { print(exists(\"outside/secret.txt\")) }",
    ] {
        let project2 = Project::new(source);
        // Same tree shape in the fresh project dir.
        fs::create_dir(project2.0.join("allowed")).unwrap();
        fs::create_dir(project2.0.join("outside")).unwrap();
        fs::write(project2.0.join("outside/secret.txt"), "secret").unwrap();
        fs::write(project2.0.join("allowed/out.txt"), "hi").unwrap();
        let out = sandbox_run(&project2, &["--allow-fs=allowed"]);
        assert!(!out.status.success(), "{source}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("R012 sandbox: fs path '"),
            "{source}: {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("--allow-fs=DIR"),
            "{source}: {out:?}"
        );
    }

    // A second root accumulates; the space form works.
    let out = sandbox_run(
        &project,
        &["--allow-fs", "allowed", "--allow-fs=outside"],
    );
    assert!(out.status.success(), "{out:?}");
}

#[cfg(unix)]
#[test]
fn sandbox_fs_allowlist_symlink_escapes() {
    let project = Project::new("fn main() { print(read_file(args()[0])) }");
    fs::create_dir(project.0.join("allowed")).unwrap();
    fs::create_dir(project.0.join("outside")).unwrap();
    fs::write(project.0.join("outside/secret.txt"), "secret").unwrap();
    std::os::unix::fs::symlink(
        "../outside/secret.txt",
        project.0.join("allowed/link.txt"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        project.0.join("outside/new.txt"),
        project.0.join("allowed/dangle.txt"),
    )
    .unwrap();
    for arg in ["allowed/link.txt", "allowed/dangle.txt"] {
        let out = execute(
            Command::new(GW)
                .current_dir(&project.0)
                .args(["run", "--allow-fs=allowed", SOURCE, "--", arg]),
            false,
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("fs path"),
            "{arg}: {out:?}"
        );
    }
    assert!(!project.0.join("outside/new.txt").exists());
}

#[test]
fn sandbox_net_allowlist_endpoints() {
    // Listen ephemeral + connect loopback under wildcard
    // port entries; the accepted fd is usable.
    let project = Project::new(
        "fn main() { let l = tcp_listen(0) \
         let c = tcp_connect(\"127.0.0.1\", tcp_port(l)) \
         let s = tcp_accept(l) \
         print(tcp_send(c, bytes(\"hi\"))) \
         print(str(tcp_recv(s, 10))) \
         tcp_close(c) tcp_close(s) tcp_close(l) }",
    );
    let out = sandbox_run(
        &project,
        &["--allow-net=localhost:*", "--allow-net=127.0.0.1:*"],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("hi"));

    // Ephemeral listen under a specific-port entry, a
    // connect to an ungranted endpoint, and an https
    // request to an ungranted endpoint are refused before
    // DNS/connect.
    for (source, allow, needle) in [
        (
            "fn main() { print(tcp_listen(0)) }",
            "--allow-net=localhost:8080",
            "net listen port 0 (ephemeral) not allowed",
        ),
        (
            "fn main() { print(tcp_connect(\"127.0.0.1\", 9)) }",
            "--allow-net=example.com:443",
            "net endpoint '127.0.0.1:9' not allowed",
        ),
        (
            "fn main() { print(tcp_connect(\"sub.example.com\", 443)) }",
            "--allow-net=example.com:443",
            "net endpoint 'sub.example.com:443' not allowed",
        ),
        (
            "fn main() { print(https_request(\"GET\", \"https://127.0.0.1:9/\", \"\", \"\", 1000, 1024)) }",
            "--allow-net=example.com:443",
            "net endpoint '127.0.0.1:9' not allowed",
        ),
    ] {
        let project = Project::new(source);
        let out = sandbox_run(&project, &[allow]);
        assert!(!out.status.success(), "{source}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(needle),
            "{source}: {out:?}"
        );
    }
}

#[test]
fn sandbox_forged_fd_and_ptr_escapes_are_gated() {
    // A guessed fd (stdout) is not a tcp fd this program
    // created; closing it is a no-op, so print still works.
    let project = Project::new(
        "fn main() { tcp_close(1) print(\"alive\") }",
    );
    let out = sandbox_run(&project, &["--allow=net"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"alive\n");

    for source in [
        "fn main() { print(tcp_send(1, bytes(\"x\"))) }",
        "fn main() { print(tcp_recv(0, 10)) }",
        "fn main() { print(fd_poll([1], 0)) }",
        "fn main() { ptr_free(str_ptr(\"x\")) print(\"done\") }",
        "fn main() { print(ptr_to_int(str_ptr(\"x\")) > 0) }",
    ] {
        let project = Project::new(source);
        let out = sandbox_run(&project, &["--allow=net"]);
        assert!(!out.status.success(), "{source}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("R012 sandbox:"),
            "{source}: {out:?}"
        );
    }

    // env_set cannot plant loader/grant variables while
    // sandboxed without process.
    let project = Project::new(
        "fn main() { print(env_set(\"GW_LIBSSL\", \"/tmp/evil.so\")) \
         print(env_set(\"GW_SANDBOX_FS\", \"/\")) \
         print(env_set(\"PLAIN\", \"ok\")) }",
    );
    let out = sandbox_run(&project, &["--allow=env"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"false\nfalse\ntrue\n");
}

#[test]
fn sandbox_stage2_cli_misuse_is_e_cli() {
    let project = Project::new("fn main() { print(\"ran\") }");
    for args in [
        vec!["run", "--allow=fs", "--allow-fs=.", SOURCE],
        vec!["run", "--allow-fs=.", "--allow=fs", SOURCE],
        vec!["run", "--allow=net", "--allow-net=localhost:*", SOURCE],
        vec!["run", "--allow-net=localhost:*", "--allow=net", SOURCE],
        vec!["run", "--allow=none", "--allow-fs=.", SOURCE],
        vec!["run", "--allow-fs=.", "--allow=none", SOURCE],
        vec!["run", "--allow=none", "--allow=fs", SOURCE],
        vec!["run", "--allow-fs=", SOURCE],
        vec!["run", "--allow-fs",],
        vec!["run", "--allow-net=example.com", SOURCE],
        vec!["run", "--allow-net=example.com:0", SOURCE],
        vec!["run", "--allow-net=example.com:99999", SOURCE],
        vec!["run", "--allow-net=:443", SOURCE],
        vec!["run", "--allow-net=exa mple.com:443", SOURCE],
        vec!["run", "--allow-net=*example.com:443", SOURCE],
        vec!["run", "--sandbox-os", "--allow=fs", SOURCE],
        vec!["run", "--allow=net", "--sandbox-os", SOURCE],
        vec!["build", "--allow-fs=.", SOURCE],
        vec!["build", "--sandbox-os", SOURCE],
        vec!["test", "--allow-net=localhost:*", SOURCE],
    ] {
        let out = execute(
            Command::new(GW).current_dir(&project.0).args(&args),
            false,
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("E_CLI"),
            "{args:?}: {out:?}"
        );
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    }
}

#[test]
fn sandbox_built_binary_list_markers() {
    let project = Project::new(
        "fn main() { print(read_file(\"allowed/ok.txt\")) }",
    );
    fs::create_dir(project.0.join("allowed")).unwrap();
    fs::write(project.0.join("allowed/ok.txt"), "hi").unwrap();
    let name = format!("sandboxed2{EXE_SUFFIX}");
    execute(project.gw("build").args(["-o", &name]), true);
    let app = project.0.join(&name);
    let root = project.0.join("allowed").to_string_lossy().into_owned();
    // Matching list marker grants the root.
    let out = execute(
        Command::new(&app)
            .current_dir(&project.0)
            .env("GW_SANDBOX_ALLOW", "fs")
            .env("GW_SANDBOX_FS", &root),
        true,
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("hi"));
    // A list without its capability, a list with no grant
    // at all, and a malformed list all refuse to run.
    for (allow, fs_marker) in [
        (Some("net"), root.as_str()),
        (None, root.as_str()),
        (Some("fs"), ""),
        (Some("fs"), "/tmp\u{1f}/tmp"),
    ] {
        let mut cmd = Command::new(&app);
        cmd.current_dir(&project.0).env("GW_SANDBOX_FS", fs_marker);
        if let Some(allow) = allow {
            cmd.env("GW_SANDBOX_ALLOW", allow);
        }
        let out = execute(&mut cmd, false);
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("R012 sandbox:"),
            "{allow:?} {fs_marker:?}: {out:?}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn sandbox_os_landlock_confines_subprocess() {
    // Skip where the kernel has no Landlock; the runtime
    // itself refuses --sandbox-os there (fail-closed).
    let lsm = fs::read_to_string("/sys/kernel/security/lsm")
        .unwrap_or_default();
    if !lsm.contains("landlock") {
        return;
    }
    let project = Project::new(
        "fn main() { let r = run_cmd([\"/bin/cat\", args()[0]], 5000, 4096) \
         print(r[0]) print(r[1]) }",
    );
    fs::create_dir(project.0.join("allowed")).unwrap();
    fs::create_dir(project.0.join("outside")).unwrap();
    fs::write(project.0.join("allowed/ok.txt"), "hi").unwrap();
    fs::write(project.0.join("outside/secret.txt"), "secret").unwrap();
    for (arg, want) in [("allowed/ok.txt", "hi"), ("outside/secret.txt", "")] {
        let out = execute(
            Command::new(GW)
                .current_dir(&project.0)
                .args([
                    "run",
                    "--allow-fs=allowed",
                    "--allow=process",
                    "--sandbox-os",
                    SOURCE,
                    "--",
                    arg,
                ]),
            true,
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        if want.is_empty() {
            assert!(!stdout.contains("secret"), "{arg}: {out:?}");
            assert!(!stdout.starts_with("0\n"), "{arg}: {out:?}");
        } else {
            assert!(stdout.contains(want), "{arg}: {out:?}");
        }
    }
}
