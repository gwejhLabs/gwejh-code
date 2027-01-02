#!/bin/sh
# The self-hosted std: sources are a single copy: the checker
# derives signatures, record fields, and declaration origins
# by parsing them (selfhost/checker/std-register.gw), and the
# C emitter merges the same declarations. That copy lives in
# selfhost/emit/std-*.gw, dispatched by
# selfhost/std-dispatch.gw. The one authored source is the
# STD_* constants in src/main.rs, listed once in its
# STD_MODULES table; the wrappers are generated from them by
# tools/gen-std-gw.py. This script is the guard: a native
# std change that is not regenerated into the self-hosted
# copy fails here, by module name, in both wrapper form
# (gen-std-gw.py --check) and loaded value (the dump below
# against the Rust constants, module list in table order).
# The Wasm backend routes to that same copy by delegating
# wasm_std_source to std_source_for (selfhost/wasm/import.gw);
# only std:sql (a stub: the host has no libsqlite3) and
# std:jsonpath (over the Json record and parser it carries)
# keep Wasm-specific texts, and queue/time/uuid/base32 strip
# the one leading newline their Wasm texts historically
# omitted. This script also fails if a Wasm copy of a shared
# module reappears, a per-module Wasm route replaces the
# delegation, the dispatch table drops or invents a module,
# or the hand-written std effect table names a function no
# std module declares, so the dedupe cannot silently
# regress into a second copy.
set -eu
cd "$(dirname "$0")/.."
GW=${GW:-./gw}
python3 tools/gen-std-gw.py --check
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/src"
cat > "$tmp/dump.gw" <<EOF
import "$PWD/selfhost/std-dispatch.gw"
fn main() {
    let names = ""
    for name in std_module_names() {
        names += name + "\n"
        let target = "$tmp/src/" + substr(name, 4, len(name))
            + ".txt"
        if !write_file_atomic(target, std_source_for(name),
            0o644) {
            print("cannot write " + target)
            exit(1)
        }
    }
    if !write_file_atomic("$tmp/names.txt", names, 0o644) {
        exit(1)
    }
}
EOF
timeout 60 "$GW" run "$tmp/dump.gw"
python3 - "$tmp" <<'PYEOF'
import pathlib
import re
import sys

tmp = pathlib.Path(sys.argv[1])
main_rs = pathlib.Path("src/main.rs").read_text()
consts = {
    m.group(1): m.group(3)
    for m in re.finditer(
        r'const (STD_\w+): &str = r(#*)"(.*?)"\2;',
        main_rs, re.S)
}
table = re.findall(r'\("(std:[a-z0-9]+)", (STD_\w+)\)', main_rs)
mapping = dict(table)
available = [name for name, _ in table]
names = (tmp / "names.txt").read_text().split()
failures = []
if names != available:
    failures.append(
        "module list order differs from src/main.rs: "
        + ", ".join(names))
if set(names) != set(mapping):
    failures.append(
        "module set differs from src/main.rs: "
        + ", ".join(sorted(set(names) ^ set(mapping))))
for module in names:
    if module not in mapping:
        continue
    want = consts[mapping[module]]
    got = (tmp / "src" / (module[4:] + ".txt")).read_text()
    if got != want:
        at = next(
            (i for i in range(min(len(got), len(want)))
             if got[i] != want[i]),
            min(len(got), len(want)))
        failures.append(
            "%s source differs from %s at byte %d "
            "(self-hosted %d bytes, Rust %d bytes); "
            "regenerate emit/std-*.gw from src/main.rs "
            "with python3 tools/gen-std-gw.py"
            % (module, mapping[module], at, len(got),
               len(want)))
# Dispatch coverage: std_source_for branches exactly the
# module list, no missing or invented module.
dispatch = pathlib.Path("selfhost/std-dispatch.gw").read_text()
branches = re.findall(r'path == "(std:[a-z0-9]+)"', dispatch)
if sorted(branches) != sorted(available):
    failures.append(
        "std_source_for branches differ from the module "
        "list: " + ", ".join(sorted(set(branches)
                                     ^ set(available))))
