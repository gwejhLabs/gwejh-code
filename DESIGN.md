# Design decisions

English · [Bahasa Indonesia](DESIGN.id.md)

## Generics — not added yet

Prototype assessment (0.11): user-defined generics would need type
parameters in the parser, substitution in the checker, and
monomorphization in the emitter. That is three new concepts for every
reader and every AI model, while the common cases are already covered
by homogeneous arrays `[T]`, maps, optionals `T?`, results `T!`, and
records with methods. Decision: do not add generics until a real
program in this repo is measurably hurt by their absence. Revisit with
a concrete failing example, not by imitation of other languages.

## Async — cooperative tasks instead

The arena is single-threaded by design. `std:task` provides a
cooperative queue and the event loop (`fd_poll`) covers I/O waiting
without threads, data races, or colored functions. Decision: no
async/await syntax; if a future workload needs parallelism, it will
be process-based (`run_cmd`) or an explicitly isolated worker, never
shared-arena threads.

## Ownership — definite move, one-statement borrow

The ownership checker tracks definitely-moved and maybe-moved
variables. A plain use errors only on a definite move, so a
variable moved in one branch stays usable after the branch; the
maybe set exists so loops reject a move a later iteration would
observe. `borrow xs` is a checked read for one statement, not a
lifetime or a reference type: the borrowed value is ordinary, and
only a move or assignment of `xs` in the same statement conflicts.
Full lifetimes were not added; they would need reference types in
signatures, records, and closures for a gain no current program
needs. Revisit if a real program needs to hand out a view of a
value it keeps mutating.

## Wasm layout — fixed slots and a map handle

The Wasm backend gives every record field one 8-byte slot in
linear memory, whatever its type, so field offsets never depend
on alignment rules and a record is just a pointer. A `{str: int}`
map is a handle cell pointing at a growable entry table; growth
rewrites the cell, so every alias sees the new table, matching
the native shared-by-reference maps. Allocation is a bump pointer
that grows memory on demand and never frees: the subset targets
small modules, and a collector would be a second runtime to keep
correct. Bool prints as 1/0 through the host imports rather than
formatting text inside the module.

## Self-hosting checker imports

The checker subset loads imports itself, in Gwejh Code: a small
recursive loader canonicalizes each path lexically (absolute, then
`path_clean`), keeps a stack for cycle detection and a done list so
a file reached twice loads once, and appends modules post-order so
an imported const is known before the importer's const is inferred.
Cycle detection is lexical, so two symlinks to one file look like
two files; that is accepted for a subset whose job is agreeing with
`gw check` on the cases in `selfhost/check.sh`, not replacing it.
Rejecting cycles while the Rust loader accepts them is deliberate:
a cycle in a teaching subset is a mistake worth naming, and the
message spells the cycle out. `std:`/`pkg:` imports are rejected by
name instead of being silently skipped, because a checker that
passes what it did not read is worse than one that refuses.

## Stdlib growth — written in Gwejh Code, bounded by default

New `std:` modules (1.5.2: HTTP routing, bound SQL parameters,
terminal tables/menus, `std:uuid`, `std:base32`, `std:jsonpath`)
are written in Gwejh Code itself inside the compiler, on top of
core builtins and the existing FFI. No new runtime surface was
needed: routing reuses TCP, SQL binding reuses the sqlite3 FFI,
UUID reuses `rand_bytes`. Every helper that touches untrusted
input carries a hard cap (request target, headers, body, SQL
parameters, table size, path length) and refuses oversized input
instead of truncating it into a different request. Features that
already exist as core builtins (regex, SHA/HMAC) do not get a
duplicate `std:` module. Terminal UI stays terminal-only; a GUI
toolkit is a separate decision, not a stdlib addition.
