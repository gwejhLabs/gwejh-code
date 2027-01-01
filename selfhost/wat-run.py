#!/usr/bin/env python3
"""Assemble a WAT subset to a .wasm binary and run it under Node.

The lab box has Node but no wat2wasm, so check-wasm.sh needs a way
to execute the WAT that both the Rust backend (`gw wasm`) and the
self-hosted backend (`gwc emit-wasm`) produce, under one identical
host: env.print_i64(i64) prints the decimal value plus a newline,
env.print_str(ptr, len) prints the memory bytes plus a newline,
and the exported `main` is called. That is the host interface the
Rust WAT documents, so running both modules here compares their
behaviour, not their text. The self-hosted backend additionally
imports the tcp/clock/fs/env host builtins (env.tcp_*,
env.now_ms, env.read_file, env.env_get, env.rand_int,
env.args, ... with native
signatures and failure values), env.write_str and the
float math family (env.sin, env.pow, ...; Wasm has no
trig/log/exp instructions), env.http_get/http_post, and
env.run_cmd (the run_cmd and
run_cmd_input subprocess builtins); this host implements them
for real (fs/clock synchronously, tcp through a Python socket
daemon, run_cmd through a bounded Python subprocess helper
with the native timeout/output semantics, args from the
program arguments after -- below and the env family from
this process environment), so http_serve runs in-module
over env.tcp_*. A self-hosted module that spawns imports
a shared env.memory instead of defining one: this host
creates that shared memory, seeds it through the module
gw_thread_init export, and env.spawn_thread runs the
module gw_spawn_run dispatcher on a Worker thread instance
over the same memory (env.alloc_bump bumps the shared heap
cell atomically, env.future_wait/notify and
env.chan_lock/unlock are the Future/channel
synchronization, env.exit/env.assert_fail are the
exit/assert builtins), so a serve+client pair in one
program runs on two threads.

This is a deliberately small assembler, not a WAT implementation:
it covers the module fields and instruction vocabulary the two
backends emit (imports, one memory, globals, functions, data,
exports; plain and folded instructions; named locals, globals,
functions, and labels) and fails loudly on anything else. Node's
WebAssembly.Module validates the assembled binary, so an encoding
mistake here is a loud failure, never a silent pass.

An extern callback crosses to this host as the closure
pointer; the module exports its function-pointer table as
gw_cb_table (one entry per callable, in the closure slot 0
index order) plus per-signature gw_cb_<tag> call_indirect
bridges, and this host implements atexit/qsort/bsearch by
calling the table entry for the closure it was handed. A
record parameter or return of a callback crosses flattened
to its leaf fields (a record result as multiple results),
as a record parameter or return of an extern itself does;
the host_* entries below are host-provided symbols of
that shape for the record-callback host case, each calling
the callback once with the leaves it was handed, with
the native reentrant semantics (each atexit registration
keeps its own handler and the handlers run last-registered
first, as C atexit does; a nested qsort keeps its own
comparator). A comparator throw stops the sort/search and
propagates at the extern call site in-module; an atexit
handler throw is the native uncaught line, exit 1, and the
remaining registrations still run. Handlers also run on
exit(code) and on assert failure, as natively.

Usage: wat-run.py FILE.wat [-- program args...]
(program output on stdout; the args after -- are what the
module args() host import answers, mirroring
`gw run file.gw -- args...`)
"""

import json
import os
import re
import struct
import subprocess
import sys
import tempfile

VALTYPES = {"i32": 0x7F, "i64": 0x7E, "f32": 0x7D, "f64": 0x7C}

# Mnemonic -> opcode for instructions with no immediate operand.
PLAIN = {}
for _base, _names in [
    (0x45, "i32.eqz i32.eq i32.ne i32.lt_s i32.lt_u i32.gt_s i32.gt_u "
           "i32.le_s i32.le_u i32.ge_s i32.ge_u"),
    (0x50, "i64.eqz i64.eq i64.ne i64.lt_s i64.lt_u i64.gt_s i64.gt_u "
           "i64.le_s i64.le_u i64.ge_s i64.ge_u"),
    (0x5B, "f32.eq f32.ne f32.lt f32.gt f32.le f32.ge"),
    (0x61, "f64.eq f64.ne f64.lt f64.gt f64.le f64.ge"),
    (0x67, "i32.clz i32.ctz i32.popcnt i32.add i32.sub i32.mul "
           "i32.div_s i32.div_u i32.rem_s i32.rem_u i32.and i32.or "
           "i32.xor i32.shl i32.shr_s i32.shr_u i32.rotl i32.rotr"),
    (0x79, "i64.clz i64.ctz i64.popcnt i64.add i64.sub i64.mul "
           "i64.div_s i64.div_u i64.rem_s i64.rem_u i64.and i64.or "
           "i64.xor i64.shl i64.shr_s i64.shr_u i64.rotl i64.rotr"),
    (0x8B, "f32.abs f32.neg f32.ceil f32.floor f32.trunc f32.nearest "
           "f32.sqrt f32.add f32.sub f32.mul f32.div f32.min f32.max "
           "f32.copysign"),
    (0x99, "f64.abs f64.neg f64.ceil f64.floor f64.trunc f64.nearest "
           "f64.sqrt f64.add f64.sub f64.mul f64.div f64.min f64.max "
           "f64.copysign"),
    (0xA7, "i32.wrap_i64 i32.trunc_f32_s i32.trunc_f32_u "
           "i32.trunc_f64_s i32.trunc_f64_u i64.extend_i32_s "
           "i64.extend_i32_u i64.trunc_f32_s i64.trunc_f32_u "
           "i64.trunc_f64_s i64.trunc_f64_u f32.convert_i32_s "
           "f32.convert_i32_u f32.convert_i64_s f32.convert_i64_u "
           "f32.demote_f64 f64.convert_i32_s f64.convert_i32_u "
           "f64.convert_i64_s f64.convert_i64_u f64.promote_f32 "
           "i32.reinterpret_f32 i64.reinterpret_f64 "
           "f32.reinterpret_i32 f64.reinterpret_i64 i32.extend8_s "
           "i32.extend16_s i64.extend8_s i64.extend16_s "
           "i64.extend32_s"),
]:
    for _i, _name in enumerate(_names.split()):
        PLAIN[_name] = _base + _i
PLAIN.update({"unreachable": 0x00, "nop": 0x01, "return": 0x0F,
              "drop": 0x1A, "select": 0x1B})

# Loads/stores: mnemonic -> (opcode, natural alignment log2).
MEM = {}
for _base, _names in [
    (0x28, [("i32.load", 2), ("i64.load", 3), ("f32.load", 2),
            ("f64.load", 3), ("i32.load8_s", 0), ("i32.load8_u", 0),
            ("i32.load16_s", 1), ("i32.load16_u", 1),
            ("i64.load8_s", 0), ("i64.load8_u", 0),
            ("i64.load16_s", 1), ("i64.load16_u", 1),
            ("i64.load32_s", 2), ("i64.load32_u", 2)]),
    (0x36, [("i32.store", 2), ("i64.store", 3), ("f32.store", 2),
            ("f64.store", 3), ("i32.store8", 0), ("i32.store16", 1),
            ("i64.store8", 0), ("i64.store16", 1),
            ("i64.store32", 2)]),
]:
    for _i, (_name, _align) in enumerate(_names):
        MEM[_name] = (_base + _i, _align)

REFS = {"call": 0x10, "local.get": 0x20, "local.set": 0x21,
        "local.tee": 0x22, "global.get": 0x23, "global.set": 0x24}


class WatError(Exception):
    pass


