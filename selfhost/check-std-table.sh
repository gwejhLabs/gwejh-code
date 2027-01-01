#!/bin/sh
# The self-hosted std: sources are a single copy: the checker
# derives signatures, record fields, and declaration origins
# by parsing them (selfhost/checker/std-register.gw), and the
# C emitter merges the same declarations. That copy lives in
# selfhost/emit/std-*.gw, dispatched by
# selfhost/std-dispatch.gw, and must stay byte-identical to
# the STD_* constants in src/main.rs, with the module list in
# the same order the Rust compiler lists it. This script is
# the guard: a native std change that is not regenerated
# into the self-hosted copy fails here, by module name.
# The Wasm backend routes to that same copy (wasm_std_source
# in selfhost/wasm/import.gw); only std:sql (a stub: the
# host has no libsqlite3) and std:jsonpath (over the Json
# record and parser it carries) keep Wasm-specific texts.
# This script also fails if a Wasm copy of a shared module
# reappears or a shared route is dropped, so the dedupe
# cannot silently regress into a second copy.
set -eu
cd "$(dirname "$0")/.."
GW=${GW:-./gw}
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
mapping = dict(re.findall(
    r'"(std:[a-z0-9]+)" => Some\((STD_\w+)\)', main_rs))
available = re.search(
    r'unknown std module .*?; available: ([^"]+)"',
    main_rs).group(1).split(", ")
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
            "regenerate emit/std-*.gw from src/main.rs"
            % (module, mapping[module], at, len(got),
               len(want)))
# Wasm routing: no second copy of a shared module, and
# every deduped module routed to the shared std_source_*.
wasm_dir = pathlib.Path("selfhost/wasm")
wasm_texts = {
    path.name: path.read_text()
    for path in sorted(wasm_dir.glob("*.gw"))
}
shared_routes = {
    "std:queue": "std_source_queue()",
    "std:db": "std_source_db()",
    "std:https": "std_source_https()",
    "std:task": "std_source_task()",
    "std:ai": "std_source_ai()",
    "std:time": "std_source_time()",
    "std:uuid": "std_source_uuid()",
    "std:base32": "std_source_base32()",
}
for module, call in shared_routes.items():
    name = module[4:]
    for fname, text in wasm_texts.items():
        if re.search(r"fn wasm_std_source_%s\b" % name, text):
            failures.append(
                "%s has a Wasm copy again "
                "(wasm_std_source_%s in selfhost/wasm/%s); "
                "route it to the shared %s instead"
                % (module, name, fname, call))
    if call not in wasm_texts.get("import.gw", ""):
        failures.append(
            "%s is not routed to the shared %s in "
            "selfhost/wasm/import.gw" % (module, call))
for module in ("std:sql", "std:jsonpath"):
    name = module[4:]
    if not any(
            re.search(r"fn wasm_std_source_%s\b" % name, text)
            for text in wasm_texts.values()):
        failures.append(
            "%s lost its Wasm-specific text "
            "(wasm_std_source_%s); it differs from the "
            "native source on purpose" % (module, name))
if failures:
    for failure in failures:
        print(failure, file=sys.stderr)
    sys.exit(1)
print("selfhost std sources match src/main.rs (%d modules)"
      % len(names))
PYEOF
