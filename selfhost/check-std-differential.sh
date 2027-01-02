#!/bin/sh
# Differential std: signature and origin proof, Rust gw
# against the self-hosted gwc, for every std: module in the
# STD_MODULES table in src/main.rs. check-std-table.sh
# proves the two compilers load byte-identical std sources;
# this script proves they register them identically: for
# each module, a user function colliding with the module's
# first function (the diagnostic names the std origin,
# module and line), a call with the wrong argument count
# (the expected count), a call whose first argument has the
# wrong type (the parameter name and expected type), and,
# where the module declares a record, a colliding record
# (its origin). One unknown-module probe covers the
# available list. Stdout, stderr, and exit code must match
# byte for byte. GW and GWC name the two compilers.
set -eu
cd "$(dirname "$0")/.."
GW=${GW:-./gw}
GWC=${GWC:-./gwc}
python3 - "$GW" "$GWC" <<'PYEOF'
import pathlib
import re
import subprocess
import sys
import tempfile

gw, gwc = sys.argv[1], sys.argv[2]
main_rs = pathlib.Path("src/main.rs").read_text()
consts = {
    m.group(1): m.group(3)
    for m in re.finditer(
        r'const (STD_\w+): &str = r(#*)"(.*?)"\2;',
        main_rs, re.S)
}
table = re.findall(r'\("(std:[a-z0-9]+)", (STD_\w+)\)', main_rs)
if not table:
    sys.exit("check-std-differential: no STD_MODULES table "
             "found in src/main.rs")


def first_fn(source):
    m = re.search(
        r"(?m)^(?:async )?fn ([A-Za-z_]\w*)(?:<[^>]*>)?"
        r"\((.*?)\)\s*(?:->|\{|=)",
        source, re.S)
    if not m:
        return None, []
    params = []
    depth = 0
    current = ""
    for ch in m.group(2):
        if ch in "[{(":
            depth += 1
        elif ch in "]})":
            depth -= 1
        if ch == "," and depth == 0:
            params.append(current.strip())
            current = ""
        else:
            current += ch
    if current.strip():
        params.append(current.strip())
    return m.group(1), params


def probes(module, source):
    name, params = first_fn(source)
    yield ("collide",
           'import "%s"\nfn %s() -> int = 1\nfn main() {}\n'
           % (module, name))
    wrong_count = "1" if not params else ""
    yield ("arity",
           'import "%s"\nfn main() { print(%s(%s)) }\n'
           % (module, name, wrong_count))
    if params:
        pname, _, ptype = params[0].partition(":")
        ptype = ptype.split("=")[0].strip()
        if len(ptype) > 1 or ptype not in "TUV":
            literal = '"x"' if ptype in ("int", "float",
                                         "bool") else "1"
            rest = ", ".join(
                "1" for _ in params[1:])
            args = literal + (", " + rest if rest else "")
            yield ("argtype",
                   'import "%s"\nfn main() { print(%s(%s)) }\n'
                   % (module, name, args))
    record = re.search(r"(?m)^record ([A-Za-z_]\w*)", source)
    if record:
        yield ("record",
               'import "%s"\nrecord %s { x: int }\n'
               "fn main() {}\n" % (module, record.group(1)))


failures = []
count = 0
with tempfile.TemporaryDirectory() as tmp:
    cases = []
    for module, const in table:
        for kind, text in probes(module, consts[const]):
            cases.append((module, kind, text))
    cases.append(("std:nope", "unknown",
                  'import "std:nope"\nfn main() {}\n'))
    for module, kind, text in cases:
        path = pathlib.Path(tmp) / "probe.gw"
        path.write_text(text)
        results = []
        for compiler in (gw, gwc):
            run = subprocess.run(
                [compiler, "check", str(path)],
                capture_output=True, text=True, timeout=60)
            results.append((run.returncode, run.stdout,
                            run.stderr))
        count += 1
        if results[0] != results[1]:
            failures.append(
                "%s %s differs:\n  gw  %r\n  gwc %r"
                % (module, kind, results[0], results[1]))
if failures:
    for failure in failures:
        print(failure, file=sys.stderr)
    sys.exit(1)
print("std differential ok: %d probes over %d modules, "
      "gw and gwc identical" % (count, len(table)))
PYEOF