def tokenize(text):
    toks, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        if c in " \t\r\n":
            i += 1
        elif text.startswith(";;", i):
            while i < n and text[i] != "\n":
                i += 1
        elif text.startswith("(;", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("(;", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith(";)", i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
            if depth:
                raise WatError("unterminated block comment")
        elif c in "()":
            toks.append(c)
            i += 1
        elif c == '"':
            j, out = i + 1, bytearray()
            while j < n and text[j] != '"':
                if text[j] == "\\":
                    esc = text[j + 1:j + 3]
                    simple = {"n": 10, "t": 9, "r": 13, '"': 34,
                              "'": 39, "\\": 92}
                    if esc[:1] in simple and not (
                            len(esc) == 2 and all(
                                ch in "0123456789abcdefABCDEF"
                                for ch in esc)):
                        out.append(simple[esc[0]])
                        j += 2
                    elif len(esc) == 2 and all(
                            ch in "0123456789abcdefABCDEF" for ch in esc):
                        out.append(int(esc, 16))
                        j += 3
                    else:
                        raise WatError("bad string escape \\%s" % esc)
                else:
                    out.extend(text[j].encode("utf-8"))
                    j += 1
            if j >= n:
                raise WatError("unterminated string")
            toks.append(("str", bytes(out)))
            i = j + 1
        else:
            j = i
            while j < n and text[j] not in " \t\r\n()":
                j += 1
            toks.append(text[i:j])
            i = j
    return toks


def parse(text):
    toks, pos = tokenize(text), [0]

    def one():
        if pos[0] >= len(toks):
            raise WatError("unexpected end of input")
        tok = toks[pos[0]]
        pos[0] += 1
        if tok == "(":
            items = []
            while True:
                if pos[0] >= len(toks):
                    raise WatError("unbalanced (")
                if toks[pos[0]] == ")":
                    pos[0] += 1
                    return items
                items.append(one())
        if tok == ")":
            raise WatError("unbalanced )")
        return tok

    tree = one()
    if pos[0] != len(toks):
        raise WatError("trailing tokens after module")
    return tree


def uleb(value):
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def sleb(value):
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if (value == 0 and not byte & 0x40) or \
                (value == -1 and byte & 0x40):
            out.append(byte)
            return bytes(out)
        out.append(byte | 0x80)


def section(number, payload):
    return bytes([number]) + uleb(len(payload)) + payload


def vec(items):
    return uleb(len(items)) + b"".join(items)


def parse_int(tok):
    sign = 1
    if tok.startswith(("+", "-")):
        sign = -1 if tok[0] == "-" else 1
        tok = tok[1:]
    tok = tok.replace("_", "")
    if tok.startswith(("0x", "0X")):
        return sign * int(tok, 16)
    return sign * int(tok, 10)


def parse_float(tok):
    low = tok.lower().replace("_", "")
    if low in ("inf", "+inf"):
        return float("inf")
    if low == "-inf":
        return float("-inf")
    if low.startswith(("nan", "+nan", "-nan")):
        return float("nan")
    cleaned = tok.replace("_", "")
    if cleaned.lower().lstrip("+-").startswith("0x"):
        return float.fromhex(cleaned)
    return float(cleaned)


class Func:
    def __init__(self):
        self.name = None
        self.export = None
        self.params = []       # [(name or None, type)]
        self.results = []
        self.locals = []       # [(name or None, type)]
        self.body = []         # raw items after declarations
        self.imported = None   # (module, field)


def read_signature(func, items):
    """Consume (export ..)/(param ..)/(result ..) from items."""
    rest = []
    for item in items:
        if rest:
            # Declarations only lead a function; a folded
            # (result ...) inside the body is an instruction
            # type use, never part of the signature.
            rest.append(item)
            continue
        if isinstance(item, list) and item and item[0] == "export":
            func.export = item[1][1].decode("utf-8")
        elif isinstance(item, list) and item and item[0] == "param":
            args = item[1:]
            if args and isinstance(args[0], str) and \
                    args[0].startswith("$"):
                if len(args) != 2:
                    raise WatError("named param needs one type")
                func.params.append((args[0], args[1]))
            else:
                for ty in args:
                    func.params.append((None, ty))
        elif isinstance(item, list) and item and item[0] == "result":
            func.results.extend(item[1:])
        elif isinstance(item, list) and item and item[0] == "local":
            args = item[1:]
            if args and isinstance(args[0], str) and \
                    args[0].startswith("$"):
                if len(args) != 2:
                    raise WatError("named local needs one type")
                func.locals.append((args[0], args[1]))
            else:
                for ty in args:
                    func.locals.append((None, ty))
        else:
            rest.append(item)
    return rest


def assemble(text):
    module = parse(text)
    if not module or module[0] != "module":
        raise WatError("expected (module ...)")
    funcs, globals_, memory, datas, exports = [], [], None, [], []
    memory_import = None
    named_types = {}   # $name -> (params tuple, results tuple)
    table = None       # (name, export, minimum, maximum)
    elems = []         # (offset, [func ref, ...])

    def parse_memory(items):
        # [name] [(export "x")] min [max] [shared]
        export = None
        if items and isinstance(items[0], str) and \
                items[0].startswith("$"):
            items = items[1:]
        if items and isinstance(items[0], list) and \
                items[0][0] == "export":
            export = items[0][1][1].decode("utf-8")
            items = items[1:]
        shared = bool(items) and items[-1] == "shared"
        if shared:
            items = items[:-1]
        if not 1 <= len(items) <= 2:
            raise WatError("memory needs min [max] [shared]")
        maximum = parse_int(items[1]) if len(items) == 2 else None
        if shared and maximum is None:
            raise WatError("shared memory needs a maximum")
        return export, parse_int(items[0]), maximum, shared

    def memory_limits(minimum, maximum, shared):
        flag = (1 if maximum is not None else 0) | \
            (2 if shared else 0)
        out = bytes([flag]) + uleb(minimum)
        if maximum is not None:
            out += uleb(maximum)
        return out
    for field in module[1:]:
        if not isinstance(field, list) or not field:
            raise WatError("bad module field %r" % (field,))
        head = field[0]
        if head == "import":
            mod = field[1][1].decode("utf-8")
            name = field[2][1].decode("utf-8")
            desc = field[3]
            if desc[0] == "memory":
                if memory is not None or \
                        memory_import is not None:
                    raise WatError("duplicate memory")
                _, minimum, maximum, shared = \
                    parse_memory(desc[1:])
                memory_import = (mod, name, minimum,
                                 maximum, shared)
                continue
            if desc[0] != "func":
                raise WatError(
                    "only func/memory imports are supported")
            func = Func()
            func.imported = (mod, name)
            items = desc[1:]
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                func.name, items = items[0], items[1:]
            read_signature(func, items)
            funcs.append(func)
        elif head == "func":
            func = Func()
            items = field[1:]
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                func.name, items = items[0], items[1:]
            func.body = read_signature(func, items)
            funcs.append(func)
        elif head == "memory":
            if memory is not None or memory_import is not None:
                raise WatError("duplicate memory")
            memory = parse_memory(field[1:])
        elif head == "global":
            items = field[1:]
            name = None
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                name, items = items[0], items[1:]
            if items and isinstance(items[0], list) and \
                    items[0][0] == "export":
                items = items[1:]
            ty, mutable = items[0], False
            if isinstance(ty, list) and ty[0] == "mut":
                ty, mutable = ty[1], True
            init = items[1]
            if not (isinstance(init, list) and
                    init[0] in ("i32.const", "i64.const",
                                "f32.const", "f64.const")):
                raise WatError("global init must be a const")
            globals_.append((name, ty, mutable, init))
        elif head == "data":
            items = field[1:]
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                items = items[1:]
            offset = items[0]
            if not (isinstance(offset, list) and
                    offset[0] == "i32.const"):
                raise WatError("data offset must be (i32.const N)")
            blob = b"".join(part[1] for part in items[1:])
            datas.append((parse_int(offset[1]), blob))
        elif head == "type":
            items = field[1:]
            name = None
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                name, items = items[0], items[1:]
            if len(items) != 1 or not isinstance(items[0], list) \
                    or items[0][0] != "func":
                raise WatError("type needs one (func ...)")
            sig_func = Func()
            read_signature(sig_func, items[0][1:])
            sig = (tuple(ty for _, ty in sig_func.params),
                   tuple(sig_func.results))
            if name is not None:
                if name in named_types and \
                        named_types[name] != sig:
                    raise WatError("duplicate type %s" % name)
                named_types[name] = sig
        elif head == "table":
            if table is not None:
                raise WatError("duplicate table")
            items = field[1:]
            name, export = None, None
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                name, items = items[0], items[1:]
            if items and isinstance(items[0], list) and \
                    items[0][0] == "export":
                export = items[0][1][1].decode("utf-8")
                items = items[1:]
            if not items or items[-1] != "funcref" or \
                    not 2 <= len(items) <= 3:
                raise WatError(
                    "table needs min [max] funcref")
            maximum = parse_int(items[1]) \
                if len(items) == 3 else None
            table = (name, export, parse_int(items[0]), maximum)
        elif head == "elem":
            items = field[1:]
            if items and isinstance(items[0], str) and \
                    items[0].startswith("$"):
                items = items[1:]
            if items and isinstance(items[0], list) and \
                    items[0][0] == "table":
                items = items[1:]
            if not items or not isinstance(items[0], list) or \
                    items[0][0] != "i32.const":
                raise WatError(
                    "elem offset must be (i32.const N)")
            refs = items[1:]
            if refs and refs[0] == "func":
                refs = refs[1:]
            elems.append((parse_int(items[0][1]), refs))
        elif head == "export":
            name = field[1][1].decode("utf-8")
            desc = field[2]
            exports.append((name, desc[0], desc[1]))
        else:
            raise WatError("unsupported module field %r" % (head,))

    func_index = {f.name: i for i, f in enumerate(funcs) if f.name}
    global_index = {g[0]: i for i, g in enumerate(globals_) if g[0]}

    types, type_index = [], {}
    for sig in named_types.values():
        if sig not in type_index:
            type_index[sig] = len(types)
            types.append(sig)
    for func in funcs:
        sig = (tuple(ty for _, ty in func.params), tuple(func.results))
        if sig not in type_index:
            type_index[sig] = len(types)
            types.append(sig)

    def encode_body(func):
        local_index = {}
        for i, (name, _) in enumerate(func.params + func.locals):
            if name:
                local_index[name] = i
        out = bytearray()
        labels = []  # innermost last; entries are name or None

        def ref_index(tok, table, what):
            if isinstance(tok, str) and tok.startswith("$"):
                if tok not in table:
                    raise WatError("unknown %s %s" % (what, tok))
                return table[tok]
            return parse_int(tok)

        def label_depth(tok):
            if isinstance(tok, str) and tok.startswith("$"):
                for depth in range(len(labels)):
                    if labels[len(labels) - 1 - depth] == tok:
                        return depth
                raise WatError("unknown label %s" % tok)
            return parse_int(tok)

        def block_type(items):
            """items after block/loop/if head; returns (label, bytes,
            remaining items)."""
            label, results, params = None, [], []
            rest = list(items)
            if rest and isinstance(rest[0], str) and \
                    rest[0].startswith("$"):
                label, rest = rest[0], rest[1:]
            while rest and isinstance(rest[0], list) and rest[0] and \
                    rest[0][0] in ("result", "param"):
                if rest[0][0] == "result":
                    results.extend(rest[0][1:])
                else:
                    params.extend(rest[0][1:])
                rest = rest[1:]
            if not params and not results:
                return label, b"\x40", rest
            if not params and len(results) == 1:
                return label, bytes([VALTYPES[results[0]]]), rest
            sig = (tuple(params), tuple(results))
            if sig not in type_index:
                raise WatError("block type %r not a func type" % (sig,))
            return label, sleb(type_index[sig]), rest

        def emit_seq(items):
            i = 0
            while i < len(items):
                i = emit_one(items, i)

        def emit_structured(items, i):
            """Plain block/loop/if ... [else ...] end in a sequence."""
            op = items[i]
            j = i + 1
            head = []
            if j < len(items) and isinstance(items[j], str) and \
                    items[j].startswith("$"):
                head.append(items[j])
                j += 1
            while j < len(items) and isinstance(items[j], list) and \
                    items[j] and items[j][0] in ("result", "param"):
                head.append(items[j])
                j += 1
            label, btype, _ = block_type(head)
            depth, k, else_at = 1, j, None
            while k < len(items):
                item = items[k]
                if item in ("block", "loop", "if"):
                    depth += 1
                elif item == "else" and depth == 1:
                    else_at = k
                elif item == "end":
                    depth -= 1
                    if depth == 0:
                        break
                k += 1
            if depth != 0:
                raise WatError("unclosed plain %s" % op)
            out.append({"block": 0x02, "loop": 0x03, "if": 0x04}[op])
            out.extend(btype)
            labels.append(label)
            if else_at is None:
                emit_seq(items[j:k])
            else:
                emit_seq(items[j:else_at])
                out.append(0x05)
                emit_seq(items[else_at + 1:k])
            labels.pop()
            out.append(0x0B)
            return k + 1

        def emit_one(items, i):
            item = items[i]
            if isinstance(item, list):
                emit_folded(item)
                return i + 1
            op = item
            if op in ("block", "loop", "if"):
                return emit_structured(items, i)
            if op in PLAIN:
                out.append(PLAIN[op])
                return i + 1
            if op in REFS:
                out.append(REFS[op])
                table = func_index if op == "call" else \
                    local_index if op.startswith("local") else \
                    global_index
                out.extend(uleb(ref_index(items[i + 1], table, op)))
                return i + 2
            if op in ("br", "br_if"):
                out.append(0x0C if op == "br" else 0x0D)
                out.extend(uleb(label_depth(items[i + 1])))
                return i + 2
            if op in ("i32.const", "i64.const"):
                out.append(0x41 if op == "i32.const" else 0x42)
                out.extend(sleb(parse_int(items[i + 1])))
                return i + 2
            if op in ("f32.const", "f64.const"):
                out.append(0x43 if op == "f32.const" else 0x44)
                fmt = "<f" if op == "f32.const" else "<d"
                out.extend(struct.pack(fmt, parse_float(items[i + 1])))
                return i + 2
            if op == "call_indirect":
                # call_indirect (type $name) [table $t]: the
                # type use names a declared (type ...) whose
                # signature indexes the type section.
                spec = items[i + 1]
                if not isinstance(spec, list) or \
                        spec[0] != "type" or len(spec) != 2:
                    raise WatError(
                        "call_indirect needs (type $name)")
                if spec[1] not in named_types:
                    raise WatError(
                        "unknown type %s" % (spec[1],))
                out.append(0x11)
                out.extend(uleb(
                    type_index[named_types[spec[1]]]))
                out.append(0)  # table index 0
                return i + 2
            if op in MEM:
                opcode, align = MEM[op]
                offset, j = 0, i + 1
                while j < len(items) and isinstance(items[j], str) and \
                        ("=" in items[j]):
                    key, _, value = items[j].partition("=")
                    if key == "offset":
                        offset = parse_int(value)
                    elif key == "align":
                        align = parse_int(value).bit_length() - 1
                    else:
                        raise WatError("bad memarg %s" % items[j])
                    j += 1
                out.append(opcode)
                out.extend(uleb(align))
                out.extend(uleb(offset))
                return j
            if op in ("memory.size", "memory.grow"):
                out.append(0x3F if op == "memory.size" else 0x40)
                out.append(0)
                return i + 1
            raise WatError("unsupported instruction %r" % (op,))

        def emit_folded(item):
            if not item:
                raise WatError("empty folded instruction")
            op = item[0]
            if op in ("block", "loop"):
                label, btype, rest = block_type(item[1:])
                out.append(0x02 if op == "block" else 0x03)
                out.extend(btype)
                labels.append(label)
                emit_seq(rest)
                labels.pop()
                out.append(0x0B)
                return
            if op == "if":
                label, btype, rest = block_type(item[1:])
                cond, then, otherwise = [], [], []
                for part in rest:
                    if isinstance(part, list) and part and \
                            part[0] == "then":
                        then = part[1:]
                    elif isinstance(part, list) and part and \
                            part[0] == "else":
                        otherwise = part[1:]
                    else:
                        cond.append(part)
                emit_seq(cond)
                out.append(0x04)
                out.extend(btype)
                labels.append(label)
                emit_seq(then)
                if otherwise:
                    out.append(0x05)
                    emit_seq(otherwise)
                labels.pop()
                out.append(0x0B)
                return
            # Folded plain instruction: operands first, then the op.
            # Split immediates from operand expressions.
            args = item[1:]
            if op in PLAIN or op in ("memory.size", "memory.grow"):
                emit_seq(args)
                emit_one([op], 0)
            elif op == "call_indirect":
                emit_seq(args[1:])
                emit_one([op, args[0]], 0)
            elif op in REFS or op in ("br", "br_if") or \
                    op in ("i32.const", "i64.const", "f32.const",
                           "f64.const"):
                emit_seq(args[1:])
                emit_one([op, args[0]], 0)
            elif op in MEM:
                memargs = [a for a in args
                           if isinstance(a, str) and "=" in a]
                operands = [a for a in args if a not in memargs]
                emit_seq(operands)
                emit_one([op] + memargs, 0)
            else:
                raise WatError("unsupported folded instruction %r"
                               % (op,))

        emit_seq(func.body)
        out.append(0x0B)
        # Local declarations grouped by type runs.
        groups = []
        for _, ty in func.locals:
            if groups and groups[-1][1] == ty:
                groups[-1][0] += 1
            else:
                groups.append([1, ty])
        decl = vec([uleb(count) + bytes([VALTYPES[ty]])
                    for count, ty in groups])
        return decl + bytes(out)

    out = bytearray(b"\x00asm\x01\x00\x00\x00")
    out.extend(section(1, vec([
        b"\x60" + vec([bytes([VALTYPES[ty]]) for ty in params]) +
        vec([bytes([VALTYPES[ty]]) for ty in results])
        for params, results in types])))
    imports = [f for f in funcs if f.imported]
    if imports or memory_import is not None:
        entries = []
        for func in imports:
            mod, name = func.imported
            sig = (tuple(ty for _, ty in func.params),
                   tuple(func.results))
            entries.append(
                uleb(len(mod)) + mod.encode() +
                uleb(len(name)) + name.encode() +
                b"\x00" + uleb(type_index[sig]))
        if memory_import is not None:
            mod, name, minimum, maximum, shared = \
                memory_import
            entries.append(
                uleb(len(mod)) + mod.encode() +
                uleb(len(name)) + name.encode() +
                b"\x02" +
                memory_limits(minimum, maximum, shared))
        out.extend(section(2, vec(entries)))
    defined = [f for f in funcs if not f.imported]
    if defined:
        out.extend(section(3, vec([
            uleb(type_index[(tuple(ty for _, ty in f.params),
                             tuple(f.results))]) for f in defined])))
    if table is not None:
        _, _, minimum, maximum = table
        limits = bytes([1 if maximum is not None else 0]) + \
            uleb(minimum)
        if maximum is not None:
            limits += uleb(maximum)
        out.extend(section(4, vec([b"\x70" + limits])))
    if memory is not None:
        _, minimum, maximum, shared = memory
        out.extend(section(5, vec([
            memory_limits(minimum, maximum, shared)])))
    if globals_:
        entries = []
        for _, ty, mutable, init in globals_:
            opcode = {"i32.const": 0x41, "i64.const": 0x42,
                      "f32.const": 0x43, "f64.const": 0x44}[init[0]]
            if init[0] in ("i32.const", "i64.const"):
                value = sleb(parse_int(init[1]))
            else:
                fmt = "<f" if init[0] == "f32.const" else "<d"
                value = struct.pack(fmt, parse_float(init[1]))
            entries.append(bytes([VALTYPES[ty], 1 if mutable else 0,
                                  opcode]) + value + b"\x0B")
        out.extend(section(6, vec(entries)))
    export_entries = []
    for i, func in enumerate(funcs):
        if func.export:
            export_entries.append(
                uleb(len(func.export)) + func.export.encode() +
                b"\x00" + uleb(i))
    if memory is not None and memory[0]:
        export_entries.append(
            uleb(len(memory[0])) + memory[0].encode() + b"\x02\x00")
    if table is not None and table[1]:
        export_entries.append(
            uleb(len(table[1])) + table[1].encode() + b"\x01\x00")
    for name, kind, ref in exports:
        kinds = {"func": 0, "table": 1, "memory": 2, "global": 3}
        index = func_index[ref] if kind == "func" else \
            global_index[ref] if kind == "global" else \
            0 if kind == "table" else parse_int(ref)
        export_entries.append(
            uleb(len(name)) + name.encode() +
            bytes([kinds[kind]]) + uleb(index))
    if export_entries:
        out.extend(section(7, vec(export_entries)))
    if elems:
        entries = []
        for offset, refs in elems:
            indices = []
            for ref in refs:
                if ref not in func_index:
                    raise WatError("unknown elem func %s" % ref)
                indices.append(uleb(func_index[ref]))
            entries.append(b"\x00\x41" + sleb(offset) + b"\x0B" +
                           vec(indices))
        out.extend(section(9, vec(entries)))
    if defined:
        bodies = []
        for func in defined:
            body = encode_body(func)
            bodies.append(uleb(len(body)) + body)
        out.extend(section(10, vec(bodies)))
    if datas:
        entries = []
        for offset, blob in datas:
            entries.append(b"\x00\x41" + sleb(offset) + b"\x0B" +
                           uleb(len(blob)) + blob)
        out.extend(section(11, vec(entries)))
    return bytes(out)


HOST_JS = r"""
const fs = require("fs");
const crypto = require("crypto");
const { spawnSync } = require("child_process");
const { Worker, isMainThread, workerData, threadId } =
  require("worker_threads");
// The same host file runs the main instance and every spawn
// Worker: the main thread reads the module from argv, a
// worker gets the bytes, the import list, the shared memory
// and its spawn job (dispatch id, closure, Future) through
// workerData. Reserved shared-memory cells below the data
// segments (1024) and heap: 0 the heap pointer the module
// seeds through gw_thread_init, 4/8 the tcp daemon
// response/request locks, 12 the tcp daemon pid, 16 the
// tcp daemon directory length with its bytes at 20.
const spawnJob = isMainThread ? null : workerData.spawn;
const bytes = isMainThread
  ? fs.readFileSync(process.argv[2])
  : Buffer.from(workerData.bytes);
const imports = isMainThread
  ? JSON.parse(process.argv[3] || "[]")
  : workerData.imports;
const memorySpec = isMainThread
  ? JSON.parse(process.argv[4] || "null") : null;
const exitFile = isMainThread
  ? process.argv[5] : workerData.exitFile;
function hostExit(code) {
  // process.exit in a Worker ends only that worker, but a
  // gw exit ends the process from any thread: record the
  // code where wat-run.py reads it back as the program
  // exit code, then kill the whole process. The tcp
  // daemon goes first either way: it inherits the stderr
  // pipe wat-run.py reads to EOF, so leaving it alive
  // would hang the runner after the program has ended
  // (an assert or bounds abort after any tcp call).
  try { tcpShutdown(true); } catch (err) {}
  if (!isMainThread && exitFile) {
    try {
      fs.writeFileSync(exitFile, String(Number(code)));
    } catch (err) {}
    try { process.kill(process.pid, "SIGKILL"); }
    catch (err) {}
  }
  process.exit(Number(code));
}
let sharedMemory = null;
if (!isMainThread) {
  sharedMemory = workerData.memory;
} else if (memorySpec) {
  sharedMemory = new WebAssembly.Memory({
    initial: memorySpec.min,
    maximum: memorySpec.max === null
      ? undefined : memorySpec.max,
    shared: !!memorySpec.shared });
}
const workers = new Set();
const programArgs = isMainThread
  ? JSON.parse(process.argv[6] || "[]")
  : workerData.programArgs;
let instance = null;
function mem() {
  return new Uint8Array(
    (sharedMemory || instance.exports.memory).buffer);
}
function i32view() {
  const buf = (sharedMemory || instance.exports.memory)
    .buffer;
  return new Int32Array(buf, 0, Math.floor(buf.byteLength / 4));
}
function isShared() {
  const buf = (sharedMemory || instance.exports.memory)
    .buffer;
  return typeof SharedArrayBuffer !== "undefined" &&
    buf instanceof SharedArrayBuffer;
}
function failFuture(future, message) {
  // A spawn thread that traps outside the module's own
  // exception capture completes its Future as a failure
  // with this message, so await rethrows it instead of
  // waiting forever. Kind 0 matches no typed catch; the
  // untyped catch reads the message slot.
  try {
    const idx = (future + 36) / 4;
    if (Atomics.load(i32view(), idx) !== 0) return;
    let msgPtr = 0;
    try { msgPtr = allocStr(message); } catch (err) {}
    const view = new DataView(mem().buffer);
    view.setBigInt64(future + 12, 1n, true);
    view.setBigInt64(future + 20, 0n, true);
    view.setBigInt64(future + 28, BigInt(msgPtr), true);
    Atomics.store(i32view(), idx, 1);
    Atomics.notify(i32view(), idx);
  } catch (err) {}
}
function spawnThread(id, closure, future) {
  try {
    const worker = new Worker(__filename, { workerData: {
      bytes, imports, memory: sharedMemory, exitFile,
      programArgs,
      spawn: { id, closure, future } } });
    workers.add(worker);
    worker.on("exit", () => workers.delete(worker));
    worker.on("error", (err) => {
      workers.delete(worker);
      failFuture(future,
        "spawn thread failed: " + err.message);
    });
    return 1;
  } catch (err) {
    return 0;
  }
}
function readStr(ptr) {
  const m = mem();
  const len = new DataView(m.buffer).getInt32(ptr, true);
  return Buffer.from(m.subarray(ptr + 4, ptr + 4 + len))
    .toString("utf8");
}
// The native env builtins pass names and set values through
// C strings, so both truncate at the first NUL byte.
function readCStr(ptr) {
  const text = readStr(ptr);
  const nul = text.indexOf("\0");
  return nul < 0 ? text : text.slice(0, nul);
}
function allocBytes(buf) {
  const ptr = instance.exports.gw_alloc(4 + buf.length);
  const m = mem();
  new DataView(m.buffer).setInt32(ptr, buf.length, true);
  m.set(buf, ptr + 4);
  return ptr;
}
function allocStr(text) {
  return allocBytes(Buffer.from(text, "utf8"));
}
function allocResult(ok, text) {
  const payload = allocStr(text);
  const ptr = instance.exports.gw_alloc(20);
  const view = new DataView(mem().buffer);
  view.setInt32(ptr, 2, true);
  view.setBigInt64(ptr + 4, ok ? 1n : 0n, true);
  view.setBigInt64(ptr + 12, BigInt(payload), true);
  return ptr;
}
const HTTP_CHILD = `
const net = require("net");
const [method, host, portS, path, hostport, body, ctype,
  timeoutS] = process.argv.slice(1);
const timeout = Math.max(1, Number(timeoutS));
const chunks = [];
let done = false;
const sock = net.connect(Number(portS), host);
function finish(code) {
  if (done) return;
  done = true;
  if (code === 0) process.stdout.write(Buffer.concat(chunks));
  process.exit(code);
}
sock.setTimeout(timeout, () => { sock.destroy(); finish(0); });
sock.on("error", () => finish(chunks.length ? 0 : 2));
sock.on("connect", () => {
  let req;
  if (method === "POST") {
    req = "POST " + path + " HTTP/1.1\\r\\nHost: " + hostport +
      "\\r\\nContent-Type: " + ctype +
      "\\r\\nContent-Length: " + Buffer.byteLength(body) +
      "\\r\\nConnection: close\\r\\n\\r\\n" + body;
  } else {
    req = "GET " + path + " HTTP/1.1\\r\\nHost: " + hostport +
      "\\r\\nConnection: close\\r\\nUser-Agent: GwejhCode/0.8\\r\\n\\r\\n";
  }
  sock.write(req, (err) => { if (err) finish(3); });
});
sock.on("data", (chunk) => {
  chunks.push(chunk);
  const total = chunks.reduce((a, c) => a + c.length, 0);
  if (total > 16777216) { sock.destroy(); finish(4); }
});
sock.on("end", () => finish(0));
sock.on("close", () => finish(0));
`;
function httpRequest(method, url, body, ctype, timeoutMs) {
  const httpsMsg = method === "POST"
    ? "https not supported by std:http; use std:https"
    : "https not supported by std:http; use TLS stack";
  if (url.startsWith("https://")) {
    return allocResult(false, httpsMsg);
  }
  if (!url.startsWith("http://")) {
    return allocResult(false, "url must start with http://");
  }
  const rest = url.slice(7);
  const slash = rest.indexOf("/");
  const hostport = slash < 0 ? rest : rest.slice(0, slash);
  const path = slash < 0 ? "/" : rest.slice(slash);
  const colon = hostport.indexOf(":");
  const host = colon < 0 ? hostport : hostport.slice(0, colon);
  const port = colon < 0 ? 80
    : parseInt(hostport.slice(colon + 1), 10);
  if (!host || !(port >= 1 && port <= 65535)) {
    return allocResult(false, "bad host or port");
  }
  const timeout = Number(timeoutMs);
  const proc = spawnSync(process.execPath,
    ["-e", HTTP_CHILD, method, host, String(port), path,
     hostport, body, ctype, String(timeout)],
    { timeout: Math.max(1000, timeout + 5000),
      maxBuffer: 32 * 1024 * 1024 });
  if (proc.status === 2 || proc.error) {
    return allocResult(false, "connect failed");
  }
  if (proc.status === 3) {
    return allocResult(false, "send failed");
  }
  if (proc.status === 4) {
    return allocResult(false, "response too large");
  }
  if (proc.status !== 0) {
    return allocResult(false, "connect failed");
  }
  const payload = allocBytes(proc.stdout || Buffer.alloc(0));
  const ptr = instance.exports.gw_alloc(20);
  const view = new DataView(mem().buffer);
  view.setInt32(ptr, 2, true);
  view.setBigInt64(ptr + 4, 1n, true);
  view.setBigInt64(ptr + 12, BigInt(payload), true);
  return ptr;
}
function printfHost(fmtPtr, ...args) {
  const fmt = readCStr(fmtPtr);
  let ai = 0;
  const out = fmt.replace(
    /%([-+ 0#]*)(\d+)?(?:\.(\d+))?(ll|l)?([difgsc%])/g,
    (whole, flags, width, prec, _len, conv) => {
      if (conv === "%") return "%";
      const arg = args[ai++];
      let text;
      if (conv === "s") text = readCStr(arg);
      else if (conv === "c") text = String.fromCharCode(
        Number(arg) & 0xff);
      else if (conv === "f") text = Number(arg).toFixed(
        prec === undefined ? 6 : Number(prec));
      else if (conv === "g") text = String(Number(arg));
      else text = BigInt(arg).toString();
      const w = width ? Number(width) : 0;
      if (text.length < w) {
        const pad = flags.includes("0") &&
          !flags.includes("-") && conv !== "s"
          ? "0".repeat(w - text.length)
          : " ".repeat(w - text.length);
        text = flags.includes("-") ? text + pad : pad + text;
      }
      return text;
    });
  fs.writeSync(1, out);
  return BigInt(Buffer.byteLength(out));
}
const MATH = {
  sqrt: Math.sqrt, floor: Math.floor, ceil: Math.ceil,
  fabs: Math.abs, pow: Math.pow, sin: Math.sin,
  cos: Math.cos, tan: Math.tan, asin: Math.asin,
  acos: Math.acos, atan: Math.atan, atan2: Math.atan2,
  log: Math.log, exp: Math.exp, trunc: Math.trunc,
  round: (x) => Math.sign(x) * Math.round(Math.abs(x)),
  hypot: Math.hypot, fmod: (a, b) => a % b,
};

function readBuf(ptr) {
  const m = mem();
  const len = new DataView(m.buffer).getInt32(ptr, true);
  return Buffer.from(m.subarray(ptr + 4, ptr + 4 + len));
}
function readIntArray(ptr) {
  const view = new DataView(mem().buffer);
  const len = view.getInt32(ptr, true);
  const out = [];
  for (let i = 0; i < len; i++) {
    const v = view.getBigInt64(ptr + 4 + 8 * i, true);
    // A huge fd must not truncate to a real one: anything
    // outside the native valid-fd range crosses as -2, which
    // the daemon answers -1 for, as natively.
    out.push(v >= 0n && v <= 2147483647n ? Number(v) : -2);
  }
  return out;
}
function pollTimeout(timeout) {
  if (timeout < 0n) return -1;
  return timeout > 2147483647n ? 2147483647 : Number(timeout);
}
function allocIntArray(items) {
  const ptr = instance.exports.gw_alloc(4 + 8 * items.length);
  const view = new DataView(mem().buffer);
  view.setInt32(ptr, items.length, true);
  items.forEach((item, i) =>
    view.setBigInt64(ptr + 4 + 8 * i, BigInt(item), true));
  return ptr;
}
function allocBytesArray(items) {
  const ptrs = items.map((item) => allocBytes(item));
  const ptr = instance.exports.gw_alloc(4 + 8 * ptrs.length);
  const view = new DataView(mem().buffer);
  view.setInt32(ptr, ptrs.length, true);
  ptrs.forEach((item, i) =>
    view.setBigInt64(ptr + 4 + 8 * i, BigInt(item), true));
  return ptr;
}
function allocStrArray(items) {
  const ptrs = items.map((item) => allocStr(item));
  const ptr = instance.exports.gw_alloc(4 + 8 * ptrs.length);
  const view = new DataView(mem().buffer);
  view.setInt32(ptr, ptrs.length, true);
  ptrs.forEach((item, i) =>
    view.setBigInt64(ptr + 4 + 8 * i, BigInt(item), true));
  return ptr;
}
// Random host, native semantics: rand_int is uniform on the
// inclusive [lo, hi] (rejection sampling over the full u64
// range, so the whole i64 span works), rand_float is [0, 1)
// with 53 bits, rand_bytes is raw bytes. The bounds
// failures (lo > hi, negative length) never reach here:
// the emitter throws them in-module.
function randU64() {
  return crypto.randomBytes(8).readBigUInt64LE(0);
}
function randIntHost(lo, hi) {
  const span = hi - lo + 1n; // 1 .. 2^64
  if (span === 1n) return lo;
  const limit = (1n << 64n) % span;
  for (;;) {
    const v = randU64();
    if (v >= limit) return lo + (v % span);
  }
}
// Clock-format host: the native civil-date arithmetic
// (proleptic Gregorian, floor division) in BigInt, so
// negative and far dates match the C runtime exactly.
function floorDiv(a, b) {
  const q = a / b;
  return (a % b !== 0n && (a < 0n) !== (b < 0n)) ? q - 1n : q;
}
function civilFromDays(days) {
  const z = days + 719468n;
  const era = floorDiv(z, 146097n);
  const doe = z - era * 146097n;
  const yoe = (doe - doe / 1460n + doe / 36524n -
    doe / 146096n) / 365n;
  const y = yoe + era * 400n;
  const doy = doe - (365n * yoe + yoe / 4n - yoe / 100n);
  const mp = (5n * doy + 2n) / 153n;
  const day = doy - (153n * mp + 2n) / 5n + 1n;
  const month = mp + (mp < 10n ? 3n : -9n);
  return [y + (month <= 2n ? 1n : 0n), month, day];
}
function daysFromCivil(year, month, day) {
  const y = year - (month <= 2n ? 1n : 0n);
  const era = floorDiv(y, 400n);
  const yoe = y - era * 400n;
  const mp = month + (month > 2n ? -3n : 9n);
  const doy = (153n * mp + 2n) / 5n + day - 1n;
  const doe = yoe * 365n + yoe / 4n - yoe / 100n + doy;
  return era * 146097n + doe - 719468n;
}
function isLeap(y) {
  return (y % 4n === 0n && y % 100n !== 0n) || y % 400n === 0n;
}
function daysInMonth(y, m) {
  const days = [31n, 28n, 31n, 30n, 31n, 30n, 31n, 31n, 30n,
    31n, 30n, 31n];
  return m === 2n && isLeap(y) ? 29n : days[Number(m) - 1];
}
// [year, month, day, hour, minute, second, weekday] at
// UTC+7 for an epoch-millisecond count; weekday Monday=1 ..
// Sunday=7, as natively.
function wibParts(ms) {
  const local = ms + 25200000n;
  const days = floorDiv(local, 86400000n);
  const rem = local - days * 86400000n;
  const [y, mo, d] = civilFromDays(days);
  let wd = (days + 4n) % 7n; // 1970-01-01 Thursday; 0=Sunday
  if (wd < 0n) wd += 7n;
  return [y, mo, d, rem / 3600000n, (rem / 60000n) % 60n,
    (rem / 1000n) % 60n, wd === 0n ? 7n : wd];
}
function pad2(v) { return v.toString().padStart(2, "0"); }
function padYear(y) {
  // printf %04lld: the sign counts in the width.
  if (y < 0n) return "-" + (-y).toString().padStart(3, "0");
  return y.toString().padStart(4, "0");
}
function formatWib(ms) {
  const p = wibParts(ms);
  return padYear(p[0]) + "-" + pad2(p[1]) + "-" + pad2(p[2]) +
    " " + pad2(p[3]) + ":" + pad2(p[4]) + ":" + pad2(p[5]) +
    " WIB";
}
// Split epoch seconds at an offset; null when the offset is
// out of range, as natively.
function dateSplit(epoch, offsetMin) {
  if (offsetMin < -720n || offsetMin > 840n) return null;
  const t = epoch + offsetMin * 60n;
  const days = floorDiv(t, 86400n);
  const secs = t - days * 86400n;
  const [y, mo, d] = civilFromDays(days);
  return [y, mo, d, secs / 3600n, (secs % 3600n) / 60n,
    secs % 60n];
}
function parseDateHost(ptr) {
  // Native grammar: 3..6 unsigned fields separated by one
  // of - space : T, the whole string consumed, WIB. The
  // result is the int? object itself (one slot, or null),
  // since any millisecond count is a valid some.
  const text = readStr(ptr);
  const v = [0n, 0n, 0n, 0n, 0n, 0n];
  let i = 0;
  let fields = 0;
  while (i < text.length && fields < 6) {
    if (text[i] < "0" || text[i] > "9") break;
    let n = 0n;
    while (i < text.length && text[i] >= "0" &&
        text[i] <= "9") {
      n = n * 10n + BigInt(text.charCodeAt(i) - 48);
      i++;
    }
    v[fields++] = n;
    if (i < text.length && "- :T".includes(text[i])) i++;
    else break;
  }
  if (fields < 3 || i !== text.length) return 0;
  if (v[1] < 1n || v[1] > 12n || v[2] < 1n || v[2] > 31n ||
      v[3] > 23n || v[4] > 59n || v[5] > 60n) return 0;
  const days = daysFromCivil(v[0], v[1], v[2]);
  const back = civilFromDays(days);
  if (back[0] !== v[0] || back[1] !== v[1] ||
      back[2] !== v[2]) return 0;
  const ms = days * 86400000n +
    ((v[3] - 7n) * 3600n + v[4] * 60n + v[5]) * 1000n;
  if (ms < -(1n << 63n) || ms > (1n << 63n) - 1n) return 0;
  const out = instance.exports.gw_alloc(12);
  const view = new DataView(mem().buffer);
  view.setInt32(out, 1, true);
  view.setBigInt64(out + 4, ms, true);
  return out;
}
// Tcp host: Node sockets are async and the Wasm imports are
// synchronous, so a small Python daemon owns the sockets and
// answers one JSON request per line over two FIFOs (the fds
// are handed to the child as stdin/stdout; this process
// writes requests and reads replies synchronously). Failure
// values mirror the native runtime: -1 fd, empty bytes on
// timeout/EOF/error, poll 1/0/-1. The daemon starts lazily
// on the first tcp import actually called. With a shared
// memory there is still one daemon for every thread (an fd
// opened on one thread is usable on another, as natively),
// and it handles each request on its own Python thread, so
// a blocking accept/recv on one gw thread never stalls a
// connect/send on another. Requests carry an id; the
// request write and the response read hold separate shared
// lock cells (8 and 4), and a thread that reads another
// thread's response first stashes it in the daemon
// directory for its owner. The first thread to need tcp
// records the daemon directory and pid in the reserved
// cells at 16/20 and 12 for the others and for main-thread
// shutdown.
const TCP_DAEMON = [
  "import sys, socket, select, json, base64, threading",
  "state_lock = threading.Lock()",
  "write_lock = threading.Lock()",
  "socks = {}",
  "flags = {}",
  "reactors = {}",
  "next_reactor = [1]",
  "next_fd = [3]",
  "def register(sock):",
  "    with state_lock:",
  "        fd = next_fd[0]; next_fd[0] += 1",
  "        socks[fd] = sock; flags[fd] = False",
  "    return fd",
  "def handle(req):",
  "    op = req[0]",
  "    if op == 'connect':",
  "        host, port, timeout = req[1], req[2], req[3]",
  "        if port < 1 or port > 65535: return -1",
  "        try:",
  "            if timeout is None:",
  "                sock = socket.create_connection((host, port))",
  "            else:",
  "                sock = socket.create_connection((host, port),",
  "                    timeout=max(timeout, 0) / 1000.0)",
  "                sock.settimeout(None)",
  "        except OSError:",
  "            return -1",
  "        return register(sock)",
  "    if op == 'listen':",
  "        port = req[1]",
  "        if port < 0 or port > 65535: return -1",
  "        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)",
  "        sock.setsockopt(socket.SOL_SOCKET,",
  "            socket.SO_REUSEADDR, 1)",
  "        try:",
  "            sock.bind(('0.0.0.0', port)); sock.listen(4096)",
  "        except OSError:",
  "            sock.close(); return -1",
  "        return register(sock)",
  "    if op == 'reactor_new':",
  "        handle = next_reactor[0]; next_reactor[0] += 1",
  "        reactors[handle] = {}",
  "        return handle",
  "    if op in ('reactor_add', 'reactor_mod', 'reactor_del',",
  "              'reactor_close', 'reactor_wait'):",
  "        registry = reactors.get(req[1])",
  "        if registry is None: return [] if op == 'reactor_wait' else 0",
  "        if op == 'reactor_close':",
  "            del reactors[req[1]]; return 0",
  "        if op == 'reactor_wait':",
  "            timeout = req[2]",
  "            wait = None if timeout < 0 else timeout / 1000.0",
  "            read_fds = [socks[f] for f in registry if f in socks]",
  "            write_fds = [socks[f] for f, w in registry.items()",
  "                         if w and f in socks]",
  "            if not read_fds and not write_fds:",
  "                if wait: select.select([], [], [], wait)",
  "                return []",
  "            readable, writable, exceptional = select.select(",
  "                read_fds, write_fds, read_fds, wait)",
  "            by_sock = {id(socks[f]): f for f in registry if f in socks}",
  "            flags_by_fd = {}",
  "            for sock in readable:",
  "                flags_by_fd[by_sock[id(sock)]] = flags_by_fd.get(by_sock[id(sock)], 0) | 1",
  "            for sock in writable:",
  "                flags_by_fd[by_sock[id(sock)]] = flags_by_fd.get(by_sock[id(sock)], 0) | 2",
  "            for sock in exceptional:",
  "                flags_by_fd[by_sock[id(sock)]] = flags_by_fd.get(by_sock[id(sock)], 0) | 5",
  "            out = []",
  "            for f in sorted(flags_by_fd):",
  "                out.append(f); out.append(flags_by_fd[f])",
  "            return out",
  "        fd = req[2]",
  "        if op == 'reactor_add':",
  "            if fd in registry or fd not in socks: return 0",
  "            registry[fd] = bool(req[3]); return 1",
  "        if op == 'reactor_mod':",
  "            if fd not in registry: return 0",
  "            registry[fd] = bool(req[3]); return 1",
  "        if fd not in registry: return 0",
  "        del registry[fd]; return 1",
  "    if op == 'fd_poll':",
  "        fds, timeout, write = req[1], req[2], req[3]",
  "        wait = None if timeout < 0 else timeout / 1000.0",
  "        if not fds:",
  "            if wait: select.select([], [], [], wait)",
  "            return []",
  "        with state_lock:",
  "            known = [(i, socks[f]) for i, f in",
  "                     enumerate(fds) if f in socks]",
  "        flags_out = [-1] * len(fds)",
  "        if not known:",
  "            # Native poll ignores -1 entries and still",
  "            # waits out the timeout.",
  "            select.select([], [], [], wait)",
  "            return flags_out",
  "        uniq = []",
  "        for _, sock in known:",
  "            if sock not in uniq: uniq.append(sock)",
  "        readable, writable, exceptional = select.select(",
  "            [] if write else uniq,",
  "            uniq if write else [], uniq, wait)",
  "        ready = writable if write else readable",
  "        for i, sock in known:",
  "            if sock in exceptional: flags_out[i] = -1",
  "            elif sock in ready: flags_out[i] = 1",
  "            else: flags_out[i] = 0",
  "        return flags_out",
  "    fd = req[1]",
  "    with state_lock:",
  "        sock = socks.get(fd)",
  "    if op == 'close':",
  "        with state_lock:",
  "            sock = socks.pop(fd, None)",
  "            flags.pop(fd, None)",
  "        if sock is not None:",
  "            try: sock.close()",
  "            except OSError: pass",
  "        return 0",
  "    if sock is None:",
  "        return '' if op == 'recv' else -1",
  "    if op == 'accept':",
  "        with state_lock: nonblocking = flags.get(fd)",
  "        if nonblocking:",
  "            ready, _, _ = select.select([sock], [], [], 0)",
  "            if not ready: return -1",
  "        try:",
  "            conn, _ = sock.accept()",
  "        except OSError:",
  "            return -1",
  "        return register(conn)",
  "    if op == 'send':",
  "        data = base64.b64decode(req[2])",
  "        try:",
  "            sock.sendall(data)",
  "        except OSError:",
  "            return -1",
  "        return len(data)",
  "    if op == 'send_nb':",
  "        data = base64.b64decode(req[2])",
  "        if not data: return 0",
  "        sock.setblocking(False)",
  "        try:",
  "            return sock.send(data)",
  "        except BlockingIOError:",
  "            return 0",
  "        except OSError:",
  "            return -1",
  "        finally:",
  "            sock.setblocking(True)",
  "    if op == 'recv':",
  "        count, timeout = req[2], req[3]",
  "        if count <= 0: return ''",
  "        with state_lock: nonblocking = flags.get(fd)",
  "        if nonblocking and timeout is None: timeout = 0",
  "        if timeout is not None:",
  "            wait = None if timeout < 0 else timeout / 1000.0",
  "            ready, _, _ = select.select([sock], [], [], wait)",
  "            if not ready: return ''",
  "        try:",
  "            data = sock.recv(min(count, 67108864))",
  "        except OSError:",
  "            return ''",
  "        return base64.b64encode(data).decode()",
  "    if op == 'recv_nb':",
  "        count = req[2]",
  "        if count <= 0: return ''",
  "        ready, _, _ = select.select([sock], [], [], 0)",
  "        if not ready: return None",
  "        try:",
  "            data = sock.recv(min(count, 67108864))",
  "        except OSError:",
  "            return ''",
  "        return base64.b64encode(data).decode()",
  "    if op == 'poll':",
  "        timeout = req[2]",
  "        wait = None if timeout < 0 else timeout / 1000.0",
  "        ready, _, _ = select.select([sock], [], [], wait)",
  "        return 1 if ready else 0",
  "    if op == 'nonblocking':",
  "        with state_lock: flags[fd] = bool(req[2])",
  "        return 1",
  "    if op == 'port':",
  "        try:",
  "            return sock.getsockname()[1]",
  "        except OSError:",
  "            return -1",
  "    return -1",
  "def serve(line):",
  "    rid = None",
  "    try:",
  "        req = json.loads(line)",
  "        rid, result = req[0], handle(req[1:])",
  "    except Exception:",
  "        result = -1",
  "    with write_lock:",
  "        sys.stdout.write(json.dumps([rid, result]) + chr(10))",
  "        sys.stdout.flush()",
  "while True:",
  "    line = sys.stdin.readline()",
  "    if not line: break",
  "    threading.Thread(target=serve, args=(line,),",
  "        daemon=True).start()",
].join("\n");
let tcpDaemon = null;
let tcpSeq = 0;
function tcpSharedDir() {
  const len = Atomics.load(i32view(), 4);
  if (len <= 0) return null;
  return Buffer.from(mem().subarray(20, 20 + len))
    .toString("utf8");
}
function tcpLockCell(idx, stash) {
  if (!sharedMemory) return () => {};
  for (;;) {
    // A thread waiting for the response-read lock must
    // keep checking its stash: the lock holder may have
    // read this thread's response and stashed it, then
    // reacquired the lock for its own next response,
    // which can block for seconds (a recv timeout)
    // while this thread starves beside its ready stash.
    if (stash && fs.existsSync(stash)) return null;
    if (Atomics.compareExchange(i32view(), idx, 0, 1)
        === 0) {
      break;
    }
    Atomics.wait(i32view(), idx, 1, 10);
  }
  return () => {
    Atomics.store(i32view(), idx, 0);
    Atomics.notify(i32view(), idx, 1);
  };
}
function tcpEnsureDaemon() {
  // Called under the request lock, so exactly one thread
  // creates the daemon and records it in shared memory.
  if (tcpDaemon) return;
  const os = require("os");
  const path = require("path");
  const { spawn, execSync } = require("child_process");
  let dir = sharedMemory ? tcpSharedDir() : null;
  let child = null;
  if (!dir) {
    dir = fs.mkdtempSync(
      path.join(os.tmpdir(), "gw-wasm-tcp-"));
    const reqPath = path.join(dir, "req");
    const respPath = path.join(dir, "resp");
    execSync("mkfifo " + reqPath + " " + respPath);
    const reqFd = fs.openSync(reqPath, "r+");
    const respFd = fs.openSync(respPath, "r+");
    child = spawn("python3", ["-c", TCP_DAEMON],
      { stdio: [reqFd, respFd, "inherit"] });
    child.unref();
    if (sharedMemory) {
      const dirBytes = Buffer.from(dir, "utf8");
      mem().set(dirBytes, 20);
      Atomics.store(i32view(), 4, dirBytes.length);
      Atomics.store(i32view(), 3, child.pid);
    }
    tcpDaemon = { reqFd, respFd, child, dir };
  } else {
    const reqFd = fs.openSync(path.join(dir, "req"), "r+");
    const respFd = fs.openSync(
      path.join(dir, "resp"), "r+");
    tcpDaemon = { reqFd, respFd, child, dir };
  }
}
function tcpCall(req) {
  const path = require("path");
  const myId = threadId + "-" + (++tcpSeq);
  const unlockWrite = tcpLockCell(2);
  try {
    tcpEnsureDaemon();
    if (process.env.GW_WAT_DEBUG) {
      process.stderr.write(
        "tcpCall " + myId + " " + JSON.stringify(req) + "\n");
    }
    fs.writeSync(tcpDaemon.reqFd,
      JSON.stringify([myId].concat(req)) + "\n");
  } finally {
    unlockWrite();
  }
  const stash = path.join(tcpDaemon.dir, "resp-" + myId);
  for (;;) {
    if (fs.existsSync(stash)) {
      const text = fs.readFileSync(stash, "utf8");
      try { fs.unlinkSync(stash); } catch (err) {}
      return JSON.parse(text);
    }
    const unlockRead = tcpLockCell(1, stash);
    if (!unlockRead) continue;
    try {
      if (fs.existsSync(stash)) continue;
      const byte = Buffer.alloc(1);
      let out = "";
      for (;;) {
        const got = fs.readSync(
          tcpDaemon.respFd, byte, 0, 1, null);
        if (!got) throw new Error("tcp host daemon died");
        if (byte[0] === 10) break;
        out += byte.toString("utf8");
      }
      const parsed = JSON.parse(out);
      if (process.env.GW_WAT_DEBUG) {
        process.stderr.write("tcpCall -> " + out + "\n");
      }
      if (parsed[0] === myId) return parsed[1];
      const tmpStash = stash + ".tmp-" + threadId;
      fs.writeFileSync(tmpStash, JSON.stringify(parsed[1]));
      fs.renameSync(tmpStash,
        path.join(tcpDaemon.dir, "resp-" + parsed[0]));
    } finally {
      unlockRead();
    }
  }
}
function tcpShutdown(force) {
  // A spawn worker only closes its own FIFO ends; the
  // shared daemon belongs to the whole program and the
  // main thread stops it (by the recorded pid when a
  // worker started it). A process-ending exit forces the
  // stop from any thread (see hostExit).
  if (sharedMemory && !isMainThread && !force) {
    if (tcpDaemon) {
      try { fs.closeSync(tcpDaemon.reqFd); } catch (err) {}
      try { fs.closeSync(tcpDaemon.respFd); } catch (err) {}
      tcpDaemon = null;
    }
    return;
  }
  const pid = tcpDaemon && tcpDaemon.child
    ? tcpDaemon.child.pid
    : sharedMemory ? Atomics.load(i32view(), 3) : 0;
  const dir = tcpDaemon ? tcpDaemon.dir
    : sharedMemory ? tcpSharedDir() : null;
  if (pid) {
    try { process.kill(pid); } catch (err) {}
  }
  if (tcpDaemon) {
    try { fs.closeSync(tcpDaemon.reqFd); } catch (err) {}
    try { fs.closeSync(tcpDaemon.respFd); } catch (err) {}
  }
  if (dir) {
    try {
      fs.rmSync(dir, { recursive: true, force: true });
    } catch (err) {}
  }
  tcpDaemon = null;
}

// run_cmd host: env.run_cmd(argv, stdin, timeout_ms,
// max_output) returns the (int, str, str) tuple object the
// module expects, allocated through gw_alloc. The native
// semantics are exact and bounded, so a small Python helper
// owns the child (the same reason tcp has a Python daemon):
// argv execs without a shell in its own session, stdin is
// fed while both output streams drain with a per-stream cap
// (the child still runs to its own exit past the cap), the
// deadline kills the whole process group with SIGKILL and
// answers -1 with the partial output, a signal death is
// 128 + signal, an exec failure is 127, and empty/over-long
// argv or a NUL in an item is -2 with the native message.
// Timeout and cap are clamped to the native ranges before
// the helper sees them; the spawnSync timeout is only a
// backstop for a wedged helper, never the deadline itself.
const RUN_CMD_HELPER = [
  "import sys, json, base64, os, signal, subprocess",
  "import selectors, time",
  "req = json.loads(sys.stdin.read())",
  "argv = [base64.b64decode(x) for x in req['argv']]",
  "data = base64.b64decode(req['stdin'])",
  "timeout = max(1, min(600000, int(req['timeout'])))",
  "max_out = max(0, min(16777216, int(req['max'])))",
  "def emit(code, out, err):",
  "    sys.stdout.write(json.dumps({'code': code,",
  "        'out': base64.b64encode(bytes(out)).decode(),",
  "        'err': base64.b64encode(bytes(err)).decode()}))",
  "if not argv or len(argv) > 256:",
  "    emit(-2, b'', b'argv must have 1..256 items')",
  "    raise SystemExit",
  "if any(b'\\0' in item for item in argv):",
  "    emit(-2, b'', b'argv item contains NUL')",
  "    raise SystemExit",
  "try:",
  "    proc = subprocess.Popen(argv, stdin=subprocess.PIPE,",
  "        stdout=subprocess.PIPE, stderr=subprocess.PIPE,",
  "        start_new_session=True)",
  "except OSError:",
  "    emit(127, b'', b'')",
  "    raise SystemExit",
  "out = bytearray(); err = bytearray(); sent = 0",
  "timed_out = False",
  "deadline = time.monotonic() + timeout / 1000.0",
  "sel = selectors.DefaultSelector()",
  "for stream in (proc.stdout, proc.stderr):",
  "    os.set_blocking(stream.fileno(), False)",
  "    sel.register(stream, selectors.EVENT_READ)",
  "if data:",
  "    os.set_blocking(proc.stdin.fileno(), False)",
  "    sel.register(proc.stdin, selectors.EVENT_WRITE)",
  "else:",
  "    proc.stdin.close()",
  "def drop(stream):",
  "    try: sel.unregister(stream)",
  "    except Exception: pass",
  "    try: stream.close()",
  "    except Exception: pass",
  "while sel.get_map() or proc.poll() is None:",
  "    remain = deadline - time.monotonic()",
  "    if remain <= 0:",
  "        timed_out = True; break",
  "    if not sel.get_map():",
  "        try: proc.wait(timeout=remain)",
  "        except subprocess.TimeoutExpired: timed_out = True",
  "        break",
  "    for key, _mask in sel.select(remain):",
  "        stream = key.fileobj",
  "        if stream is proc.stdin:",
  "            try:",
  "                sent += os.write(stream.fileno(),",
  "                    data[sent:sent + 16384])",
  "            except (BlockingIOError, InterruptedError):",
  "                continue",
  "            except OSError:",
  "                drop(stream); continue",
  "            if sent >= len(data): drop(stream)",
  "        else:",
  "            try: chunk = os.read(stream.fileno(), 16384)",
  "            except (BlockingIOError, InterruptedError):",
  "                continue",
  "            except OSError: chunk = b''",
  "            if not chunk:",
  "                drop(stream); continue",
  "            buf = out if stream is proc.stdout else err",
  "            if len(buf) < max_out:",
  "                buf += chunk[:max_out - len(buf)]",
  "if timed_out:",
  "    try: os.killpg(proc.pid, signal.SIGKILL)",
  "    except OSError:",
  "        try: proc.kill()",
  "        except OSError: pass",
  "    proc.wait()",
  "    if not err: err = bytearray(b'timeout')",
  "    emit(-1, out, err)",
  "else:",
  "    rc = proc.wait()",
  "    emit(rc if rc >= 0 else 128 - rc, out, err)",
].join("\n");
function runCmdHost(argvPtr, stdinPtr, timeoutMs, maxOutput) {
  const view = new DataView(mem().buffer);
  const argc = view.getInt32(argvPtr, true);
  const argv = [];
  for (let i = 0; i < argc; i++) {
    const item = Number(view.getBigInt64(argvPtr + 4 + 8 * i,
      true));
    argv.push(readBuf(item).toString("base64"));
  }
  let timeout = Math.floor(Number(timeoutMs));
  if (!(timeout >= 1)) timeout = 1;
  if (timeout > 600000) timeout = 600000;
  let max = Math.floor(Number(maxOutput));
  if (!(max >= 0)) max = 0;
  if (max > 16777216) max = 16777216;
  const req = JSON.stringify({
    argv, stdin: readBuf(stdinPtr).toString("base64"),
    timeout, max });
  const proc = spawnSync("python3", ["-c", RUN_CMD_HELPER], {
    input: req, timeout: timeout + 10000,
    killSignal: "SIGKILL", maxBuffer: 64 * 1024 * 1024 });
  let code = -2;
  let out = Buffer.alloc(0);
  let err = Buffer.from("run_cmd host failed", "utf8");
  if (!proc.error && proc.status === 0) {
    try {
      const res = JSON.parse(proc.stdout.toString("utf8"));
      code = res.code;
      out = Buffer.from(res.out, "base64");
      err = Buffer.from(res.err, "base64");
    } catch (parseErr) { /* keep the host-failed tuple */ }
  }
  const outPtr = allocBytes(out);
  const errPtr = allocBytes(err);
  const ptr = instance.exports.gw_alloc(28);
  const slot = new DataView(mem().buffer);
  slot.setInt32(ptr, 3, true);
  slot.setBigInt64(ptr + 4, BigInt(code), true);
  slot.setBigInt64(ptr + 12, BigInt(outPtr), true);
  slot.setBigInt64(ptr + 20, BigInt(errPtr), true);
  return ptr;
}
function fsBool(fn) {
  try { fn(); return 1; } catch (err) { return 0; }
}
// write_file_atomic/write_bytes_atomic host: write a
// sibling temp file with the requested mode, then rename
// over the target, so a reader never sees a partial file
// (std:db relies on the 0600 mode). False on any failure,
// with the temp file removed.
function writeAtomic(path, data, mode) {
  const tmp = path + ".tmp-" + process.pid + "-" +
    Math.floor(Math.random() * 1e9);
  try {
    fs.writeFileSync(tmp, data, { mode: Number(mode) });
    fs.chmodSync(tmp, Number(mode));
    fs.renameSync(tmp, path);
    return 1;
  } catch (err) {
    try { fs.unlinkSync(tmp); } catch (ignored) {}
    return 0;
  }
}
function statOrNull(ptr) {
  try { return fs.statSync(readStr(ptr)); }
  catch (err) { return null; }
}
function readFileOrNull(ptr) {
  try { return allocBytes(fs.readFileSync(readStr(ptr))); }
  catch (err) {
    // A directory reads as empty natively (fopen succeeds,
    // fread yields nothing); anything else unreadable is the
    // null pointer the module turns into a catchable gw
    // throw of "R007 cannot read file".
    const st = statOrNull(ptr);
    if (st && st.isDirectory()) {
      return allocBytes(Buffer.alloc(0));
    }
    return 0;
  }
}

// Extern callback host bridge: a callback argument arrives
// as the closure pointer, slot 0 holding the callable
// index into the exported gw_cb_table. Calling the table
// entry with (closure, arguments...) runs the lambda (its
// first parameter is the closure) or the named-function
// wrapper. atexit/qsort/bsearch keep the native reentrant
// semantics: each atexit registration keeps its own handler
// and the handlers run last-registered first (a stack), and
// a nested qsort/bsearch keeps its own comparator. A comparator throw (gw_cb_uncaught
// peeking nonzero) stops the sort/search at once so the
// exception propagates at the extern call site in-module,
// as natively; an atexit handler throw is reported as the
// native uncaught line and the remaining registrations
// still run. Handlers registered on a spawn Worker are not
// run when the main thread ends the process (the registry
// is per instance); that is the one atexit divergence.
const atexitHandlers = [];
let atexitRunning = false;
function callCallback(closure, args) {
  const table = instance.exports.gw_cb_table;
  if (!table) {
    throw new Error("extern callback without gw_cb_table");
  }
  const index = Number(new DataView(mem().buffer)
    .getBigInt64(closure + 4, true));
  const entry = table.get(index);
  if (typeof entry !== "function") {
    throw new Error("extern callback index " + index +
      " has no table entry");
  }
  return entry(closure, ...args);
}
function applyCb(closure, leaves, zero) {
  const out = callCallback(closure, leaves);
  return cbUncaught() !== 0 ? zero : out;
}
function cbUncaught() {
  const peek = instance.exports.gw_cb_uncaught;
  return typeof peek === "function" ? peek() : 0;
}
function cbExcClear() {
  const clear = instance.exports.gw_cb_exc_clear;
  if (typeof clear === "function") clear();
}
function reportUncaught(msgPtr) {
  fs.writeSync(2, "uncaught exception: " +
    (msgPtr > 0 ? readStr(msgPtr) : "") + "\n");
}
function runAtExitHandlers() {
  let threw = false;
  atexitRunning = true;
  while (atexitHandlers.length > 0) {
    const handler = atexitHandlers.pop();
    try {
      callCallback(handler, []);
    } catch (err) {
      fs.writeSync(2,
        "uncaught exception: " + err.message + "\n");
      threw = true;
      continue;
    }
    const msg = cbUncaught();
    if (msg !== 0) {
      reportUncaught(msg);
      cbExcClear();
      threw = true;
    }
  }
  atexitRunning = false;
  return threw;
}
function qsortHost(base, count, size, cmp) {
  const n = Number(count);
  const sz = Number(size);
  if (n < 2 || sz <= 0) return;
  const swap = (i, j) => {
    if (i === j) return;
    const m = mem();
    const a = base + i * sz;
    const b = base + j * sz;
    const tmp = Buffer.from(m.subarray(a, a + sz));
    m.copyWithin(a, b, b + sz);
    m.set(tmp, b);
  };
  const cmpAt = (i, j) => Number(
    callCallback(cmp, [base + i * sz, base + j * sz]));
  const stack = [[0, n - 1]];
  while (stack.length) {
    let [lo, hi] = stack.pop();
    while (lo < hi) {
      if (cbUncaught() !== 0) return;
      if (hi - lo < 8) {
        for (let i = lo + 1; i <= hi; i++) {
          for (let j = i; j > lo && cmpAt(j - 1, j) > 0;
               j--) {
            swap(j - 1, j);
            if (cbUncaught() !== 0) return;
          }
          if (cbUncaught() !== 0) return;
        }
        break;
      }
      const mid = (lo + hi) >> 1;
      if (cmpAt(mid, lo) < 0) swap(mid, lo);
      if (cbUncaught() !== 0) return;
      if (cmpAt(hi, lo) < 0) swap(hi, lo);
      if (cbUncaught() !== 0) return;
      if (cmpAt(hi, mid) < 0) swap(hi, mid);
      if (cbUncaught() !== 0) return;
      swap(mid, hi);
      let store = lo + 1;
      for (let i = lo + 1; i < hi; i++) {
        if (cmpAt(i, hi) < 0) {
          swap(i, store);
          store++;
        }
        if (cbUncaught() !== 0) return;
      }
      swap(store, hi);
      if (store - lo < hi - store) {
        stack.push([store + 1, hi]);
        hi = store - 1;
      } else {
        stack.push([lo, store - 1]);
        lo = store + 1;
      }
    }
  }
}
function bsearchHost(key, base, count, size, cmp) {
  const sz = Number(size);
  let lo = 0;
  let hi = Number(count);
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    const elem = base + mid * sz;
    const order = Number(callCallback(cmp,
      [key, elem]));
    if (cbUncaught() !== 0) return 0;
    if (order < 0) hi = mid;
    else if (order > 0) lo = mid + 1;
    else return elem;
  }
  return 0;
}
const env = {
  print_i64: (v) => fs.writeSync(1, v.toString() + "\n"),
  print_str: (ptr, len) => {
    const m = mem();
    fs.writeSync(1,
      Buffer.from(m.subarray(ptr, ptr + len)).toString("utf8") + "\n");
  },
  // write_str is print_str without the newline, over the
  // length-prefixed str layout like the other host builtins.
  write_str: (ptr) => fs.writeSync(1, readBuf(ptr)),
  // Float math host: Wasm has no trig/log/exp instructions,
  // so the libm family crosses as env.<name> f64 imports,
  // answered by the host Math functions (the same values
  // the native libm prints for these inputs).
  sin: Math.sin, cos: Math.cos, tan: Math.tan,
  asin: Math.asin, acos: Math.acos, atan: Math.atan,
  atan2: Math.atan2, hypot: Math.hypot, pow: Math.pow,
  log: Math.log, log10: Math.log10, exp: Math.exp,
  getenv: (ptr) => allocStr(process.env[readCStr(ptr)] || ""),
  printf: printfHost,
  http_get: (url, timeout) =>
    httpRequest("GET", readStr(url), "", "", timeout),
  http_post: (url, body, ctype, timeout) => httpRequest(
    "POST", readStr(url), readStr(body), readStr(ctype), timeout),
  // Clock host. now is epoch seconds, now_ms monotonic,
  // wall_ms epoch milliseconds, like the native runtime.
  now: () => BigInt(Math.floor(Date.now() / 1000)),
  now_ms: () => BigInt(Math.floor(performance.now())),
  wall_ms: () => BigInt(Date.now()),
  sleep_ms: (ms) => {
    const wait = Number(ms);
    if (wait > 0) {
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),
        0, 0, wait);
    }
  },
  yield_now: () => {},
  // Spawn thread host (see the head note): spawn_thread
  // starts the Worker, alloc_bump bumps the shared heap
  // cell atomically and grows the shared memory,
  // future_wait/notify synchronize on the Future state
  // slot at +36, chan_lock/unlock spinlock the channel
  // lock slot at +28, and exit/assert_fail end the whole
  // process with the native code from any thread.
  spawn_thread: spawnThread,
  alloc_bump: (n) => {
    const size = Math.max(8, Math.ceil(n / 8) * 8);
    const old = Atomics.add(i32view(), 0, size);
    if (old === 0) {
      throw new Error("alloc_bump before gw_thread_init");
    }
    const need = old + size;
    while (sharedMemory.buffer.byteLength < need) {
      const pages = Math.ceil(
        (need - sharedMemory.buffer.byteLength) / 65536);
      if (sharedMemory.grow(pages) === -1 &&
          sharedMemory.buffer.byteLength < need) {
        throw new Error("shared memory grow failed");
      }
    }
    return old;
  },
  future_wait: (ptr, timeout) => {
    const idx = (ptr + 36) / 4;
    const limit = Number(timeout);
    const deadline = limit < 0 ? Infinity
      : Date.now() + limit;
    for (;;) {
      if (Atomics.load(i32view(), idx) !== 0) return 1;
      const remain = deadline - Date.now();
      if (remain <= 0) return 0;
      if (isShared()) {
        Atomics.wait(i32view(), idx, 0,
          limit < 0 ? undefined : remain);
      } else {
        Atomics.wait(
          new Int32Array(new SharedArrayBuffer(4)),
          0, 0, Math.min(remain, 10));
      }
    }
  },
  future_notify: (ptr) => {
    Atomics.notify(i32view(), (ptr + 36) / 4);
  },
  chan_lock: (ptr) => {
    const idx = (ptr + 28) / 4;
    for (;;) {
      if (Atomics.compareExchange(i32view(), idx, 0, 1)
          === 0) {
        return;
      }
      if (isShared()) {
        Atomics.wait(i32view(), idx, 1, 10);
      } else {
        Atomics.wait(
          new Int32Array(new SharedArrayBuffer(4)),
          0, 0, 1);
      }
    }
  },
  chan_unlock: (ptr) => {
    const idx = (ptr + 28) / 4;
    Atomics.store(i32view(), idx, 0);
    Atomics.notify(i32view(), idx, 1);
  },
  exit: (code) => {
    // C exit runs the atexit handlers first, as natively; a
    // handler throw replaces the code with the uncaught 1.
    const threw = atexitRunning
      ? false : runAtExitHandlers();
    hostExit(threw ? 1 : code);
  },
  assert_fail: (ptr) => {
    fs.writeSync(2, readStr(ptr) + "\n");
    if (!atexitRunning) runAtExitHandlers();
    hostExit(1);
  },
  // Fs host, native failure values: write/append/delete and
  // friends answer false, file_size -1 (none), list_dir []
  // on error; read_file/read_bytes answer a null pointer on
  // error, which the module throws as a catchable gw
  // exception "R007 cannot read file" (native aborts with
  // that R007 line instead of throwing).
  read_file: readFileOrNull,
  read_bytes: readFileOrNull,
  write_file: (ptr, data) => fsBool(() =>
    fs.writeFileSync(readStr(ptr), readBuf(data))),
  append_file: (ptr, data) => fsBool(() =>
    fs.appendFileSync(readStr(ptr), readBuf(data))),
  write_bytes: (ptr, data) => fsBool(() =>
    fs.writeFileSync(readStr(ptr), readBuf(data))),
  write_file_atomic: (ptr, data, mode) =>
    writeAtomic(readStr(ptr), readBuf(data), mode),
  write_bytes_atomic: (ptr, data, mode) =>
    writeAtomic(readStr(ptr), readBuf(data), mode),
  exists: (ptr) => fs.existsSync(readStr(ptr)) ? 1 : 0,
  is_dir: (ptr) => {
    const st = statOrNull(ptr);
    return st && st.isDirectory() ? 1 : 0;
  },
  is_file: (ptr) => {
    const st = statOrNull(ptr);
    return st && st.isFile() ? 1 : 0;
  },
  delete_file: (ptr) => fsBool(() => fs.unlinkSync(readStr(ptr))),
  make_dir: (ptr) => fsBool(() => fs.mkdirSync(readStr(ptr))),
  rename_file: (from, to) => fsBool(() =>
    fs.renameSync(readStr(from), readStr(to))),
  copy_file: (from, to) => fsBool(() =>
    fs.copyFileSync(readStr(from), readStr(to))),
  file_size: (ptr) => {
    const st = statOrNull(ptr);
    return st ? BigInt(st.size) : -1n;
  },
  file_mode: (ptr) => {
    const st = statOrNull(ptr);
    return st ? BigInt(st.mode & 0o7777) : -1n;
  },
  list_dir: (ptr) => {
    try {
      return allocStrArray(fs.readdirSync(readStr(ptr)));
    } catch (err) {
      return allocStrArray([]);
    }
  },
  cwd: () => allocStr(process.cwd()),
  // Random host (see randIntHost above).
  rand_int: randIntHost,
  rand_float: () =>
    Number(randU64() >> 11n) / 9007199254740992,
  rand_bytes: (n) => allocBytes(
    crypto.randomBytes(Number(n))),
  // Clock-format host (see the civil helpers above):
  // format_wib/format_utc7 and date_parts take epoch
  // milliseconds at UTC+7, parse_date reads that form back,
  // iso8601/epoch_from_parts take epoch seconds and an
  // offset in minutes and answer [] outside their range.
  format_wib: (ms) => allocStr(formatWib(ms)),
  format_utc7: (ms) => allocStr(formatWib(ms)),
  date_parts: (ms) => allocIntArray(wibParts(ms)),
  parse_date: parseDateHost,
  duration_str: (seconds) => {
    const neg = seconds < 0n;
    const t = neg ? -seconds : seconds;
    const days = t / 86400n;
    const h = (t % 86400n) / 3600n;
    const mi = (t % 3600n) / 60n;
    const s = t % 60n;
    return allocStr((neg ? "-" : "") +
      (days ? days.toString() + "d " : "") +
      pad2(h) + ":" + pad2(mi) + ":" + pad2(s));
  },
  iso8601: (epoch, offsetMin) => {
    const p = dateSplit(epoch, offsetMin);
    if (!p || p[0] < 1n || p[0] > 9999n) {
      return allocStrArray([]);
    }
    const ao = offsetMin < 0n ? -offsetMin : offsetMin;
    return allocStrArray([padYear(p[0]) + "-" + pad2(p[1]) +
      "-" + pad2(p[2]) + "T" + pad2(p[3]) + ":" + pad2(p[4]) +
      ":" + pad2(p[5]) + (offsetMin < 0n ? "-" : "+") +
      pad2(ao / 60n) + ":" + pad2(ao % 60n)]);
  },
  epoch_from_parts: (year, month, day, hour, minute, second,
      offsetMin) => {
    if (offsetMin < -720n || offsetMin > 840n ||
        month < 1n || month > 12n || day < 1n ||
        day > daysInMonth(year, month) || hour < 0n ||
        hour > 23n || minute < 0n || minute > 59n ||
        second < 0n || second > 59n) {
      return allocIntArray([]);
    }
    const epoch = daysFromCivil(year, month, day) * 86400n +
      hour * 3600n + minute * 60n + second - offsetMin * 60n;
    if (epoch < -(1n << 63n) || epoch > (1n << 63n) - 1n) {
      return allocIntArray([]);
    }
    return allocIntArray([epoch]);
  },
  home_dir: () => allocStr(require("os").homedir()),
  temp_dir: () => allocStr(require("os").tmpdir()),
  // Args/env host, native semantics: args is the program
  // argument list after --, a fresh [str] on every call;
  // env_get answers the fallback only when the variable is
  // unset (set but empty stays empty, as getenv does) and
  // env answers "" then; env_has tests presence; env_set
  // writes this process environment, so run_cmd children
  // inherit it, and refuses an empty name or one holding
  // "=" or a NUL, exactly as the native runtime.
  args: () => allocStrArray(programArgs),
  env: (ptr) => {
    const key = readCStr(ptr);
    return allocStr(Object.prototype.hasOwnProperty.call(
      process.env, key) ? process.env[key] : "");
  },
  env_get: (ptr, fallback) => {
    const key = readCStr(ptr);
    return allocStr(Object.prototype.hasOwnProperty.call(
      process.env, key) ? process.env[key]
      : readStr(fallback));
  },
  env_has: (ptr) => Object.prototype.hasOwnProperty.call(
    process.env, readCStr(ptr)) ? 1 : 0,
  env_set: (ptr, value) => {
    const key = readStr(ptr);
    if (key === "" || key.includes("=") ||
        key.includes("\0")) {
      return 0;
    }
    try {
      process.env[key] = readCStr(value);
      return 1;
    } catch (err) {
      return 0;
    }
  },
  // Tcp host through the daemon above.
  tcp_connect: (host, port) => BigInt(tcpCall(
    ["connect", readStr(host), Number(port), null])),
  tcp_connect_timeout: (host, port, timeout) => BigInt(tcpCall(
    ["connect", readStr(host), Number(port), Number(timeout)])),
  tcp_listen: (port) => BigInt(tcpCall(["listen", Number(port)])),
  tcp_accept: (fd) => BigInt(tcpCall(["accept", Number(fd)])),
  tcp_send: (fd, data) => BigInt(tcpCall(
    ["send", Number(fd), readBuf(data).toString("base64")])),
  tcp_send_nb: (fd, data) => BigInt(tcpCall(
    ["send_nb", Number(fd), readBuf(data).toString("base64")])),
  tcp_recv: (fd, count) => allocBytes(Buffer.from(tcpCall(
    ["recv", Number(fd), Number(count), null]), "base64")),
  tcp_recv_timeout: (fd, count, timeout) => allocBytes(
    Buffer.from(tcpCall(["recv", Number(fd), Number(count),
      Number(timeout)]), "base64")),
  tcp_close: (fd) => { tcpCall(["close", Number(fd)]); },
  tcp_poll: (fd, timeout) => BigInt(tcpCall(
    ["poll", Number(fd), Number(timeout)])),
  fd_poll: (ptr, timeout) => allocIntArray(tcpCall(
    ["fd_poll", readIntArray(ptr), pollTimeout(timeout), 0])),
  fd_poll_write: (ptr, timeout) => allocIntArray(tcpCall(
    ["fd_poll", readIntArray(ptr), pollTimeout(timeout), 1])),
  tcp_set_nonblocking: (fd, on) => tcpCall(
    ["nonblocking", Number(fd), on ? 1 : 0]) > 0 ? 1 : 0,
  tcp_port: (fd) => BigInt(tcpCall(["port", Number(fd)])),
  tcp_reactor_new: () => BigInt(tcpCall(["reactor_new"])),
  tcp_reactor_add: (handle, fd, want) => tcpCall(
    ["reactor_add", Number(handle), Number(fd), want ? 1 : 0]) > 0 ? 1 : 0,
  tcp_reactor_mod: (handle, fd, want) => tcpCall(
    ["reactor_mod", Number(handle), Number(fd), want ? 1 : 0]) > 0 ? 1 : 0,
  tcp_reactor_del: (handle, fd) => tcpCall(
    ["reactor_del", Number(handle), Number(fd)]) > 0 ? 1 : 0,
  tcp_reactor_wait: (handle, timeout) => allocIntArray(tcpCall(
    ["reactor_wait", Number(handle), Number(timeout)])),
  tcp_reactor_close: (handle) => {
    tcpCall(["reactor_close", Number(handle)]);
  },
  tcp_recv_nb: (fd, count) => {
    const got = tcpCall(["recv_nb", Number(fd), Number(count)]);
    return got === null ? allocBytesArray([])
      : allocBytesArray([Buffer.from(got, "base64")]);
  },
  // Subprocess host (see RUN_CMD_HELPER above).
  run_cmd: runCmdHost,
};
// Known libc externs at the flattened record ABI: a record
// parameter arrives as its leaf values and a record return
// leaves as one result per leaf, so ldiv/lldiv/div answer
// [quot, rem], conj [re, -im], and strerror the message
// pointer (a single-field record return is that one leaf).
// Single-field record parameters arrive as the field itself:
// atol over a str field, labs/abs over a bool/int field,
// strlen over a ptr field (a raw NUL-terminated address),
// puts over a str field (length-prefixed, truncated at a
// NUL as the native char* crossing does).
const STRERROR = {
  0: "Success", 1: "Operation not permitted",
  2: "No such file or directory", 3: "No such process",
  4: "Interrupted system call", 5: "Input/output error",
  9: "Bad file descriptor", 11: "Resource temporarily unavailable",
  12: "Cannot allocate memory", 13: "Permission denied",
  20: "Not a directory", 21: "Is a directory",
  22: "Invalid argument", 24: "Too many open files",
  28: "No space left on device", 32: "Broken pipe",
  36: "File name too long", 39: "Directory not empty",
  110: "Connection timed out", 111: "Connection refused",
};
const KNOWN_EXTERN = {
  ldiv: (a, b) => [a / b, a % b],
  lldiv: (a, b) => [a / b, a % b],
  div: (a, b) => [a / b, a % b],
  cabs: (re, im) => [Math.hypot(re, im)],
  conj: (re, im) => [re, -im],
  creal: (re, im) => [re],
  cimag: (re, im) => [im],
  strerror: (n) => [allocStr(
    STRERROR[Number(n)] || "Unknown error " + n)],
  atol: (ptr) => {
    const match = /^\s*[+-]?\d+/.exec(readCStr(ptr));
    return [match ? BigInt(match[0].trim()) : 0n];
  },
  labs: (v) => [typeof v === "bigint"
    ? (v < 0n ? -v : v) : BigInt(Math.abs(Number(v)))],
  abs: (v) => [typeof v === "bigint"
    ? (v < 0n ? -v : v) : BigInt(Math.abs(Number(v)))],
  strlen: (ptr) => {
    const m = mem();
    let n = 0;
    while (ptr + n < m.length && m[ptr + n] !== 0) n++;
    return [BigInt(n)];
  },
  puts: (ptr) => {
    const text = readCStr(ptr);
    fs.writeSync(1, text + "\n");
    return [BigInt(Buffer.byteLength(text) + 1)];
  },
  // Extern callbacks (see the bridge note above env):
  // atexit pushes its handler onto the native stack and
  // answers 0, qsort sorts the element bytes in place through the
  // comparator, bsearch answers the element pointer or the
  // null pointer.
  atexit: (handler) => {
    atexitHandlers.push(handler);
    return [0n];
  },
  qsort: (base, count, size, cmp) => {
    qsortHost(base, count, size, cmp);
    return [0n];
  },
  bsearch: (key, base, count, size, cmp) => [
    bsearchHost(key, base, count, size, cmp)],
  // Host-provided record-callback symbols (see the head
  // note): each calls the callback once through the table
  // with the flattened leaves it was handed and answers
  // with the callback result leaves. A callback throw
  // answers zero leaves so the exception propagates at the
  // extern call site in-module, as natively.
  host_apply_pair: (f, x, y) => [applyCb(f, [x, y], 0n)],
  host_make_pair: (f, x) => applyCb(f, [x], [0n, 0n]),
  host_swap_pair: (f, x, y) =>
    applyCb(f, [x, y], [0n, 0n]),
  host_apply_wrapped: (f, x, y) =>
    [applyCb(f, [x, y], 0n)],
  host_apply_complex: (f, re, im) =>
    [applyCb(f, [re, im], 0)],
  host_apply_message: (f, text) =>
    [applyCb(f, [text], 0)],
  host_make_message: (f, x) => [applyCb(f, [x], 0)],
  host_apply_flag: (f, value) =>
    [applyCb(f, [value], 0n)],
  host_apply_boxed: (f, p) => [applyCb(f, [p], 0n)],
  host_apply_single: (f, v) => [applyCb(f, [v], 0n)],
  host_apply_box: (f, v, w) => [applyCb(f, [v, w], 0n)],
  host_apply_inherited: (f, x, y) =>
    [applyCb(f, [x, y], 0n)],
};
// Any other env import (a general extern) gets a stub of the
// right shape: a known libc/libm name computes, anything
// else returns zero per result leaf. A real host provides
// the symbol; this host only has to let the module run
// deterministically.
if (sharedMemory) env.memory = sharedMemory;
for (const imp of imports) {
  if (env[imp.name]) continue;
  if (KNOWN_EXTERN[imp.name]) {
    const known = KNOWN_EXTERN[imp.name];
    env[imp.name] = (...args) => {
      const out = known(...args);
      if (imp.results.length === 0) return undefined;
      if (imp.results.length === 1) return out[0];
      return out;
    };
    continue;
  }
  if (MATH[imp.name]) {
    env[imp.name] = MATH[imp.name];
    continue;
  }
  env[imp.name] = () => {
    const out = imp.results.map(
      (result) => result === "i64" ? 0n : 0);
    if (out.length === 0) return undefined;
    if (out.length === 1) return out[0];
    return out;
  };
}
WebAssembly.instantiate(bytes, { env })
  .then(async ({ instance: inst }) => {
    instance = inst;
    let exitCode = 0;
    try {
      if (isMainThread) {
        if (typeof inst.exports.gw_thread_init
            === "function") {
          inst.exports.gw_thread_init();
        }
        if (typeof inst.exports.main === "function") {
          inst.exports.main();
        }
        // Normal return and an uncaught throw out of main
        // both run the atexit handlers, as natively; the
        // uncaught line follows them and the code is 1.
        const mainMsg = cbUncaught();
        if (mainMsg !== 0) cbExcClear();
        const threw = runAtExitHandlers();
        if (mainMsg !== 0) {
          reportUncaught(mainMsg);
          exitCode = 1;
        } else if (threw) {
          exitCode = 1;
        }
      } else {
        inst.exports.gw_spawn_run(spawnJob.id,
          spawnJob.closure, spawnJob.future);
        // A finished spawn thread does not kill threads it
        // spawned itself, as natively: stay alive until
        // they finish (the main thread ending the process
        // still ends everything).
        while (workers.size) {
          await Promise.allSettled([...workers].map(
            (worker) => new Promise((resolve) =>
              worker.once("exit", resolve))));
        }
      }
    } finally {
      tcpShutdown();
    }
    if (isMainThread) {
      // Native main returning ends the process even while
      // a spawn thread still runs.
      process.exit(exitCode);
    }
  }).catch(async (err) => {
    if (!isMainThread && spawnJob) {
      failFuture(spawnJob.future,
        "spawn thread failed: " + err.message);
      while (workers.size) {
        await Promise.allSettled([...workers].map(
          (worker) => new Promise((resolve) =>
            worker.once("exit", resolve))));
      }
      tcpShutdown();
      return;
    }
    fs.writeSync(2, "wat-run: " + err.message + "\n");
    process.exit(3);
  });
"""


def main(argv):
    if len(argv) < 2 or (len(argv) > 2 and argv[2] != "--"):
        sys.stderr.write(
            "usage: wat-run.py FILE.wat [-- program args...]\n")
        return 2
    program_args = argv[3:] if len(argv) > 2 else []
    with open(argv[1], "r", encoding="utf-8") as handle:
        text = handle.read()
    try:
        binary = assemble(text)
    except WatError as err:
        sys.stderr.write("wat-run: %s\n" % err)
        return 2
    with tempfile.NamedTemporaryFile(suffix=".wasm") as tmp:
        tmp.write(binary)
        tmp.flush()
        found = []
        for match in re.finditer(
                r'\(import "env" "([^"]+)" \(func \$[^\s()]+'
                r'((?: \(param [^)]*\))*)'
                r'((?: \(result [^)]*\))*)', text):
            params = re.findall(r"\(param ([^)]*)\)",
                                match.group(2))
            results = re.findall(r"\(result ([^)]*)\)",
                                 match.group(3))
            found.append({
                "name": match.group(1),
                "params": " ".join(params).split(),
                "results": " ".join(results).split(),
            })
        memory_spec = None
        mem_match = re.search(
            r'\(import "env" "memory" \(memory '
            r'(\d+)(?: (\d+))?( shared)?\)\)', text)
        if mem_match:
            memory_spec = {
                "min": int(mem_match.group(1)),
                "max": (int(mem_match.group(2))
                        if mem_match.group(2) else None),
                "shared": bool(mem_match.group(3)),
            }
        # The host runs from a file (not node -e) so a spawn
        # Worker can start the same host file by name. The
        # exit file carries a gw exit code out of a spawn
        # thread (see hostExit in the host script).
        exit_fd, exit_path = tempfile.mkstemp(
            prefix="gw-wasm-exit-")
        os.close(exit_fd)
        os.unlink(exit_path)
        try:
            with tempfile.NamedTemporaryFile(
                    suffix=".js", mode="w",
                    encoding="utf-8") as host:
                host.write(HOST_JS)
                host.flush()
                proc = subprocess.run(
                    ["node", host.name, tmp.name,
                     json.dumps(found),
                     json.dumps(memory_spec), exit_path,
                     json.dumps(program_args)],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE)
            sys.stdout.buffer.write(proc.stdout)
            sys.stderr.buffer.write(proc.stderr)
            if os.path.exists(exit_path):
                with open(exit_path,
                          encoding="utf-8") as handle:
                    return int(handle.read().strip()) & 0xFF
            return proc.returncode
        finally:
            if os.path.exists(exit_path):
                os.unlink(exit_path)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
