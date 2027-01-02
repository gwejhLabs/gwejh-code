#!/bin/sh
# Build gwc from the checked-in C seed, with no Rust anywhere.
#
# Usage: sh selfhost/seed-build.sh [OUTPUT]
#            [--payload | --no-payload]
#        sh selfhost/seed-build.sh [OUTPUT] --no-cc
#            [--payload-dir DIR | --from-gwc GWC]
#            [--payload | --no-payload]
#        (default OUTPUT: ./gwc; the payload is embedded
#        by default where it can be, see below)
#
# Two bootstrap compilers, same proof either way:
#
#   System cc (default when one is on PATH): $CC (default
#   cc) compiles the seed C, and the gwc built from it
#   self-builds through that same cc.
#
#   Payload TinyCC (--no-cc, or automatically when no cc is
#   on PATH and a payload is discoverable): the TinyCC/musl
#   payload (selfhost/payload-build.sh) compiles the seed C
#   with the same flags gwc itself uses on its payload
#   pathway, and the gwc built from it self-builds through
#   that payload ($GW_GWC_PAYLOAD), so no system cc is
#   invoked at any point: failing cc/gcc/clang shims sit
#   first on PATH for the whole run to prove it. The payload
#   comes from --payload-dir DIR, else $GW_SEED_PAYLOAD,
#   else $GW_GWC_PAYLOAD, else a companion ./gwc-payload/
#   beside this checkout's root; --from-gwc GWC instead
#   extracts the payload embedded in an existing gwc (the
#   release gwc-seed file, say) with
#   selfhost/payload-extract.sh and implies --no-cc. A
#   payload directory must carry MANIFEST.sha256 and verify
#   against it before its tcc runs. Honestly scoped: the
#   payload itself is built once with a system cc from
#   vendor/ (payload-build.sh, Linux x86-64), or taken from
#   a release gwc that already embeds it; --no-cc retires
#   the cc from every bootstrap after that first payload
#   exists, it does not conjure a compiler from nothing.
#
# The TinyCC/musl payload is embedded into OUTPUT itself
# by default (selfhost/payload-embed.sh appends the
# payload archive after the ELF), so the plain seed build
# no longer produces a gwc that needs a companion
# gwc-payload/ or a system cc at use time. A lone copy of
# the result in an empty directory must then run and
# --static-build the fixture with failing cc/gcc/clang
# shims first on PATH: build/run through the embedded
# payload need no system cc and nothing beside gwc at use
# time. In cc mode the payload is built first
# (payload-build.sh; needs cc, make, and tar once, here on
# the packager's machine); in --no-cc mode the payload that
# bootstrapped the build is embedded as-is, so the whole
# run needs no cc. The default is automatic, not forced:
# off Linux x86-64 (the payload's only proven platform),
# with GW_NO_PAYLOAD set, or when a tool payload-build.sh
# needs is missing in cc mode, the build says so and
# produces the plain gwc, which falls back to a companion
# gwc-payload/ beside it, then a system cc. --payload
# forces the embed (and fails if it cannot), --no-payload
# forces the plain gwc. Linking libtcc into gwc instead
# would not remove the extracted files -- libtcc takes
# headers, crt objects, and archives as pathnames -- and
# would break this cc-only seed build, so the verified
# appended archive plus manifest-checked cache extraction
# stays the mechanism; only its default changed.
#
# gzip is optional too: the seed is decompressed with gzip
# when present, else python3, else perl, and the result
# must match the checked-in SHA-256 either way (a gzip that
# fails also falls through to the other decompressors).
# payload-embed.sh likewise archives with GNU tar + gzip
# when present, else python3. Building a payload from
# vendor/ still needs tar with gzip/bzip2 once.
#
# The seed (selfhost/seed/gwc-seed.c.gz) is the C that gwc emits
# for selfhost/gwc.gw, stored gzip-compressed with SHA-256 sums
# for both the compressed and the plain form; see
# selfhost/seed/README.md for provenance and the trust model.
# This script is the official bootstrap and the release path
# for the seed-built gwc artifact:
#
#   1. Verify both SHA-256 sums, decompress the seed.
#   2. Build gwc-seed from the seed C with the bootstrap
#      compiler above. That, plus a SHA-256 tool, is the
#      whole toolchain: no cargo, no rustc, no ./gw. Failing
#      shims for gw/cargo/rustc/rustup sit first on PATH for
#      the whole run, like check-native.sh, so any Rust
#      invocation fails the build loudly instead of silently
#      becoming a dependency again. In --no-cc mode failing
#      cc shims join them, and $CC/$GW_MUSL_CC are unset so
#      gwc's own backend order cannot pick a system cc; in
#      cc mode $GW_GWC_PAYLOAD is unset so the self-build
#      really goes through the cc being proven.
#   3. gwc-seed checks selfhost/gwc.gw and emits it; the
#      emitted C must be byte-identical to the seed C. This
#      is the fixed point, and it also proves the seed still
#      matches the .gw sources in this tree: change gwc.gw or
#      anything it imports without refreshing the seed (see
#      update-seed.sh) and this step fails.
#   4. gwc-seed builds selfhost/gwc.gw itself (check + emit +
#      compile in one process, --compiler-entry so the new
#      gwc scrubs an inherited GW_SANDBOX_ALLOW marker
#      instead of being sandboxed by its parent program's
#      grant, like gw; the seed compile defines
#      GW_COMPILER_ENTRY for gwc-seed the same way) into
#      the new gwc; the new gwc checks gwc.gw and emits it byte-identically to the
#      seed again.
#   5. The new gwc checks, builds, and runs
#      selfhost/fixture.gw (expected output 12503).
#   6. When the payload is embedded (the default on Linux
#      x86-64, or --payload): a lone copy in an empty
#      directory runs and --static-builds the fixture
#      through the embedded payload with failing cc shims.
#
# Only then is OUTPUT replaced (copy to a sibling temporary,
# then rename), so a failed run leaves a previous OUTPUT
# untouched.
#
# What this does not give you: gwc is not the Rust `gw`.
# With --no-payload, or where the automatic embed cannot
# run (off Linux x86-64, GW_NO_PAYLOAD set, payload tools
# missing), OUTPUT carries no embedded TinyCC/musl
# payload, so its build/run need a companion gwc-payload/
# beside it or a system cc at use time, not just at
# bootstrap time; embedded, the single OUTPUT file needs
# neither. Its checker/emitter/Wasm stages are the
# selfhost subsets. The Rust gw stays
# the release binary for the platforms that need those; the
# seed retires Rust from producing a first gwc, which is the
# step that used to require it. The emitted GC runtime's
# stack/data root scans are guarded per platform
# (pthread_getattr_np + __data_start/_end on Linux,
# pthread_get_stackaddr_np + getsectdata on macOS,
# GetCurrentThreadStackLimits + writable PE sections on
# Windows), and stages 1-4 of the Windows port
# (selfhost/WINDOWS.md) made the emitted runtime itself
# build and run on Windows: the seed C cross-links into
# gwc.exe and re-emits itself byte-identically under Wine.
# What is still runner-pending is the native leg: this
# script under Git Bash/MSYS2 with the runner's MinGW gcc
# (the seed-windows CI job), which is the proof a Windows
# gwc-seed release archive waits for. On Windows the build
# is always the plain gwc.exe -- no embedded or companion
# payload, --payload and --no-cc refuse by name -- so its
# build/run use a system cc (MinGW-w64 gcc by default,
# clang through $CC; MSVC cl is not supported), at
# bootstrap time and at use time alike. The --no-cc
# payload pathway is Linux x86-64 only, like the payload.
#
# Bounds: every command runs under timeout + nice where
# GNU timeout exists (gtimeout accepted; stock macOS has
# neither, so there commands run under nice only, with a
# warning), like the other selfhost scripts.
# GW_SEED_TIMEOUT_S bounds each
# command (default 900; a self-emit takes about a minute on
# the lab VPS, the whole script a few minutes; a payload
# TinyCC gwc is unoptimized, so --no-cc runs slower).
# GW_SEED_CFLAGS overrides the seed compile flags in cc
# mode (default -O1; ignored with a note in --no-cc mode,
# TinyCC has no optimizer flags to give). -w is always
# passed to a system cc: the generated C is warning-noisy
# by construction (int/pointer conversions in the array
# helpers) and the warnings would bury the build log; the
# fixed-point and fixture checks below are the correctness
# gate, not -Wall.
set -eu
cd "$(dirname "$0")/.."

