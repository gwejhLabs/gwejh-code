use std::env::{self, consts::EXE_SUFFIX};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{self, Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const GW: &str = env!("CARGO_BIN_EXE_gw");
const SOURCE: &str = "contoh.gw";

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
    for (source, valid) in [("print(1)", true), ("print(hilang)", false)] {
        let project = Project::new(source);
        let input = fs::File::open(project.0.join(SOURCE)).unwrap();
        execute(Command::new(GW).args(["check", "-"]).stdin(input), valid);
    }
}

#[test]
fn kasir_uses_implicit_main() {
    let project = Project::new(include_str!("../examples/cashier.gw"));
    execute(&mut project.gw("check"), true);
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(out.stdout, b"Total: Rp31000\nGratis ongkir\n");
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
    assert_eq!(out.stdout, b"Terjual: 9\nPenjualan bersih: 6\n");
}

#[test]
fn strings_booleans_and_indexing() {
    let source = r#"
        fn sapa(nama: str) = "Halo, " + nama
        let nama = ["Lia", "Adi"];
        let hadir = [true, false]
        let i = 0
        while i < len(nama) {
            if hadir[i] { print(sapa(nama[i])) } else { print("Absen: " + nama[i]) }
            i = i + 1;
        }
        print(len("é🌱"))
        print("\"teh\"\t\\kopi\n")
        print(str(nama[0] == "Lia") + "/" + str(hadir[1] != false))
    "#;
    assert_eq!(
        run(source),
        "Halo, Lia\nAbsen: Adi\n2\n\"teh\"\t\\kopi\n\ntrue/false\n"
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
        fn catat(n: int) -> int { print(n); return n }
        print(true ? catat(1) : false ? catat(2) : catat(3))
        print(false ? catat(4) : true ? catat(5) : catat(6))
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
        "Terjual: 20\nSisa stok: 6\nPesan lagi: 14\n"
    );
}

#[test]
fn reductions_filter_before_evaluating_the_body() {
    let source = r#"
        fn catat(n: int) -> int { print(n); return n }
        let angka = [3, -1, 0, 4]
        print(sum(catat(x) * 2 for x in angka if x > 0))
        print(min(12 / x for x in angka if x > 0))
        print(max(len(s) for s in ["teh", "kopi"]))
        print(sum(x for x in angka if x > 4))
    "#;
    assert_eq!(run(source), "3\n4\n14\n3\n4\n0\n");
}

#[test]
fn inclusive_cumsum_and_extrema() {
    let source = r#"
        let saldo = cumsum([5, -8, 4])
        for n in saldo { print(n) }
        print(min(saldo))
        print(max(saldo))
        print(min(8, 2))
        print(max(8, 2))
    "#;
    assert_eq!(run(source), "5\n-3\n1\n-3\n5\n2\n8\n");
}

#[test]
fn arguments_run_left_to_right_and_logic_short_circuits() {
    let source = r#"
        fn catat(n: int) -> int {
            print(n)
            return n
        }
        fn beda(a, b: int) -> int = a - b
        print(beda(catat(8), catat(3)))
        print(false && catat(1) == 1)
        print(true || catat(2) == 2)
    "#;
    assert_eq!(run(source), "8\n3\n5\nfalse\ntrue\n");
}

#[test]
fn check_rejects_invalid_programs_with_diagnostics() {
    for source in [
        "print(hilang)",
        "let kosong = []",
        "let campur = [1, false]",
        "let tabel = {}",
        "let a = [1, 2]\na[0] = 3",
        "fn ulang(n: int) = ulang(n)\nprint(ulang(1))",
    ] {
        let project = Project::new(source);
        let out = execute(&mut project.gw("check"), false);
        assert!(!out.stdout.is_empty() || !out.stderr.is_empty(), "{source}");
    }
}

#[test]
fn json_diagnostic_has_location_and_explanation() {
    let project = Project::new("let harga = 42\nprint(harga + false)");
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
    assert!(err.contains("contoh.gw:1:9 R002 division by zero"), "{err}");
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
        "fn naik(n: int) -> int = n + 1\nprint(naik(9223372036854775807))",
        "fn bagi(n: int) -> int = 10 / n\nprint(bagi(0))",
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
        project.0.join("dalam.gw"),
        "fn bonus() = 7\n",
    )
    .unwrap();
    fs::write(
        project.0.join("lib.gw"),
        "import \"dalam.gw\"\nfn kali(a, b: int) = a * b + bonus()\n",
    )
    .unwrap();
    fs::write(
        project.0.join(SOURCE),
        "import \"lib.gw\"\n\
         print(kali(6, 7))\n\
         print(args())\n\
         print(input())\n\
         print(write_file(\"data.txt\", \"halo file\"))\n\
         print(read_file(\"data.txt\"))\n",
    )
    .unwrap();
    let mut cmd = project.gw("run");
    cmd.args(["--", "satu", "dua"]);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(b"masukan\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "49\n[satu, dua]\nmasukan\ntrue\nhalo file\n"
    );
}

