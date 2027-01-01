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
if failures:
    for failure in failures:
        print(failure, file=sys.stderr)
    sys.exit(1)
print("selfhost std sources match src/main.rs (%d modules)"
      % len(names))
PYEOF