fail() { echo "seed-build FAIL: $*" >&2; exit 1; }

out=""
payload_mode=auto
want_payload=0
no_cc=0
payload_dir=""
from_gwc=""
while [ $# -gt 0 ]; do
    case $1 in
        --payload)
            [ "$payload_mode" != no ] || fail \
                "--payload and --no-payload cannot be combined"
            payload_mode=yes
            ;;
        --no-payload)
            [ "$payload_mode" != yes ] || fail \
                "--payload and --no-payload cannot be combined"
            payload_mode=no
            ;;
        --no-cc) no_cc=1 ;;
        --payload-dir)
            [ $# -ge 2 ] || fail "--payload-dir needs a directory"
            payload_dir=$2
            shift
            ;;
        --payload-dir=*) payload_dir=${1#--payload-dir=} ;;
        --from-gwc)
            [ $# -ge 2 ] || fail "--from-gwc needs a gwc path"
            from_gwc=$2
            shift
            ;;
        --from-gwc=*) from_gwc=${1#--from-gwc=} ;;
        -*)
            echo "seed-build FAIL: unknown argument '$1'" >&2
            echo "usage: sh selfhost/seed-build.sh [OUTPUT]" >&2
            echo "  [--payload | --no-payload] [--no-cc]" >&2
            echo "  [--payload-dir DIR] [--from-gwc GWC]" >&2
            exit 2
            ;;
        *)
            [ -z "$out" ] || fail "too many arguments"
            out=$1
            ;;
    esac
    shift
