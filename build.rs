use std::{env, process::Command};

fn main() {
    for path in ["vendor", "runtime", "tools/native.sh"] {
        println!("cargo:rerun-if-changed={path}");
    }
    let target = env::var("TARGET").unwrap();
    assert!(
        matches!(
            target.as_str(),
            "x86_64-unknown-linux-gnu" | "x86_64-unknown-linux-musl"
        ),
        "Gwejh Code v0.1 targets Linux x86-64"
    );
    let out = env::var("OUT_DIR").unwrap();
    let status = Command::new("sh")
        .arg("tools/native.sh")
        .arg(&out)
        .arg(env::var("CARGO_CFG_TARGET_ENV").unwrap())
        .status()
        .expect("cannot start native build");
    assert!(status.success(), "building TinyCC and musl failed");
    println!("cargo:rustc-link-search=native={out}/tcc");
    println!("cargo:rustc-link-lib=static=tcc");
    // On musl these symbols are in libc. Do not pull in the host's libm.a.
    if target.ends_with("-gnu") {
        for lib in ["dl", "m", "pthread"] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