#[test]
fn whatsmeow_jid_binary_and_noise_modules() {
    let project = Project::empty();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let source = format!(
        "import \"{}/whatsmeow/binary.gw\"\n\
         import \"{}/whatsmeow/noise.gw\"\n\
         print(wm_jid_user(\"628123:4@s.whatsapp.net\"))\n\
         print(wm_is_group(\"120363@g.us\"))\n\
         let node = wm_node_text(\"message\", [\"id\"], [\"ABC123\"], \"halo\")\n\
         print(wm_node_tag(node))\n\
         print(wm_node_attr(node, \"id\"))\n\
         print(wm_node_content_string(node))\n\
         let a_secret = x25519_secret()\n\
         let b_secret = x25519_secret()\n\
         let a = wm_noise_mix_shared(wm_noise_start(bytes(\"WA\")), a_secret, x25519_public(b_secret))\n\
         let b = wm_noise_mix_shared(wm_noise_start(bytes(\"WA\")), b_secret, x25519_public(a_secret))\n\
         let enc = wm_noise_encrypt(a, 0, bytes(\"rahasia\"))\n\
         print(str(wm_noise_decrypt(b, 0, enc[3])[3]))\n",
        root.display(),
        root.display()
    );
    fs::write(project.0.join(SOURCE), source).unwrap();
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "628123\ntrue\nmessage\nABC123\nhalo\nrahasia\n"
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
        let enc = aes_gcm_encrypt(k, n, bytes("halo"), bytes("aad"))
        let ok = aes_gcm_decrypt_try(k, n, enc, bytes("aad"))
        print(len(ok))
        print(str(ok[0]))
        print(len(aes_gcm_decrypt_try(k, n, enc, bytes("salah"))))
        print(len(aes_gcm_decrypt_try(bytes("x"), n, enc, bytes("aad"))))
        print(len(aes_gcm_decrypt_try(k, bytes("x"), enc, bytes("aad"))))
        print(len(aes_gcm_decrypt_try(k, n, bytes("pendek"), bytes(""))))
        let empty = aes_gcm_decrypt_try(k, n, aes_gcm_encrypt(k, n, bytes(""), bytes("")), bytes(""))
        print(len(empty))
        print(len(empty[0]))
        let iv = unhex("00000000000000000000000000000000")
        let cbc = aes_cbc_encrypt(k, iv, bytes("rahasia123"))
        print(str(aes_cbc_decrypt_try(k, iv, cbc)[0]))
        print(len(aes_cbc_decrypt_try(k, iv, slice(cbc, 0, 15))))
        print(len(aes_cbc_decrypt_try(bytes("x"), iv, cbc)))
        // Corrupt the last block: padding check must fail, not abort.
        let rusak = slice(cbc, 0, len(cbc) - 1) + append(bytes(""), cbc[len(cbc) - 1] ^ 0xff)
        print(len(aes_cbc_decrypt_try(k, iv, rusak)) <= 1)
        print("masih hidup")
    "#;
    assert_eq!(
        run(source),
        "1\nhalo\n0\n0\n0\n0\n1\n0\nrahasia123\n0\n0\ntrue\nmasih hidup\n"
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
         print(write_bytes_atomic(\"data/sub/store.bin\", bytes(\"isi-v1\"), 0o600))\n\
         print(file_mode(\"data/sub/store.bin\"))\n\
         print(read_file(\"data/sub/store.bin\"))\n\
         print(write_bytes_atomic(\"data/sub/store.bin\", bytes(\"isi-v2-panjang\"), 0o640))\n\
         print(file_mode(\"data/sub/store.bin\"))\n\
         print(read_file(\"data/sub/store.bin\"))\n\
         print(chmod_file(\"data/sub/store.bin\", 0o600))\n\
         print(file_mode(\"data/sub/store.bin\"))\n\
         print(rename_file(\"data/sub/store.bin\", \"data/sub/store2.bin\"))\n\
         print(exists(\"data/sub/store.bin\"))\n\
         print(delete_file(\"data/sub/store2.bin\"))\n\
         print(delete_file(\"data/sub/store2.bin\"))\n\
         print(file_mode(\"data/sub/store2.bin\"))\n\
         print(write_file_atomic(\"data/catatan.txt\", \"halo\", 0o644))\n\
         print(read_file(\"data/catatan.txt\"))\n\
         print(write_bytes_atomic(\"tidak-ada/x.bin\", bytes(\"x\"), 0o600))\n\
         print(chmod_file(\"data/catatan.txt\", 99999))\n\
         print(rename_file(\"tidak-ada\", \"data/x\"))\n",
    );
    let out = execute(&mut project.gw("run"), true);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "true\ntrue\ntrue\n384\nisi-v1\ntrue\n416\nisi-v2-panjang\ntrue\n384\n\
         true\nfalse\ntrue\nfalse\n-1\ntrue\nhalo\nfalse\nfalse\nfalse\n"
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
        print(tcp_send(a, bytes("halo-a")))
        print(fd_poll([sa, sb], 1000))
        print(str(tcp_recv_timeout(sa, 64, 0)))
        print(fd_poll_write([b], 1000))
        print(tcp_send_nb(b, bytes("halo-b")))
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
        let mati = tcp_listen(0)
        let port_mati = tcp_port(mati)
        tcp_close(mati)
        print(tcp_connect_timeout("127.0.0.1", port_mati, 500))
        print("selesai")
    "#;
    assert_eq!(
        run(source),
        "true\ntrue\n1\ntrue\n0\ntrue\n0\n6\n[1, 0]\nhalo-a\n[1]\n6\nhalo-b\n\
         1\n0\ntrue\ntrue\ntrue\n0\ntrue\n[]\n-1\nselesai\n"
    );
}

#[test]
fn zlib_gzip_python_vectors_roundtrip_and_recovery() {
    // Hex vectors generated with Python zlib/gzip (level 6/0/9, a
    // named gzip member, and a multi-member gzip stream).
    let source = r#"
        fn flip(b: bytes, i: int) -> bytes =
            slice(b, 0, i) + append(bytes(""), b[i] ^ 0xff) + slice(b, i + 1, len(b))
        let halo = bytes("halo dunia")
        print(hex(zlib_compress(halo)[0]))
        print(hex(zlib_compress(halo, 0)[0]))
        print(hex(zlib_compress(halo, 9)[0]))
        print(hex(gzip_compress(halo)[0]))
        print(hex(zlib_compress(bytes(""))[0]))
        print(hex(gzip_compress(bytes(""))[0]))
        print(str(zlib_decompress(unhex("789ccb48ccc9574829cdcb4c040014f103d6"), 100)[0]))
        print(str(zlib_decompress(unhex("7801010a00f5ff68616c6f2064756e696114f103d6"))[0]))
        print(str(gzip_decompress(unhex("1f8b0808d202964902ff61707073746174652e62696e00cb48ccc9574829cdcb4c0400f2d3246b0a000000"), 100)[0]))
        print(str(gzip_decompress(unhex("1f8b0800000000000203cb48ccc9570000133e3c74050000001f8b08000000000002034b29cdcb4c04003411b23a05000000"), 100)[0]))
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
        let z = zlib_compress(halo)[0]
        print(len(zlib_decompress(flip(z, 5), 100)))
        print(len(zlib_decompress(flip(z, len(z) - 1), 100)))
        print(len(zlib_decompress(slice(z, 0, len(z) - 1), 100)))
        print(len(zlib_decompress(z + bytes("x"), 100)))
        print(len(zlib_decompress(bytes(""), 100)))
        print(len(zlib_decompress(unhex("78bb") + slice(z, 2, len(z)), 100)))
        let g = gzip_compress(halo)[0]
        print(len(gzip_decompress(flip(g, len(g) - 8), 100)))
        print(len(gzip_decompress(flip(g, len(g) - 1), 100)))
        print(len(gzip_decompress(flip(g, 0), 100)))
        print(len(gzip_decompress(slice(g, 0, len(g) - 1), 100)))
        print(len(gzip_decompress(g + bytes("x"), 100)))
        print(len(gzip_decompress(z, 100)))
        print(len(zlib_decompress(g, 100)))
        print(len(zlib_compress(halo, -1)))
        print(len(zlib_compress(halo, 10)))
        print(len(gzip_compress(halo, 99)))
        print("masih hidup")
    "#;
    assert_eq!(
        run(source),
        "789ccb48ccc9574829cdcb4c040014f103d6\n\
         7801010a00f5ff68616c6f2064756e696114f103d6\n\
         78dacb48ccc9574829cdcb4c040014f103d6\n\
         1f8b08000000000000ffcb48ccc9574829cdcb4c0400f2d3246b0a000000\n\
         789c030000000001\n\
         1f8b08000000000000ff03000000000000000000\n\
         halo dunia\nhalo dunia\nhalo dunia\nhalo dunia\n1\n0\n\
         true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n\
         0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n0\n\
         masih hidup\n"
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
            if !arena_reset(mark) { print("reset gagal") }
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
        print(tcp_send(client, bytes("halo")))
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
         true\nfalse\nfalse\nfalse\nState{name: client, total: 2128890}\n4\nhalo\ntrue\n[0]\ntrue\n"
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
            fn greet(prefix: str = "halo") -> str = prefix + " " + self.name
        }
        fn total(...nums: int) -> int = sum(nums)
        fn parse_age(text: str) -> int! {
            let n = parse_int_try(text)
            if len(n) == 0 { return err("bukan angka") }
            return ok(n[0])
        }
        let u = User{name: "Rina", age: 20}
        print(u.greet())
        print(total(1, 2, 3), total(...[4, 5]))
        print("  x " |> trim() |> upper())
        let maybe: int? = none
        print(maybe ?? 42)
        print(Status.Done)
        match Status.Done { case Status.Done { print("selesai") } else { print("belum") } }
        let (num, word) = (1, "satu")
        print(num, word)
        print([x * 2 for x in [1, 2, 3] if x > 1])
        print(regex_find("^\\.([a-z]+) (.+)$", ".menu halo"))
        print(regex_match("(a+)+$", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!"))
        print(split("a,b", ","), sort([3, 1, 2]))
        if ok age = parse_age("33") { print(age) }
        let q = queue_new()
        q.push("satu")
        print(q.pop() ?? "-")
        assert_eq(total(2, 3), 5)
    "#;
    assert_eq!(
        run(source),
        "halo Rina\n6 9\nX\n42\nStatus.Done\nselesai\n1 satu\n[4, 6]\n[.menu halo, menu, halo]\nfalse\n[a, b] [1, 2, 3]\n33\nsatu\n"
    );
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
         print(identity(42), identity(\"halo\"), first([10, 20]))\n\
         let b: Box[int] = Box[int]{value: 5}\n\
         print(b.get(), b.map(fn(x: int) -> str = \"n=\" + str(x)).get())",
    );
    assert_eq!(out, "42 halo 10\n5 n=5\n");
}

#[test]
fn inheritance_interface_trait_dispatch() {
    let out = run(
        "interface Speaker { fn speak() -> str }\n\
         trait Greeter { fn name() -> str\n\
             fn greet() -> str = \"halo, \" + self.name() }\n\
         record Animal implements Speaker, Greeter { label: str,\n\
             fn name() -> str = self.label\n\
             fn speak() -> str = \"...\" }\n\
         record Dog extends Animal { breed: str,\n\
             fn speak() -> str = \"guk\" }\n\
         fn announce(s: Speaker) -> str = s.speak()\n\
         let d = Dog{label: \"Bimo\", breed: \"kampung\"}\n\
         let animals: [Animal] = [d]\n\
         print(d.greet(), announce(d), animals[0].speak())",
    );
    assert_eq!(out, "halo, Bimo guk guk\n");
}

#[test]
fn exceptions_throw_catch_finally() {
    let out = run(
        "fn risky(n: int) -> int {\n\
             if n < 0 { throw \"negatif\" }\n\
             if n == 0 { throw 404 }\n\
             return n * 2 }\n\
         try { print(risky(-1)) } catch (e) { print(\"catch\", e) }\n\
         finally { print(\"finally\") }\n\
         try { risky(0) } catch (code: int) { print(\"kode\", code) }",
    );
    assert_eq!(out, "catch negatif\nfinally\nkode 404\n");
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
         print(text_slug(\"Halo Dunia!\"), text_title(\"gwejh code\"))\n\
         let server = spawn(fn() -> int { return http_serve(18924, fn(m: str, p: str) -> str { return m + \" \" + p }, 1) })\n\
         sleep_ms(200)\n\
         let r = http_get(\"http://127.0.0.1:18924/halo\", 5000)\n\
         if ok text = r { print(http_status(text), http_body(text)) } else { print(\"gagal\") }\n\
         print(await server)",
    );
    assert_eq!(out, "2.5 true 120\n/srv/a.gw a gw\nhalo-dunia Gwejh Code\n200 GET /halo\n1\n");
}

#[test]
fn stdlib_http_router_query_headers() {
    let out = run(
        "import \"std:http\"\n\
         let router = http_router_new()\n\
         print(router.add(\"GET\", \"/halo/:nama\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, p[\"nama\"] + \"/\" + map_get(q, \"kota\", \"?\")) }))\n\
         print(router.add(\"GET\", \"/berkas/*\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, p[\"wildcard\"]) }))\n\
         print(router.add(\"GET\", \"tanpa-slash\", fn(p: {str: str}, q: {str: str}, b: str, h: str) -> HttpReply { return http_reply(200, \"x\") }))\n\
         let a = router.dispatch(\"GET\", \"/halo/rina%20a?kota=bandung+raya&kosong\", \"\", \"\")\n\
         print(a.status, a.body)\n\
         let b = router.dispatch(\"POST\", \"/halo/rina\", \"\", \"\")\n\
         print(b.status, b.body)\n\
         let c = router.dispatch(\"GET\", \"/berkas/a/b.txt\", \"\", \"\")\n\
         print(c.status, c.body)\n\
         let d = router.dispatch(\"GET\", \"/tidak-ada\", \"\", \"\")\n\
         print(d.status)\n\
         print(http_header(\"Host: x\\r\\nX-Trace: abc\\r\\n\\r\\nX-Trace: body\", \"x-trace\"))\n\
         print(len(http_route_match(\"/a/:id\", \"/a/\")))\n\
         let server = spawn(fn() -> int { return router.serve(18926, 2) })\n\
         sleep_ms(200)\n\
         let r = http_get(\"http://127.0.0.1:18926/halo/dewi?kota=surabaya\", 5000)\n\
         if ok text = r { print(http_status(text), http_body(text)) } else { print(\"gagal\") }\n\
         let big = http_post(\"http://127.0.0.1:18926/halo/dewi\", repeat(\"x\", 1048577), \"text/plain\", 5000)\n\
         if ok text = big { print(http_status(text)) } else { print(big) }\n\
         print(await server)",
    );
    assert_eq!(
        out,
        "true\ntrue\nfalse\n200 rina a/bandung raya\n405 method not allowed\n200 a/b.txt\n404\nabc\n0\n200 dewi/surabaya\n413\n2\n"
    );
}

#[test]
fn stdlib_sql_params_and_transaction() {
    let out = run(
        "import \"std:sql\"\n\
         let opened = sql_open(\"uji.db\")\n\
         if ok db = opened {\n\
             print(db.exec(\"CREATE TABLE barang (id INTEGER PRIMARY KEY, nama TEXT, stok INTEGER)\"))\n\
             print(db.tx(fn(tx: SqlDb) -> bool {\n\
                 if !tx.exec_params(\"INSERT INTO barang (nama, stok) VALUES (?, ?)\", [\"kopi'; DROP TABLE barang; --\", \"12\"]) { return false }\n\
                 return tx.exec_params(\"INSERT INTO barang (nama, stok) VALUES (?, ?)\", [\"teh\", \"3\"])\n\
             }), db.last_insert_id())\n\
             print(db.tx(fn(tx: SqlDb) -> bool {\n\
                 tx.exec_params(\"INSERT INTO barang (nama, stok) VALUES (?, ?)\", [\"batal\", \"1\"])\n\
                 return false\n\
             }))\n\
             print(db.query_params(\"SELECT nama, stok FROM barang WHERE stok > ? ORDER BY id\", [\"2\"]))\n\
             print(db.exec_params(\"INSERT INTO barang (nama) VALUES (?, ?)\", [\"salah\"]))\n\
             print(db.query_params(\"SELECT nama FROM barang WHERE nama = ?\", [\"tidak-ada\"]))\n\
             db.close()\n\
         } else { print(\"gagal\") }",
    );
    assert_eq!(
        out,
        "true\ntrue 2\nfalse\n[[kopi'; DROP TABLE barang; --, 12], [teh, 3]]\nfalse\n[]\n"
    );
}

#[test]
fn stdlib_ui_uuid_base32_jsonpath() {
    let out = run(
        "import \"std:ui\"\nimport \"std:uuid\"\nimport \"std:base32\"\nimport \"std:jsonpath\"\n\
         print(ui_table([\"Nama\", \"Stok\"], [[\"kopi\", \"12\"], [\"teh melati\"]]))\n\
         print(ui_select_render(\"Menu\", [\"Kasir\", \"Stok\"], 1))\n\
         print(ui_progress(15, 10, 10), ui_progress(-1, 10, 5), ui_spinner(5))\n\
         let id = uuid_new()\n\
         print(uuid_valid(id), substr(id, 14, 15), uuid_valid(uuid_nil()), uuid_valid(\"bukan-uuid\"))\n\
         print(base32_encode(bytes(\"f\")), base32_encode(bytes(\"fo\")), base32_encode(bytes(\"foo\")), base32_encode(bytes(\"foob\")), base32_encode(bytes(\"fooba\")), base32_encode(bytes(\"foobar\")))\n\
         let decoded = base32_decode(\"MZXW6YTBOI======\")\n\
         print(len(decoded) == 1 ? str(decoded[0]) : \"gagal\", len(base32_decode(\"mzxw6===\")), len(base32_decode(\"MY=====\")), len(base32_decode(\"MY======MY======\")))\n\
         let doc = \"{\\\"toko\\\":{\\\"nama\\\":\\\"Gwejh\\\",\\\"stok\\\":[3,7],\\\"harga rata\\\":12.5,\\\"buka\\\":true}}\"\n\
         print(jsonpath_str(doc, \"$.toko.nama\", \"?\"), jsonpath_int(doc, \"$.toko.stok[1]\", -1), jsonpath_float(doc, \"$.toko[\\\"harga rata\\\"]\", 0.0), jsonpath_bool(doc, \"$.toko.buka\", false))\n\
         print(jsonpath_exists(doc, \"$.toko.alamat\"), jsonpath_str(doc, \"$.toko..nama\", \"cadangan\"), jsonpath_int(doc, \"bukan-path\", -9))",
    );
    assert_eq!(
        out,
        "| Nama       | Stok |\n|------------|------|\n| kopi       | 12   |\n| teh melati |      |\n\
         Menu\n  1. Kasir\n> 2. Stok\n[##########] 100% [-----] 0% /\n\
         true 4 true false\nMY====== MZXQ==== MZXW6=== MZXW6YQ= MZXW6YTB MZXW6YTBOI======\n\
         foobar 0 0 0\nGwejh 7 12.5 true\nfalse cadangan -9\n"
    );
    // ui_choose / ui_confirm read stdin.
    use std::io::Write;
    let project = Project::new(
        "import \"std:ui\"\nprint(ui_choose(\"Menu\", [\"Kasir\", \"Stok\"]))\nprint(ui_confirm(\"Lanjut?\"))\nprint(ui_choose(\"Menu\", [\"Kasir\"]))",
    );
    let mut child = project
        .gw("run")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"2\nya\n9\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("Pilih 1-2: 1\n"), "{text}");
    assert!(text.contains("[y/n] true\n"), "{text}");
    assert!(text.ends_with("Pilih 1-1: -1\n"), "{text}");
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
         print(semver_parse(\"bukan versi\"))\n\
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
        "err(not a semantic version: bukan versi)",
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
        "fn sapa(nama: str) -> str { return \"halo \" + nama }\n\
         let pesan = sapa(\"dunia\")\nprint(pesan)\nprint(len(pesan))\nprint(pesan == \"halo dunia\")",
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
        "let angka = [10, 20, 30]\nprint(len(angka))\nprint(angka[1])\nprint(sum(angka))\n\
         let total = 0\nfor x in angka { total += x }\nprint(total)",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    assert!(wat.contains("$arr_alloc"), "{wat}");
    assert!(wat.contains("$arr_sum"), "{wat}");
}

#[test]
fn wasm_str_arrays() {
    let project = Project::new(
        "fn buat() -> [str] { return [\"kopi\", \"teh\"] }\n\
         fn gabung(xs: [str], pemisah: str) -> str { let out = \"\"\n\
         for x in xs { if len(out) > 0 { out += pemisah }\nout += x }\nreturn out }\n\
         let minuman = buat()\nprint(len(minuman))\nprint(minuman[1])\n\
         for i, nama in minuman { print(i)\nprint(nama) }\n\
         print(gabung(minuman, \"-\"))\nprint(gabung([], \"+\"))\n\
         let hampa: [str] = []\nprint(len(hampa))",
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
        "record Produk { nama: str, harga: float, stok: int = 0, aktif: bool, \
         fn nilai() -> float = self.harga * float(self.stok) }\n\
         fn buat(nama: str) -> Produk { return Produk{nama: nama, harga: 12.5, stok: 4, aktif: true} }\n\
         let p = buat(\"kopi\")\nprint(p.nilai())\nprint(-1.5 * 2.0 + 0.25)\n\
         print(7.5 % 2.0)\nprint(int(9.75))\nprint(float(3) / 2.0)\n\
         let stok = {\"apel\": 10}\nstok[\"apel\"] += 5\nstok[\"mangga\"] = 7\n\
         print(len(stok))\nprint(stok[\"mangga\"])\nprint(map_has(stok, \"apel\"))",
    );
    let out = execute(&mut project.gw("wasm"), true);
    let wat = String::from_utf8(out.stdout).unwrap();
    for needle in [
        "$f64_to_str",
        "f64.mul",
        "f64.convert_i64_s",
        "i64.trunc_f64_s",
        "call $Produk.nilai",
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
        "fn bagi(a: int, b: int) -> int! { if b == 0 { return err(\"bagi nol\") } return ok(a / b) }\n\
         fn tambah(r: int!) -> int! { let n = try r\nreturn ok(n + 1) }\n\
         let baik = bagi(20, 4)\nprint(baik)\nprint(bagi(1, 0))\n\
         if ok n = baik { print(n) } else { print(\"gagal\") }\n\
         print(is_none(bagi(1, 0)))\nprint(unwrap_or(bagi(1, 0), -1))\n\
         print(tambah(baik))\nprint(tambah(bagi(1, 0)))\n\
         print(str(baik == bagi(20, 4)))",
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
         c.set(\"a\", \"satu\", 0)\nc.set(\"b\", \"dua\", 0)\n\
         print(c.get(\"a\", 10))\nc.set(\"c\", \"tiga\", 20)\n\
         print(is_none(c.get(\"b\", 30)))\n\
         print(is_none(c.get(\"a\", 2000)))\n\
         let limit = ratelimit_new(2.0, 1.0)\n\
         print(limit.allow(\"rina\", 0), limit.allow(\"rina\", 0), \
         limit.allow(\"rina\", 0), limit.allow(\"rina\", 1000))\n\
         for line in diff_lines(\"satu\\ndua\", \"satu\\nDUA\") \
         { print(line) }",
    );
    for needle in ["some(satu)", "true\ntrue", "true true false true",
                   "  satu", "- dua", "+ DUA"] {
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
         b.add(\"kopi\")\nb.add(\"teh\")\n\
         print(b.has(\"kopi\"), b.has(\"susu\"), b.count())\n\
         b.clear()\nprint(b.has(\"kopi\"), b.count())\n\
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
        "let skor = [0.5, 1.25, 2.5]\nprint(sum(skor))\n\
         print(skor[1])\nlet tanda = [true, false]\n\
         print(str(tanda[0]))\nfor x in skor { print(x) }",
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
        ("let m = {\"a\": \"b\"}\nprint(len(m))", "{str:str}"),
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
    let source = "record Produk { nama: str, harga: float, \
         stok: {str: int}, skor: [float] = [1.5, 2.0], \
         cadangan: float? = none }\n\
         print(1.5)\nprint(2.0)\nprint(0.1 + 0.2)\n\
         print(1.0e15)\nprint(0.00001)\nprint(1.0 / 0.0)\n\
         print(0.0 / 0.0)\nprint(str(1.5) + \"!\")\n\
         let stok = {\"a\": 1, \"b\": 2}\nprint(stok)\n\
         stok[\"a\"] = 9\nstok[\"c\"] = 3\nprint(stok)\n\
         print(str(map_del(stok, \"a\")))\nstok[\"a\"] = 7\n\
         print(str(stok))\nlet kosong: {str: int} = {}\n\
         print(kosong)\nprint([1.5, 2.0, 0.1 + 0.2])\n\
         print([[1.5], []])\nprint([stok, kosong])\n\
         let mungkin: float? = 1.5\nprint(mungkin)\n\
         let daftar: [float?] = [1.5, none]\nprint(daftar)\n\
         let mungkin_map: {str: int}? = stok\nprint(mungkin_map)\n\
         let hasil: float! = ok(2.0)\nprint(hasil)\n\
         print([hasil, err(\"gagal\")])\n\
         let hasil_map: {str: int}! = ok(stok)\nprint(hasil_map)\n\
         let p = Produk{nama: \"kopi\", harga: 2.0, stok: stok, \
         cadangan: 0.5}\nprint(p)\nprint([p])";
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
         ok(2.0)\n[[2.0], [gagal, gagal]]\n\
         ok({b: 2, c: 3, a: 7})\n\
         Produk{nama: kopi, harga: 2.0, \
         stok: {b: 2, c: 3, a: 7}, skor: [1.5, 2.0], \
         cadangan: [0.5]}\n\
         [Produk{nama: kopi, harga: 2.0, \
         stok: {b: 2, c: 3, a: 7}, skor: [1.5, 2.0], \
         cadangan: [0.5]}]\n"
    );
}

#[test]
fn wasm_nested_optional_result_arrays() {
    // Nested arrays, [int?]/[int!], a record holding them, and
    // optionals/results holding arrays or a record all emit WAT;
    // examples/wasm8.gw is the byte-identical native/Wasm run.
    let project = Project::new(
        "enum Status { Pending, Done }\n\
         record Produk { nama: str, stok: int = 0 }\n\
         record Gudang { utama: Produk?, cadangan: Produk!, \
         rak: [[int]] = [[1, 2], []], skor: [int?] = [none, 4], \
         hasil: [int!] }\n\
         fn total(xs: [[int]] = [[10], [20, 30]]) -> int { let t = 0\n\
         for row in xs { t += sum(row) }\nreturn t }\n\
         let matriks = [[1, 2], [3], []]\nprint(matriks)\n\
         print(total())\nprint(total(matriks))\n\
         print(append(matriks, [4])[3][0])\n\
         let mungkin: [int?] = [1, none, 3]\nprint(mungkin)\n\
         print(mungkin[1] ?? -1)\nprint(append(mungkin, none)[3] ?? -1)\n\
         print(append(mungkin, 7)[3] ?? -1)\n\
         let hasil: [int!] = [ok(10), err(\"gagal\")]\nprint(hasil)\n\
         print(append(hasil, err(\"lagi\"))[2])\n\
         let langsung = [ok(1), err(\"x\")]\nprint(langsung[1])\n\
         let status: [Status?] = [Status.Done, none]\nprint(status)\n\
         let g = Gudang{utama: Produk{nama: \"kopi\", stok: 4}, \
         cadangan: ok(Produk{nama: \"teh\"}), hasil: [ok(5)]}\n\
         print(g.utama?.nama ?? \"-\")\nprint(g.rak[0][1])\n\
         print(g.skor[1] ?? -1)\nprint(g.hasil[0])\n\
         let rak: [[int]]? = [[5, 6], [7]]\nprint(rak)\n\
         if let rows = rak { print(rows[1][0]) }\n\
         let skor: [int?]? = [1, none]\nprint(skor)\n\
         let rak_hasil: [[int]]! = ok([[8]])\nprint(rak_hasil)\n\
         let skor_hasil: [int!]! = ok([ok(3), err(\"e\")])\n\
         print(skor_hasil)\n\
         let produk: Produk? = Produk{nama: \"susu\", stok: 3}\n\
         print(produk)\n\
         let produk_hasil: Produk! = ok(Produk{nama: \"gula\"})\n\
         print(produk_hasil)\n\
         let daftar: [Produk?] = [Produk{nama: \"kopi\"}, none]\n\
         print(daftar)\n\
         let sama: [int?] = [1, none, 3]\n\
         print(str(mungkin == sama))\n\
         print(str(matriks == [[1, 2], [3], []]))",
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
        "[[10], [gagal, gagal]]",
        "[[1], []]",
        "some([[5, 6], [7]])",
        "some([[1], []])",
        "ok([[8]])",
        "ok([[3], [e, e]])",
        "some(Produk{nama: susu, stok: 3})",
        "ok(Produk{nama: gula, stok: 0})",
        "[[Produk{nama: kopi, stok: 0}], []]",
    ] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
    // A self-containing record print, slices, spread,
    // comprehensions, and map values other than int still
    // error by name. (Containers holding a float or a map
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
            "let m: {str: [int]} = {\"a\": [1]}\nprint(m[\"a\"][0])",
            "{str:[int]}",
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
         print(hash_hex(\"halo\"), hash_bucket(\"halo\", 16), \
         hash_bucket(\"halo\", 0))\n\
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
        "cfbebd9f 15 0",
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
         fuzzy_distance(\"kopi\", \"kopi\"), fuzzy_distance(\"\", \"teh\"))\n\
         print(fuzzy_similarity(\"kopi\", \"kopi\"), \
         fuzzy_similarity(\"\", \"\"), fuzzy_similarity(\"abc\", \"xyz\"))\n\
         let menu = [\"kopi\", \"teh\", \"susu\", \"gula\", \"kopiah\"]\n\
         print(fuzzy_closest(\"kopu\", menu), fuzzy_closest(\"kopu\", []))\n\
         print(fuzzy_matches(\"kopu\", menu, 2))\n\
         print(fuzzy_matches(\"kopu\", menu, 0), \
         fuzzy_matches(\"kopu\", menu, -1))\n\
         print(glob_match(\"*.gw\", \"main.gw\"), glob_match(\"*.gw\", \"main.rs\"))\n\
         print(glob_match(\"kop?\", \"kopi\"), glob_match(\"kop?\", \"kop\"))\n\
         print(glob_match(\"[a-z]*.txt\", \"catatan.txt\"), \
         glob_match(\"[!a-z]*\", \"9lives\"), glob_match(\"[0-9][0-9]\", \"42\"))\n\
         print(glob_match(\"a\\\\*b\", \"a*b\"), glob_match(\"a\\\\*b\", \"axb\"))\n\
         print(glob_match(\"*\", \"\"), glob_match(\"\", \"\"), glob_match(\"[\", \"[\"))\n\
         print(glob_filter(\"*.gw\", [\"main.gw\", \"lib.rs\", \"cek.gw\"]))\n\
         print(glob_any([\"*.md\", \"*.txt\"], \"README.md\"), \
         glob_any([\"*.md\", \"*.txt\"], \"main.gw\"))\n\
         print(glob_escape(\"a*b?[x]\"), \
         glob_match(glob_escape(\"a*b?[x]\"), \"a*b?[x]\"))",
    );
    for needle in [
        "3 0 3",
        "1.0 1.0 0.0",
        "some(kopi) none",
        "[kopi]",
        "[] []",
        "true false",
        "true true true",
        "[main.gw, cek.gw]",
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
    let source = "record Skor { nama: str, nilai: {str: float}, \
         cadangan: {str: float} = {\"awal\": 0.5}, \
         fn ambil(kunci: str) -> float = \
         map_get(self.nilai, kunci, -1.0) }\n\
         fn buat() -> {str: float} { return {\"x\": 1.5, \"y\": 2.0} }\n\
         fn total(nilai: {str: float}) -> float { let acc = 0.0\n\
         for kunci in nilai { acc += nilai[kunci] }\nreturn acc }\n\
         let nilai = {\"a\": 1.5, \"b\": 2.0}\nprint(nilai)\n\
         print(str(nilai) + \"!\")\nprint(nilai[\"a\"] + nilai[\"b\"])\n\
         nilai[\"a\"] = 9.25\nnilai[\"c\"] = 0.1 + 0.2\nprint(nilai)\n\
         nilai[\"a\"] += 0.75\nprint(nilai[\"a\"])\n\
         print(map_get(nilai, \"b\", 99.0))\n\
         print(map_get(nilai, \"z\", 99.0))\n\
         print(str(map_has(nilai, \"c\")) + \" \" + \
         str(\"c\" in nilai) + \" \" + str(\"z\" in nilai))\n\
         print(str(map_del(nilai, \"a\")))\nprint(nilai)\n\
         nilai[\"a\"] = 7.5\nprint(nilai)\nprint(len(nilai))\n\
         print(map_values(nilai))\nprint(sum(map_values(nilai)))\n\
         print(map_merge({\"a\": 1.5, \"b\": 2.0}, \
         {\"b\": 9.5, \"c\": 3.5}))\nprint(total(nilai))\n\
         for kunci in nilai { print(kunci + \"=\" + \
         str(nilai[kunci])) }\n\
         let kosong: {str: float} = {}\nprint(kosong)\n\
         print(len(kosong))\nprint(buat())\nprint(total(kosong))\n\
         print([nilai, kosong])\nprint(append([kosong], nilai))\n\
         let mungkin: {str: float}? = nilai\nprint(mungkin)\n\
         let kosong_mungkin: {str: float}? = none\n\
         print(kosong_mungkin)\n\
         let daftar: [{str: float}?] = [nilai, none]\nprint(daftar)\n\
         let hasil: {str: float}! = ok(nilai)\nprint(hasil)\n\
         let gagal: {str: float}! = err(\"kosong\")\nprint(gagal)\n\
         let s = Skor{nama: \"kopi\", nilai: nilai}\nprint(s)\n\
         print(s.ambil(\"b\"))\nprint(s.ambil(\"z\"))\nprint([s])\n\
         s.nilai[\"baru\"] = 4.5\nprint(s.nilai)\nprint(s.cadangan)\n\
         map_clear(s.cadangan)\nprint(s.cadangan)";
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
         ok({b: 2.0, c: 0.3, a: 7.5})\nerr(kosong)\n\
         Skor{nama: kopi, nilai: {b: 2.0, c: 0.3, a: 7.5}, \
         cadangan: {awal: 0.5}}\n2.0\n-1.0\n\
         [Skor{nama: kopi, nilai: {b: 2.0, c: 0.3, a: 7.5}, \
         cadangan: {awal: 0.5}}]\n\
         {b: 2.0, c: 0.3, a: 7.5, baru: 4.5}\n{awal: 0.5}\n{}\n"
    );
    // Mixed and unsupported map values still error by name.
    for (source, needle) in [
        ("let m = {\"a\": 1.5, \"b\": 2}\nprint(m)", "mixes float and int"),
        ("let m = {\"a\": \"b\"}\nprint(len(m))", "{str:str}"),
        ("let m: {str: bool} = {\"a\": true}\nprint(len(m))", "{str:bool}"),
    ] {
        let bad = Project::new(source);
        let out = execute(&mut bad.gw("wasm"), false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{source:?}: {err}");
    }
}