done
out=${out:-./gwc}
case $out in
    /*) ;;
    *) out=$(pwd)/$out ;;
esac
[ ! -d "$out" ] || fail "output '$out' is a directory"
[ -d "$(dirname "$out")" ] || \
    fail "output directory '$(dirname "$out")' does not exist"
if [ -n "$payload_dir" ]; then
    case $payload_dir in
        /*) ;;
        *) payload_dir=$(pwd)/$payload_dir ;;
    esac
fi
if [ -n "$from_gwc" ]; then
    case $from_gwc in
        /*) ;;
        *) from_gwc=$(pwd)/$from_gwc ;;
    esac
    [ -f "$from_gwc" ] || fail "--from-gwc '$from_gwc' is not a file"
    # Extracting an embedded payload is the no-cc bootstrap;
    # asking for both a payload directory and a gwc to take
    # one from is a contradiction, not a choice to guess at.
    [ -z "$payload_dir" ] || \
        fail "--payload-dir and --from-gwc cannot be combined"
    no_cc=1
fi
if [ "$no_cc" = 1 ] && [ -n "${GW_NO_PAYLOAD:-}" ]; then
    fail "GW_NO_PAYLOAD is set but --no-cc bootstraps through" \
        "the payload; unset GW_NO_PAYLOAD"
fi
if [ "$payload_mode" = yes ] && [ -n "${GW_NO_PAYLOAD:-}" ]; then
    fail "GW_NO_PAYLOAD is set but --payload embeds one;" \
        "unset GW_NO_PAYLOAD or pass --no-payload"
fi

# Native Windows (Git Bash/MSYS2, uname MINGW*/MSYS*):
# stages 1-4 of the port (selfhost/WINDOWS.md) made the
# emitted runtime build and run there, and the seed C
# cross-links into a gwc.exe that re-emits the seed
# byte-identically under Wine, so the plain seed build is
# attempted natively instead of refused. It stays plain:
# the TinyCC/musl payload is Linux x86-64, so --payload,
# --no-cc, and --from-gwc refuse by name here rather than
# failing deep inside a payload build, and the gwc.exe
# produced builds/runs through a system cc (MinGW-w64 gcc
# by default, clang through $CC) at use time too. There is
# no Windows payload yet; selfhost/WINDOWS.md records why
# a TinyCC one is not a drop-in. MSVC cl is not supported,
# as everywhere in this project. The output gains the
# .exe suffix Windows runs executables by, when the caller
# did not spell it. Cygwin is not gated: its POSIX layer
# may well build the seed, unproven, as a Cygwin binary.
windows_host=0
exe_suffix=""
case $(uname -s 2>/dev/null || echo unknown) in
    MINGW*|MSYS*)
        windows_host=1
        exe_suffix=.exe
        [ "$payload_mode" != yes ] || fail \
            "--payload embeds the TinyCC/musl payload," \
            "which is Linux x86-64 only; on Windows build" \
            "the plain gwc.exe (--no-payload, the default" \
            "there), whose build/run use a system cc" \
            "(MinGW-w64 gcc or clang)"
        [ -z "$from_gwc" ] || fail \
            "--from-gwc extracts the TinyCC/musl payload" \
            "embedded in a Linux gwc; there is no Windows" \
            "payload to extract or bootstrap through --" \
            "build the plain gwc.exe with a system cc" \
            "(MinGW-w64 gcc by default, or set CC)"
        [ "$no_cc" = 0 ] || fail \
            "--no-cc bootstraps through the TinyCC/musl" \
            "payload, which is Linux x86-64 only; on" \
            "Windows bootstrap with a system cc" \
            "(MinGW-w64 gcc by default, or set CC)"
        case $out in
            *.exe) ;;
            *)
                echo "note: Windows output is $out.exe" >&2
                out=$out.exe
                ;;
        esac
        if [ -n "${GW_SEED_ALLOW_WINDOWS:-}" ]; then
            echo "note: GW_SEED_ALLOW_WINDOWS is no longer" >&2
            echo "  needed; the native Windows seed build" >&2
            echo "  is attempted by default" >&2
        fi
        ;;
    CYGWIN*)
        echo "note: Cygwin POSIX layer; a seed build there" >&2
        echo "  is plausible but not runner-proven" >&2
        ;;
esac

timeout_s=${GW_SEED_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_SEED_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_SEED_TIMEOUT_S must be positive"

# The gwc-seed/gwc-new check of gwc.gw spawns its checker
# subprocess under GW_DRIVER_TIMEOUT_MS (default 120 s);
# a TinyCC-built, unoptimized gwc-seed on a loaded box can
# exceed that checking the full gwc.gw, so align the inner
# budget with this script's per-command bound unless the
# caller set one explicitly.
if [ -z "${GW_DRIVER_TIMEOUT_MS:-}" ]; then
    GW_DRIVER_TIMEOUT_MS=$((timeout_s * 1000))
    export GW_DRIVER_TIMEOUT_MS
fi

# GNU timeout bounds every command where it exists (Linux,
# Git Bash); stock macOS has none, so gtimeout (coreutils)
# is accepted and, failing both, commands run under nice
# only with a loud warning instead of not running at all.
timeout_cmd=""
if command -v timeout > /dev/null 2>&1; then
    timeout_cmd=timeout
elif command -v gtimeout > /dev/null 2>&1; then
    timeout_cmd=gtimeout
else
    echo "warning: no timeout/gtimeout on PATH; commands" >&2
    echo "  run unbounded under nice (stock macOS)" >&2
fi

# nice is present on Linux, macOS, and Git Bash, but a
# minimal bootstrap PATH may lack it; degrade to timeout
# only, then to a plain run, instead of not running at all.
nice_cmd=""
if command -v nice > /dev/null 2>&1; then
    nice_cmd="nice -n 10"
fi

run_bounded() {
    # $nice_cmd is intentionally word-split (empty, or the
    # two words nice -n 10).
    # shellcheck disable=SC2086
    if [ -n "$timeout_cmd" ]; then
        "$timeout_cmd" -k 5 "$timeout_s" $nice_cmd "$@"
    elif [ -n "$nice_cmd" ]; then
        $nice_cmd "$@"
    else
        "$@"
    fi
}

sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum > /dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "no SHA-256 tool found (need sha256sum or shasum)"
    fi
}