# Wasm routing: one delegation to the shared dispatch, the
# two Wasm-specific texts, and the four newline strips.
# Any other per-module branch or wasm_std_source_<module>
# copy is a second std copy creeping back.
wasm_dir = pathlib.Path("selfhost/wasm")
wasm_texts = {
    path.name: path.read_text()
    for path in sorted(wasm_dir.glob("*.gw"))
}
import_gw = wasm_texts.get("import.gw", "")
body = re.search(
    r"fn wasm_std_source\(path: str\) -> str \{(.*?)\n\}",
    import_gw, re.S)
if body is None:
    failures.append("wasm_std_source not found in "
                    "selfhost/wasm/import.gw")
else:
    body = body.group(1)
    if "std_source_for(path)" not in body:
        failures.append(
            "wasm_std_source does not delegate to the shared "
            "std_source_for in selfhost/wasm/import.gw")
    routed = re.findall(r'path == "(std:[a-z0-9]+)"', body)
    if sorted(routed) != ["std:jsonpath", "std:sql"]:
        failures.append(
            "wasm_std_source per-module branches are %s, "
            "want only std:sql and std:jsonpath; route the "
            "rest through std_source_for"
            % ", ".join(sorted(routed)))
    strip = re.search(
        r"path in \[([^\]]+)\][^}]*"
        r"wasm_std_strip_leading_newline", body, re.S)
    stripped = (re.findall(r'"(std:[a-z0-9]+)"', strip.group(1))
                if strip else [])
    if sorted(stripped) != ["std:base32", "std:queue",
                             "std:time", "std:uuid"]:
        failures.append(
            "wasm newline-strip set is %s, want std:queue, "
            "std:time, std:uuid, std:base32"
            % ", ".join(sorted(stripped)))
for module in available:
    name = module[4:]
    if module in ("std:sql", "std:jsonpath"):
        if not any(
                re.search(r"fn wasm_std_source_%s\b" % name, text)
                for text in wasm_texts.values()):
            failures.append(
                "%s lost its Wasm-specific text "
                "(wasm_std_source_%s); it differs from the "
                "native source on purpose" % (module, name))
        continue
    for fname, text in wasm_texts.items():
        if re.search(r"fn wasm_std_source_%s\b" % name, text):
            failures.append(
                "%s has a Wasm copy again "
                "(wasm_std_source_%s in selfhost/wasm/%s); "
                "route it through std_source_for instead"
                % (module, name, fname))
# The hand-written effect summary must name only functions
# and record methods some std module actually declares, so
# a renamed std function cannot leave a stale effect row
# (or silently lose its row to a typo).
env_lookup = pathlib.Path(
    "selfhost/checker/env-lookup.gw").read_text()
effect_fn = re.search(
    r"fn std_effect_of\(name: str\) -> str \{(.*?)\n\}",
    env_lookup, re.S)
if effect_fn is None:
    failures.append("std_effect_of not found in "
                    "selfhost/checker/env-lookup.gw")
else:
    declared = set()
    records = set()
    for source in consts.values():
        declared.update(re.findall(
            r"(?m)^(?:async )?fn ([A-Za-z_]\w*)", source))
        declared.update(re.findall(
            r"(?m)^    fn ([A-Za-z_]\w*)", source))
        records.update(re.findall(
            r"(?m)^record ([A-Za-z_]\w*)", source))
    effects = {"net", "clock", "fs", "io", "env", "random",
               "process"}
    for name in re.findall(r'"([A-Za-z_][\w.]*)"',
                           effect_fn.group(1)):
        if name in effects or name.endswith("."):
            if name.endswith(".") and name[:-1] not in records:
                failures.append(
                    "std_effect_of prefix %s names no std "
                    "record" % name)
            continue
        if "." in name:
            record, method = name.split(".", 1)
            if record not in records or method not in declared:
                failures.append(
                    "std_effect_of names %s, which no std "
                    "module declares" % name)
        elif name not in declared:
            failures.append(
                "std_effect_of names %s, which no std "
                "module declares" % name)
if failures:
    for failure in failures:
        print(failure, file=sys.stderr)
    sys.exit(1)
print("selfhost std sources match src/main.rs (%d modules)"
      % len(names))
PYEOF
