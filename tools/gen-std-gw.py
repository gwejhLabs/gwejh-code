#!/usr/bin/env python3
"""Regenerate the self-hosted std: source wrappers from src/main.rs.

The STD_* constants in src/main.rs are the one authored copy of
every std: module source. The self-hosted checker, C emitter,
and Wasm backend read the same texts through the
std_source_<module>() wrappers in selfhost/emit/std-*.gw;
those wrappers are generated, never hand-edited. Edit the
STD_* constant, run this script, and commit both sides.
selfhost/check-std-table.sh runs the --check mode, so a
native std change that was not regenerated fails by module
name instead of drifting silently.

Regeneration rewrites each wrapper function in place and
keeps everything else in the four files (headers, module
grouping, order) untouched. A module added to the Rust
table without a wrapper, or a wrapper whose module left the
table, is an error naming the module: place the new wrapper
in one of the std-*.gw files (an empty stub is enough) and
rerun.

The wrapper styles are historical and kept byte-stable so a
regeneration with no std change is a no-op: most modules
chunk their source lines thirty at a time behind
`let out = "\\n" +` (A30); sql and uuid take thirty-one
lines in the first chunk (A31), base32 and jsonpath the
same with `out = out +` chunk breaks (A31b); http and ws
chunk forty-one lines behind `let out = ""` (B41); math,
path, text, color, and xml return the concatenation
directly (C). A new module gets A30.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAIN_RS = ROOT / "src" / "main.rs"
WRAPPER_FILES = [
    ROOT / "selfhost" / "emit" / "std-sources.gw",
    ROOT / "selfhost" / "emit" / "std-http.gw",
    ROOT / "selfhost" / "emit" / "std-extra.gw",
    ROOT / "selfhost" / "emit" / "std-db-task-ai.gw",
]
STYLES = {
    "http": "B41",
    "ws": "B41",
    "math": "C",
    "path": "C",
    "text": "C",
    "color": "C",
    "xml": "C",
    "sql": "A31",
    "uuid": "A31",
    "base32": "A31b",
    "jsonpath": "A31b",
}


def rust_std():
    """Module path -> source text, in Rust table order."""
    text = MAIN_RS.read_text()
    consts = {
        m.group(1): m.group(3)
        for m in re.finditer(
            r'const (STD_\w+): &str = r(#*)"(.*?)"\2;', text, re.S)
    }
    table = re.findall(r'\("(std:[a-z0-9]+)", (STD_\w+)\)', text)
    if not table:
        table = re.findall(
            r'"(std:[a-z0-9]+)" => Some\((STD_\w+)\)', text)
    modules = {}
    for path, const in table:
        if const not in consts:
            sys.exit("gen-std-gw: %s names missing %s" % (path, const))
        modules[path] = consts[const]
    if not modules:
        sys.exit("gen-std-gw: no std module table found in src/main.rs")
    return modules


def escape(line):
    return line.replace("\\", "\\\\").replace('"', '\\"')


def wrap(name, source, style):
    for ch in source:
        if (ord(ch) < 32 and ch != "\n") or ord(ch) > 126:
            sys.exit(
                "gen-std-gw: std:%s holds %r, which the wrapper "
                "escaping does not model; extend escape() first"
                % (name, ch))
    parts = source.split("\n")
    if parts[0] != "" or parts[-1] != "":
        sys.exit(
            "gen-std-gw: std:%s must start and end with a newline "
            "like every other STD_* constant" % name)
    lines = parts[1:-1]
    out = ["fn std_source_%s() -> str {" % name]
    if style == "C":
        out.append('    return "\\n%s\\n" +' % escape(lines[0]))
        rest = lines[1:]
        for i, line in enumerate(rest):
            end = " +" if i < len(rest) - 1 else ""
            out.append('        "%s\\n"%s' % (escape(line), end))
        out.append("}")
        return "\n".join(out) + "\n"
    if style == "B41":
        out.append('    let out = ""')
        all_lines = [""] + lines
        for start in range(0, len(all_lines), 41):
            chunk = all_lines[start:start + 41]
            out.append("    out = out +")
            for i, line in enumerate(chunk):
                end = " +" if i < len(chunk) - 1 else ""
                out.append('        "%s\\n"%s' % (escape(line), end))
        out.append("    return out")
        out.append("}")
        return "\n".join(out) + "\n"
    first_chunk = int(style[1:3])
    out.append('    let out = "\\n" +')
    chunk = lines[:first_chunk - 1]
    index = len(chunk)
    for i, line in enumerate(chunk):
        end = " +" if i < len(chunk) - 1 else ""
        out.append('        "%s\\n"%s' % (escape(line), end))
    while index < len(lines):
        chunk = lines[index:index + 30]
        index += len(chunk)
        if style.endswith("b"):
            out.append("    out = out +")
        for i, line in enumerate(chunk):
            if i == 0 and not style.endswith("b"):
                prefix = "    out += "
            else:
                prefix = "        "
            end = " +" if i < len(chunk) - 1 else ""
            out.append('%s"%s\\n"%s' % (prefix, escape(line), end))
    out.append("    return out")
    out.append("}")
    return "\n".join(out) + "\n"


def main():
    check = "--check" in sys.argv[1:]
    modules = rust_std()
    seen = set()
    changed = []
    for path in WRAPPER_FILES:
        text = path.read_text()

        def replace(match):
            name = match.group(1)
            module = "std:" + name
            if module not in modules:
                sys.exit(
                    "gen-std-gw: %s wraps %s, which is not in the "
                    "Rust std table; delete the wrapper or restore "
                    "the module" % (path.name, module))
            seen.add(module)
            return wrap(name, modules[module],
                        STYLES.get(name, "A30"))

        new_text = re.sub(
            r"fn std_source_(\w+)\(\) -> str \{.*?\n\}\n",
            replace, text, flags=re.S)
        if new_text != text:
            changed.append(path.name)
            if not check:
                path.write_text(new_text)
    missing = [m for m in modules if m not in seen]
    if missing:
        sys.exit(
            "gen-std-gw: no wrapper for %s; add a stub "
            "fn std_source_<name>() to a selfhost/emit/std-*.gw "
            "file and rerun" % ", ".join(missing))
    if check and changed:
        sys.exit(
            "gen-std-gw: %s differ from src/main.rs; run "
            "python3 tools/gen-std-gw.py and commit the result"
            % ", ".join(changed))
    print("gen-std-gw: %d std wrappers %s"
          % (len(modules),
             "match src/main.rs" if check else "regenerated"))


if __name__ == "__main__":
    main()