# sha_matches FILE SUMFILE: first field of SUMFILE is the
# hash. Predicate form, so the decompress fallbacks below
# can try the next tool instead of dying on the first.
sha_matches() {
    want=$(awk 'NR == 1 {print $1}' "$2")
    case $want in
        *[!0-9a-f]*|'') fail "malformed SHA-256 in $2" ;;
    esac
    [ "${#want}" -eq 64 ] || fail "malformed SHA-256 in $2"
    [ "$(sha256_of "$1")" = "$want" ]
}

verify_sum() {
    sha_matches "$1" "$2" || \
        fail "SHA-256 mismatch for $1 (want $(awk 'NR == 1 {print $1}' "$2"))"
    echo "sha256 ok: $1 $(sha256_of "$1")"
}

# Payload discovery, in order: the explicit flag, the two
# environment names, a companion beside the checkout root.
# Prints the candidate or nothing; validation is separate,
# so a named-but-broken payload fails loudly below instead
# of being skipped for a later candidate.
discover_payload() {
    if [ -n "$payload_dir" ]; then
        printf '%s\n' "$payload_dir"
    elif [ -n "${GW_SEED_PAYLOAD:-}" ]; then
        printf '%s\n' "$GW_SEED_PAYLOAD"
    elif [ -n "${GW_GWC_PAYLOAD:-}" ]; then
        printf '%s\n' "$GW_GWC_PAYLOAD"
    elif [ -d "$(pwd)/gwc-payload" ]; then
        printf '%s\n' "$(pwd)/gwc-payload"
    fi
}

# A payload the bootstrap may execute: the shape gwc itself
# requires (gwc_payload_valid in selfhost/gwc.gw), plus an
# executable tcc and a MANIFEST.sha256 that verifies. The
# manifest is not optional here even though gwc tolerates a
# companion without one: this script is about to run that
# tcc as the bootstrap compiler, so every payload byte is
# hashed first, the same contract payload-embed.sh and the
# embedded cache already enforce.
validate_payload() {
    pay=$1
    [ -d "$pay" ] || fail "payload '$pay' is not a directory" \
        "(build one with: sh selfhost/payload-build.sh" \
        "./gwc-payload, or pass --from-gwc RELEASE_GWC)"
    for f in bin/tcc include/gw-tcc-compat.h lib/crt1.o \
            lib/crti.o lib/crtn.o lib/libc.a \
            lib/tcc/libtcc1.a MANIFEST.sha256; do
        [ -f "$pay/$f" ] || fail "payload '$pay' is missing $f" \
            "(rebuild it with selfhost/payload-build.sh)"
    done
    [ -x "$pay/bin/tcc" ] || fail "payload tcc '$pay/bin/tcc'" \
        "is not executable"
    if command -v sha256sum > /dev/null 2>&1; then
        (cd "$pay" && run_bounded sha256sum -c \
            MANIFEST.sha256 > /dev/null) \
            || fail "payload '$pay' does not verify against" \
                "its MANIFEST.sha256 (rebuild it with" \
                "selfhost/payload-build.sh)"
    elif command -v shasum > /dev/null 2>&1; then
        (cd "$pay" && run_bounded shasum -a 256 -c \
            MANIFEST.sha256 > /dev/null) \
            || fail "payload '$pay' does not verify against" \
                "its MANIFEST.sha256 (rebuild it with" \
                "selfhost/payload-build.sh)"
    else
        fail "no SHA-256 tool found (need sha256sum or shasum)"
    fi
    echo "payload ok: $pay (MANIFEST.sha256 verified)"
}

# Bootstrap compiler selection. An explicit $CC is respected:
# if it names a missing compiler the run fails naming it,
# rather than silently switching compilers. With no $CC and
# no cc on PATH, a discoverable payload takes over, which
# is the --no-cc path without the flag.
cc=${CC:-cc}
if [ "$windows_host" = 1 ] && [ -z "${CC:-}" ]; then
    # Git Bash has no cc; MinGW-w64 provides gcc, the same
    # default gwc itself picks on Windows.
    cc=gcc
fi
if [ "$windows_host" = 1 ]; then
    case $cc in
        cl|cl.exe|*/cl|*/cl.exe)
            fail "MSVC cl is not supported for the seed" \
                "build; use MinGW-w64 gcc (the default) or" \
                "clang through CC"
            ;;
    esac
fi
use_payload=0
payload=""
if [ "$no_cc" = 1 ]; then
    use_payload=1
elif command -v "$cc" > /dev/null 2>&1; then
    use_payload=0
