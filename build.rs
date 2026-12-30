use std::{env, process::Command};

fn main() {
    for path in ["vendor", "runtime", "tools/native.sh"] {
        println!("cargo:rerun-if-changed={path}");
    }
    let target = env::var("TARGET").unwrap();
    // Only Linux x86-64 embeds TinyCC + a static musl runtime object.
    // Every other target builds the frontend (check/fmt/lsp/wasm/
    // emit-c/ast/signatures/guide/pkg) with no native payload:
    // macOS and other Unix hosts compile programs with the system cc
    // at run/build time (see src/backend.rs), and Windows reports a
    // clear E_BUILD for run/build/test/eval instead of linking a
    // POSIX runtime it cannot execute.
    let native = matches!(
        target.as_str(),
        "x86_64-unknown-linux-gnu" | "x86_64-unknown-linux-musl"
    );
    if !native {
        return;
    }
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