elif [ -n "${CC:-}" ]; then
    fail "cc '$cc' (from \$CC) not found on PATH;" \
        "fix CC or bootstrap with --no-cc and a payload"
else
    payload=$(discover_payload)
    if [ -n "$payload" ] || [ -n "$from_gwc" ]; then
        use_payload=1
        echo "note: no cc on PATH; bootstrapping through" \
            "the TinyCC/musl payload instead"
    else
        fail "cc '$cc' not found on PATH (set CC, or" \
            "bootstrap with --no-cc --payload-dir DIR /" \
            "--from-gwc GWC; see selfhost/seed/README.md)"
    fi
fi
if [ "$use_payload" = 1 ] && [ -z "$from_gwc" ]; then
    payload=$(discover_payload)
    [ -n "$payload" ] || fail "--no-cc needs a TinyCC/musl" \
        "payload: pass --payload-dir DIR, set" \
        "GW_SEED_PAYLOAD, keep ./gwc-payload beside the" \
        "checkout, or pass --from-gwc GWC to extract the" \
        "payload embedded in an existing gwc"
    case $payload in
        /*) ;;
        *) payload=$(pwd)/$payload ;;
    esac
    validate_payload "$payload"
fi

# Embed decision. --payload forces it, --no-payload forces
# the plain gwc, and the default embeds wherever the
# payload is proven and buildable: Linux x86-64, and in cc
# mode every tool payload-build.sh needs (its own list,
# plus bzip2 for the vendored TinyCC archive). Anything
# else is a plain build with the reason named, never a
# silent one, so `make seed` on macOS or arm64 still works
# and a Linux x86-64 build that came out plain says why.
case $payload_mode in
    yes) want_payload=1 ;;
    no) want_payload=0 ;;
    auto)
        want_payload=1
        if [ -n "${GW_NO_PAYLOAD:-}" ]; then
            want_payload=0
            echo "note: GW_NO_PAYLOAD is set; building the"
            echo "  plain gwc (companion gwc-payload/ or a"
            echo "  system cc at use time)"
        elif [ "$windows_host" = 1 ]; then
            want_payload=0
            echo "note: no Windows payload exists yet (the"
            echo "  TinyCC/musl payload is Linux x86-64);"
            echo "  building the plain gwc.exe, whose"
            echo "  build/run use a system cc at use time"
        elif [ "$(uname -s 2>/dev/null || echo unknown)" != Linux ] \
                || { [ "$(uname -m 2>/dev/null || echo unknown)" != x86_64 ] \
                    && [ "$(uname -m 2>/dev/null || echo unknown)" != amd64 ]; }; then
            want_payload=0
            echo "note: the TinyCC/musl payload is Linux"
            echo "  x86-64 only; building the plain gwc"
            echo "  (companion gwc-payload/ or a system cc"
            echo "  at use time)"
        elif [ "$use_payload" = 1 ]; then
            # The bootstrap payload is embedded as-is; only
            # the archiver payload-embed.sh needs can be
            # missing (GNU tar + gzip, else python3).
            if ! { command -v python3 > /dev/null 2>&1 \
                    || { command -v tar > /dev/null 2>&1 \
                        && command -v gzip > /dev/null 2>&1; }; }; then
                want_payload=0
                echo "note: no python3 and no tar+gzip to"
                echo "  archive the payload with; building"
                echo "  the plain gwc"
            fi
        else
            missing=""
            for tool in make tar gzip bzip2 timeout \
                    sha256sum find sort xargs; do
                command -v "$tool" > /dev/null 2>&1 \
                    || missing="$missing $tool"
            done
            if [ -n "$missing" ]; then
                want_payload=0
                echo "note: payload build tool(s) missing:"
                echo "  $missing; building the plain gwc"
                echo "  (companion gwc-payload/ or a system"
                echo "  cc at use time; --payload forces it)"
            elif [ ! -f vendor/tcc.tar.bz2 ] \
                    || [ ! -f vendor/musl.tar.gz ]; then
                want_payload=0
                echo "note: vendored payload archives missing"
                echo "  under vendor/; building the plain gwc"
            fi
        fi
        ;;
esac
if [ "$want_payload" = 1 ] && [ "$payload_mode" = auto ]; then
    echo "payload: embedding by default (Linux x86-64;"
    echo "  --no-payload builds the plain gwc instead)"
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-seed.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

# Paths handed to the seed-built gwc as arguments or
# environment (its -o output, GW_CACHE_DIR) must be paths
# the native gwc.exe itself understands: a Git Bash /tmp
# path is converted by the shell for arguments it passes
# to a native program, but not reliably inside an
# environment variable, and gwc passes its -o on to gcc.
# cygpath -w spells the Windows form; off Windows (and
# without cygpath) the shell form is already native.
native_path() {
    if [ "$windows_host" = 1 ] \
            && command -v cygpath > /dev/null 2>&1; then
        cygpath -w "$1"
    else
        printf '%s\n' "$1"
    fi
}
seed_bin="$work/gwc-seed$exe_suffix"
new_bin="$work/gwc-new$exe_suffix"
fixture_bin="$work/fixture-bin$exe_suffix"
cache_native=$(native_path "$work/cache")

if [ -n "$from_gwc" ]; then
    echo "== payload: extract the embedded payload from $from_gwc"
    GW_PAYLOAD_TIMEOUT_S=$timeout_s \
        run_bounded sh selfhost/payload-extract.sh \
            "$from_gwc" "$work/gwc-payload" \
        || fail "payload-extract.sh failed for '$from_gwc'" \
            "(it must be a gwc carrying an embedded payload," \
            "as seed-build.sh --payload produces)"
    payload="$work/gwc-payload"
    validate_payload "$payload"
fi

# Rust-free proof, same pattern as check-native.sh. In
# payload mode the system-cc names join the shims, so the
# no-cc property is enforced for the seed compile, the
# self-build, and the fixture alike, not just intended.
mkdir -p "$work/shim"
for tool in gw cargo rustc rustup; do
    printf '#!/bin/sh\necho "seed-build FAIL: %s invoked; the seed path must not need Rust" >&2\nexit 99\n' \
        "$tool" > "$work/shim/$tool"
    chmod +x "$work/shim/$tool"
done
if [ "$use_payload" = 1 ]; then
    for tool in cc gcc clang musl-gcc x86_64-linux-musl-gcc \
            aarch64-linux-musl-gcc; do
        printf '#!/bin/sh\necho "seed-build FAIL: %s invoked; the --no-cc bootstrap must not need a system cc" >&2\nexit 99\n' \
            "$tool" > "$work/shim/$tool"
        chmod +x "$work/shim/$tool"
    done
fi
PATH="$work/shim:$PATH"
export PATH
if [ "$use_payload" = 1 ]; then
    # gwc's backend order puts $GW_GWC_PAYLOAD first and an
    # explicit cc second; unset every cc name so the payload
    # is the only compiler the self-build can pick.
    unset CC GW_MUSL_CC GW_NO_PAYLOAD
    GW_GWC_PAYLOAD=$payload
    export GW_GWC_PAYLOAD
    if [ -n "${GW_SEED_CFLAGS:-}" ]; then
        echo "note: GW_SEED_CFLAGS ignored in --no-cc mode" \
            "(payload TinyCC has no optimizer flags)"
    fi
else
    # The gwc self-build below must use the same cc as the
    # seed compile, and must really run it (no cache hits,
    # no payload quietly taking over).
    CC=$cc
    export CC
    unset GW_GWC_PAYLOAD GW_MUSL_CC
fi
cflags=${GW_SEED_CFLAGS:--O1}

seed_gz=selfhost/seed/gwc-seed.c.gz
[ -f "$seed_gz" ] || fail "seed missing: $seed_gz"

# Decompress with whichever tool exists; gzip is a
# convenience, not a requirement. Each attempt must land
# on the checked-in SHA-256, so a broken or shimmed gzip
# falls through to python3, then perl, instead of failing
# a bootstrap that another tool could have done.
decompress_seed() {
    if command -v gzip > /dev/null 2>&1; then
        if run_bounded gzip -dc "$seed_gz" \
                > "$work/gwc-seed.c" 2> "$work/gzip.err" \
            && sha_matches "$work/gwc-seed.c" \
                selfhost/seed/gwc-seed.c.sha256; then
            echo "seed decompress: gzip"
            return 0
        fi
        echo "note: gzip could not decompress the seed;" \
            "trying python3/perl" >&2
    fi
    if command -v python3 > /dev/null 2>&1; then
        if run_bounded python3 -c \
                'import gzip, shutil, sys; shutil.copyfileobj(gzip.open(sys.argv[1], "rb"), open(sys.argv[2], "wb"))' \
                "$seed_gz" "$work/gwc-seed.c" \
                2> "$work/python3.err" \
            && sha_matches "$work/gwc-seed.c" \
                selfhost/seed/gwc-seed.c.sha256; then
            echo "seed decompress: python3 (no gzip needed)"
            return 0
        fi
        echo "note: python3 could not decompress the seed;" \
            "trying perl" >&2
    fi
    if command -v perl > /dev/null 2>&1; then
        if run_bounded perl \
                -MIO::Uncompress::Gunzip=gunzip -e \
                'gunzip($ARGV[0] => $ARGV[1]) or die $IO::Uncompress::Gunzip::GunzipError' \
                "$seed_gz" "$work/gwc-seed.c" \
                2> "$work/perl.err" \
            && sha_matches "$work/gwc-seed.c" \
                selfhost/seed/gwc-seed.c.sha256; then
            echo "seed decompress: perl (no gzip needed)"
            return 0
        fi
    fi
    fail "cannot decompress $seed_gz to the checked-in" \
        "SHA-256 with gzip, python3, or perl (install one," \
        "or the seed file is corrupt)"
}

echo "== seed: verify sums and decompress"
verify_sum "$seed_gz" selfhost/seed/gwc-seed.c.gz.sha256
decompress_seed
verify_sum "$work/gwc-seed.c" selfhost/seed/gwc-seed.c.sha256
echo "seed C: $(wc -c < "$work/gwc-seed.c" | tr -d ' ') bytes" \
     "($(wc -c < "$seed_gz" | tr -d ' ') bytes gzipped)"

if [ "$use_payload" = 1 ]; then
    echo "== seed: payload TinyCC builds gwc-seed (no system cc)"
    # The exact payload pathway gwc itself uses (see the
    # payload branch in selfhost/gwc.gw): TinyCC against
    # the payload musl, -nostdinc/-nostdlib/-static, the
    # compat header force-included, crt objects around the
    # seed C, -lc -lm, crtn.o last. The result is a static
    # musl gwc-seed.
    run_bounded "$payload/bin/tcc" \
        "-B$payload/lib/tcc" -nostdinc \
        "-I$payload/lib/tcc/include" "-I$payload/include" \
        -include "$payload/include/gw-tcc-compat.h" \
        -DGW_COMPILER_ENTRY=1 \
        -nostdlib -static -o "$seed_bin" \
        "$payload/lib/crt1.o" "$payload/lib/crti.o" \
        "$work/gwc-seed.c" "-L$payload/lib" -lc -lm \
        "$payload/lib/crtn.o" \
        || fail "payload TinyCC failed to build the seed C"
else
    echo "== seed: cc builds gwc-seed (only cc, no Rust)"
    # -pthread: the seed uses pthread_create and friends.
    # Modern glibc and macOS resolve them without it, older
    # glibc needs -lpthread, and MinGW needs it for
    # winpthreads; gcc/clang accept the flag everywhere.
    # A system TinyCC is the one cc that may not, and the
    # payload route above is its supported path anyway.
    pthread_flag=-pthread
    case $cc in
        *tcc*) pthread_flag="" ;;
    esac
    # Windows link surface, mirroring what gwc itself
    # passes for an emitted program there and what
    # check-windows-emit.sh cross-links the seed with:
    # winpthreads static (no libwinpthread DLL beside the
    # .exe), Winsock, and advapi32 for RtlGenRandom.
    # -std=c99 is the spelling that cross-link proves.
    win_cflags=""
    win_link_flags=""
    if [ "$windows_host" = 1 ]; then
        win_cflags="-std=c99"
        win_link_flags="-Wl,-Bstatic -lwinpthread"
        win_link_flags="$win_link_flags -Wl,-Bdynamic"
        win_link_flags="$win_link_flags -lws2_32 -ladvapi32"
    fi
    # $cflags, $win_cflags, $pthread_flag, and
    # $win_link_flags are intentionally word-split.
    # shellcheck disable=SC2086
    run_bounded "$cc" $cflags $win_cflags -w -DGW_COMPILER_ENTRY=1 \
        -o "$seed_bin" \
        "$work/gwc-seed.c" $pthread_flag -lm $win_link_flags \
        || fail "cc failed to build the seed C"
fi

echo "== fixed point: gwc-seed checks and re-emits gwc.gw"
run_bounded "$seed_bin" check selfhost/gwc.gw > "$work/check.out" 2>&1 \
    || { cat "$work/check.out" >&2; fail "gwc-seed rejects selfhost/gwc.gw"; }
[ ! -s "$work/check.out" ] || fail "gwc-seed check gwc.gw was not silent"
run_bounded "$seed_bin" emit selfhost/gwc.gw > "$work/regen.c" 2> "$work/emit.err" \
    || { cat "$work/emit.err" >&2; fail "gwc-seed failed to emit gwc.gw"; }
cmp -s "$work/gwc-seed.c" "$work/regen.c" \
    || fail "gwc-seed emits different C than the seed: seed is stale for these sources (refresh with selfhost/update-seed.sh)"
echo "fixed point ok: gwc-seed emit gwc.gw == seed C, byte for byte"

echo "== self-build: gwc-seed builds gwc.gw into the new gwc"
GW_NO_CACHE=1 GW_CACHE_DIR="$cache_native" \
    run_bounded "$seed_bin" build --compiler-entry \
        selfhost/gwc.gw -o "$(native_path "$new_bin")" \
        > "$work/selfbuild.out" 2>&1 \
    || { cat "$work/selfbuild.out" >&2; \
         fail "gwc-seed cannot build selfhost/gwc.gw"; }
[ -x "$new_bin" ] || fail "new gwc missing after self-build"
run_bounded "$new_bin" check selfhost/gwc.gw > "$work/check2.out" 2>&1 \
    || { cat "$work/check2.out" >&2; fail "new gwc rejects selfhost/gwc.gw"; }
[ ! -s "$work/check2.out" ] || fail "new gwc check gwc.gw was not silent"
run_bounded "$new_bin" emit selfhost/gwc.gw > "$work/regen2.c" 2> "$work/emit2.err" \
    || { cat "$work/emit2.err" >&2; fail "new gwc failed to emit gwc.gw"; }
cmp -s "$work/gwc-seed.c" "$work/regen2.c" \
    || fail "new gwc emits different C than the seed: no fixed point"
echo "self-build ok: new gwc checks gwc.gw and re-emits the seed C"
# The compiler itself is never sandboxed by an inherited
# marker (empty, partial, or invalid), like gw; a user
# program under --allow still is (check-driver/cli-diff).
for marker in "" "fs" "bogus"; do
    got=$(GW_SANDBOX_ALLOW="$marker" \
        run_bounded "$new_bin" --version) \
        || fail "new gwc --version failed under inherited GW_SANDBOX_ALLOW='$marker'"
    case $got in
        "Gwejh Code "*) ;;
        *) fail "new gwc --version under marker '$marker' printed '$got'" ;;
    esac
done
echo "compiler-entry ok: inherited sandbox marker does not sandbox gwc"

echo "== fixture: new gwc checks, builds, and runs fixture.gw"
run_bounded "$new_bin" check selfhost/fixture.gw > "$work/fixture-check.out" 2>&1 \
    || { cat "$work/fixture-check.out" >&2; fail "new gwc rejects fixture.gw"; }
[ ! -s "$work/fixture-check.out" ] || fail "new gwc check fixture.gw was not silent"
GW_NO_CACHE=1 GW_CACHE_DIR="$cache_native" \
    run_bounded "$new_bin" build selfhost/fixture.gw \
        -o "$(native_path "$fixture_bin")" \
    || fail "new gwc cannot build fixture.gw"
got=$(run_bounded "$fixture_bin") || fail "fixture binary exited non-zero"
[ "$got" = "12503" ] || fail "fixture binary printed '$got', want 12503"
got=$(GW_NO_CACHE=1 GW_CACHE_DIR="$cache_native" \
    run_bounded "$new_bin" run selfhost/fixture.gw) \
    || fail "new gwc run fixture.gw exited non-zero"
[ "$got" = "12503" ] || fail "gwc run fixture.gw printed '$got', want 12503"
echo "fixture ok: check, build, and run all print 12503"

publish="$new_bin"
if [ "$want_payload" = 1 ]; then
    if [ "$use_payload" = 1 ]; then
        echo "== payload: embed the bootstrap payload itself"
        embed_payload=$payload
    else
        echo "== payload: build TinyCC/musl payload and embed it"
        run_bounded sh selfhost/payload-build.sh \
            "$work/gwc-payload" \
            || fail "payload-build.sh failed"
        embed_payload="$work/gwc-payload"
    fi
    GW_PAYLOAD_TIMEOUT_S=$timeout_s \
        run_bounded sh selfhost/payload-embed.sh \
            "$new_bin" "$embed_payload" \
            "$work/gwc-embedded" \
        || fail "payload-embed.sh failed"
    publish="$work/gwc-embedded"
    # Proof the embedded payload really replaces the system
    # cc at use time, from one file alone: the embedded gwc
    # is the only file in its directory, failing cc shims
    # sit first on PATH, no cc or payload overrides, no
    # build cache, and a fresh payload-extraction cache.
    mkdir -p "$work/alone" "$work/cc-shim"
    cp "$work/gwc-embedded" "$work/alone/gwc"
    chmod 755 "$work/alone/gwc"
    for tool in cc gcc clang musl-gcc x86_64-linux-musl-gcc \
            aarch64-linux-musl-gcc; do
        printf '#!/bin/sh\necho "seed-build FAIL: %s invoked; the embedded payload must not need a system cc" >&2\nexit 99\n' \
            "$tool" > "$work/cc-shim/$tool"
        chmod +x "$work/cc-shim/$tool"
    done
    got=$( (unset CC GW_MUSL_CC GW_GWC_PAYLOAD GW_NO_PAYLOAD
        PATH="$work/cc-shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        run_bounded "$work/alone/gwc" run selfhost/fixture.gw) ) \
        || fail "lone gwc run fixture.gw failed through the embedded payload"
    [ "$got" = "12503" ] \
        || fail "embedded-payload gwc run fixture printed '$got', want 12503"
    (unset CC GW_MUSL_CC GW_GWC_PAYLOAD GW_NO_PAYLOAD
        PATH="$work/cc-shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        run_bounded "$work/alone/gwc" build --static \
            selfhost/fixture.gw \
            -o "$work/fixture-payload") > "$work/payload-build.out" \
        || fail "lone gwc build --static failed through the embedded payload"
    grep -q "(payload)" "$work/payload-build.out" \
        || { cat "$work/payload-build.out" >&2; fail "embedded payload build did not report (payload)"; }
    got=$(run_bounded "$work/fixture-payload") \
        || fail "embedded-payload-built fixture exited non-zero"
    [ "$got" = "12503" ] \
        || fail "embedded-payload-built fixture printed '$got', want 12503"
    if command -v readelf > /dev/null 2>&1; then
        if readelf -l "$work/fixture-payload" 2>/dev/null \
                | grep -q INTERP; then
            fail "embedded-payload --static binary has PT_INTERP; not static"
        fi
    fi
    echo "payload ok: one gwc file alone in an empty"
    echo "  directory; run and --static build print 12503"
    echo "  with cc shims failing, static result verified"
fi

cp "$publish" "$out.seed-tmp.$$"
chmod 755 "$out.seed-tmp.$$"
mv "$out.seed-tmp.$$" "$out"
if [ "$use_payload" = 1 ]; then
    echo "seed-build ok: $out built from the C seed with the"
    echo "  payload TinyCC, no system cc and no Rust invoked;"
    echo "  fixed point and fixture verified"
else
    echo "seed-build ok: $out built from the C seed with cc only;"
    echo "  fixed point and fixture verified, no Rust invoked"
fi
if [ "$want_payload" = 1 ]; then
    echo "seed-build ok: $out carries the embedded"
    echo "  TinyCC/musl payload; no gwc-payload/ beside it"
    echo "  is needed (a companion there still works as a"
    echo "  fallback, and GW_NO_PAYLOAD=1 disables both)"
fi
