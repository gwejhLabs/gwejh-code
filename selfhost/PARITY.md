# Self-hosting parity inventory

Measured 2027-01-02 on the 2.0.9 tree (the 2.0.8
release ef468d7 plus lane gw211-windows2 d34232a
cherry-picked as 52ff2d0, lane gw211-benchfull
65c7dbf as 0425498, lane gw211-match 64e6ebf as
2b1c1f4, and lane gw212-ciplatform 7299a76 as
8172cb1; then the 2.0.9 version bump and docs
ledger. All four cherry-picks were clean): the
release suites pass on the merged tree, run one at
a time, bounded nice 19 on cores 0-6, Minecraft
first, on a shared lab VPS under load from parallel
lanes. cargo test passes (174 tests: 56 unit, 9,
109 CLI, including the match-exhaustiveness CLI
case) and the Rust oracle ./gw is rebuilt from this
tree and reports 2.0.9. sh selfhost/check.sh passes
(parser 175 files byte-identical to gw ast, checker
545 cases, emit corpus 175 positive and 44
negative, 9 runtime-fail and 48 runtime-error
cases, emitter fixed point stage2.c == stage3.c at
4,656,664 bytes). sh selfhost/check-emit.sh passes
(the same 175/44/9/48 corpus byte-identical in
stdout, stderr, and exit code).
sh selfhost/check-wasm.sh passes (18 positive cases
match gw wasm byte for byte, 65 superset cases match
gw run, 2 host-throw cases caught in-module, 1 std
stub case, 10 host exit/assert/int/float/bounds
cases, 1 https stub case, 1 record-callback host
case, 3 atexit host cases, 0 negative, 4 invalid
cases refused by both). sh selfhost/check-driver.sh
passes in full (30 cases, no version skew),
sh selfhost/check-tools.sh passes (LSP diagnostics
365/365), and tools/check-platform.sh passes
(native run, runtime/gw.c compiled natively and
under _WIN32 against stub Win32 headers; no MinGW
on this machine, so still no real .exe proof, and
the coroutine context switch stays POSIX-only so
Windows keeps thread-per-future). Match
exhaustiveness is now enforced by both checkers
with the identical E211 message; the two older
ledger notes below that said neither checker
enforced it are annotated as superseded. The
benchmark was re-measured in full on the 2.0.8 tree
with compile time (benchmark/README.md, synced into
docs/index.html): gw --release fastest on
fib/append/regex/map/startup, some margins narrow,
Rust faster on concatenation, gwc --release no
longer DNFs but its column is a second harness run
under different load so its nominally smallest
concat/regex numbers are roughly tied, not proven
wins, and gwc compile time (3.6-4.5 s per small
program against 13-22 ms for the default gw build)
is the widest measured gap. CI: main runs are no
longer cancelled, the Windows leg is pinned to
windows-2025, the seed cross-platform probe links
again, and the release workflow has a dry-run with
seven archives and provenance attestation; none of
that is a real Windows or macOS runner proof yet.
check-native and check-payload run against the
seed-built gwc after the seed refresh in the
release commit.

Measured 2027-01-02 on the 2.0.8 tree (the 2.0.7
release adab50f plus lane gw209-sandbox f42931e
cherry-picked as 15f2768, lane gw209-windows 4d274ee
as d6f0a31, lane gw209-mn 7b02f42 as 43cbbd8, lane
gw210-sandboxrust cd455de as f4bb5c3, and lane
gw210-hwrapper f910f1c as d6efd9b; then the 2.0.8
version bump and docs ledger. Conflicts resolved
keeping both sides: the gwc sandbox gate against the
DWARF -g usage lines and the runtime-error locations
in the emit header, the M:N scheduler against the
Win32 platform layer in runtime/gw.c (worker pool and
the thread-per-future fallback both go through
gw_plat_thread, GwExcState carries loc and limit
together), and the Rust sandbox gate against the
Win32 socket init in gc_init and the gwc wording in
README EN/ID, which now name both `gw run --allow`
and `gwc run --allow`): the release suites pass on
the merged tree, run one at a time, bounded nice 19
on cores 0-6, Minecraft first. cargo test passes
(173 tests: 56 unit, 9, 108 CLI, including the 7
sandbox CLI tests and the C-header bindgen case) and
the Rust oracle ./gw is rebuilt from this tree and
reports 2.0.8, so driver and tools compare against a
same-version oracle this release.
tools/check-platform.sh passes (native run, and the
_WIN32 branch compiled and run against stub Win32
headers; no MinGW on this machine, so no real .exe
proof). sh selfhost/check.sh passes (parser 175 files
byte-identical to gw ast, checker 536 cases including
the std-table guard, emit corpus 175 positive and 44
negative, 9 runtime-fail and 48 runtime-error cases,
emitter fixed point stage2.c == stage3.c at 4,656,664
bytes). sh selfhost/check-emit.sh passes (175
positive cases match gw run exactly, 44 negative
rejected clearly, 9 runtime-fail and all 48
runtime-error cases byte-identical in stdout, stderr,
and exit code). sh selfhost/check-wasm.sh passes (18
positive cases match gw wasm byte for byte, 65
superset cases match gw run, 2 host-throw cases
caught in-module, 1 std stub case, 10 host
exit/assert/int/float/bounds cases, 1 https stub
case, 1 record-callback host case, 3 atexit host
cases, 0 negative, 4 invalid cases refused by both).
sh selfhost/check-driver.sh passes in full (30 cases,
bindgen C-header wrapper included, no version skew),
sh selfhost/check-tools.sh passes (LSP diagnostics
358/358, bindgen header cases included), and sh
selfhost/check-native.sh passes from a plain 2.0.7
gwc (bootstrap with no Rust, release stripped, debug
emit-c -g #line and build -g DWARF unstripped with
addr2line naming the .gw source, gdb absent on this
box so its check skipped, -g --release refused, cache
and patched-compiler identity, static pathway,
runtime marker). measure-parity.sh reports examples
52/52 emitter pass and checker agree at a 60 s
per-step timeout. A sandbox/scheduler/bindgen smoke
on the merged tree passes for both ./gw and a
candidate gwc built by the plain 2.0.7 gwc through
the payload route: --allow=none plain program,
fs/env/process deny with R012 and grant, unrestricted
without --allow, unknown capability and --allow on
build refused E_CLI, an inherited empty
GW_SANDBOX_ALLOW marker does not sandbox the
compiler, examples/scheduler.gw native, native with
GW_WORKERS=1, and under gwc, and `bindgen` on a C
header byte-identical between gw and gwc. (`gw run
selfhost/gwc.gw` itself does not link: the Rust
runtime has no gwejh_gwc_self_exe_path, which only
the gwc emitter header carries; the documented
stage-0 route is `gw run selfhost/emit.gw --
selfhost/gwc.gw`, and the candidate above came from
the previous gwc.) check-payload.sh on the
seed-built gwc first failed: the scheduler's
GW_ASM_LABEL/GW_ASM_NAME quoted names in the runtime
tripped the payload pruner's dlsym guard, so pruning
silently gave up and the payload fixture was 446,712
bytes. The pruner now roots runtime asm label names
like program __asm__ labels (kept, so a dlsym of one
still finds it) and exempts them from that guard;
the payload fixture is 61,532 bytes and
check-payload.sh passes on the refreshed seed-built
gwc. The seed is refreshed once from
the merged tree after this measurement (provenance
04c87ba): 9,199,554 bytes, up from 8,698,501 at 2.0.7
(1,422,742 gzipped against 1,346,806), the C-header
bindgen tool and the scheduler/sandbox runtime
outweighing the pruner fix; its provenance and sums
are recorded in selfhost/seed/README.md. The pinned CI legs are
runner-pending until their first green run on this
tree.

Lane gw212-wasmstd (2027-01-02, base ef468d7 / 2.0.8;
lane commit only, not merged, seed not refreshed): the
rest of the Wasm regex family and the quadratic Wasm
append. regex_find, regex_find_all, regex_split,
regex_replace, and regex_valid are inlined over the
gw208 prelude engine, now a Pike VM with capture slots,
greedy/lazy priority (the parser keeps the lazy bit it
used to drop), leftmost-first thread order, native
empty-match advance in find_all/split/replace, split
separator capture groups, the native replacement
template ($0, $1-$9, dollar-brace groups, $$, bad
template and group-out-of-range fallbacks), the native
limits (pattern/text/flags size, 32 groups, nesting,
quantifier bound, program and class size, match and
split-part counts, replacement and output size), and
regex_valid messages byte-identical to the native
compiler, positions included. A user declaration or
local of any one family name still shadows only that
name, and a family builtin taken as a value is refused
(reject-invalid/regex-find-value). Proof: the plain
prelude source differentially against gw run on a
curated harness (about 90 patterns x 22 texts x flag
sets, invalid patterns and flags, replacement
templates, NUL and invalid UTF-8 text/pattern, 29,248
output lines, empty diff) and a seeded grammar fuzz
(2,500 patterns, 32,901 lines, empty diff; the fuzz
caught the epsilon-closure visited marking, which must
happen at visit time, not push time, or a lower-priority
path steals a shared pc with the wrong captures).
Honest remainder: the 32M step budget is charged per
closure pop and thread step, but the native prefilters
and deterministic-sequence fast path charge differently,
so the exact step-limit boundary can differ on extreme
patterns, and regex_match still exits at the first match
thread where the native search keeps looking for the
preferred match, which can differ only at that same
boundary.

Append: an alias-free local built by `x = append(x, v)`
(array or bytes) now grows in place behind a capacity
companion local ($gw_arr_append_grow /
$gw_bytes_append_grow, doubling, first append always
copies so a prior alias or a parameter's caller array is
never mutated; any other assignment and the let reset
the companion). A whole-function scan proves the local
never escapes as an alias (no store into another local,
container, record, user/extern call, closure, throw, or
ternary; read-only builtin arguments, index/slice,
binary operands, iteration, destructuring, template,
spread-into-literal, plain append source, and return
without finally are the allowed uses; cell-backed
locals and non-let/parameter bindings disqualify).
Comprehension accumulators and the split/split_ws
runtime helpers grow the same way. A 200,000-element
builder loop and 100,000-element comprehension run in
the Wasm host matching gw run. Not optimized, still
copying per append: escaped/captured/field/global
builders, the channel send queue, and str concatenation
(s += piece), which stays quadratic. The remaining std
stubs are unchanged and intentional host-service gaps:
std:sql (no sqlite3 in the host) and std:https/std:ai
(no TLS in the host); no other std module is stubbed or
refused by name after this lane. Cases
84-regex-family and 85-append-builder join the superset
corpus; sh selfhost/check-wasm.sh passes (18 positive
cases match gw wasm byte for byte, 67 superset cases
match gw run, 2 host-throw, 1 std stub, 10 host
exit/assert/int/float/bounds, 1 https stub, 1
record-callback host, 3 atexit host, 0 negative, 5
invalid refused by both), bounded nice 19 on cores 0-6.
The seed is stale by design in this lane; merging must
refresh it.
Lane gw212-e233 (2027-01-02, base ef468d7 / 2.0.8; lane
commit only, not merged, seed not refreshed): the Rust
checker accepted an enclosing-thread write after
spawn(fn() -> int = get()) where the captured reader
closure reads a record field or a scalar, while
checker.gw rejected it E233. Captures of a captured
closure (or of handlers stored under a captured
container) now stay live transitively with the escaping
context's kind in both checkers, so the write is E233
naming the spawn closure and awaiting the future joins
the reader; the same propagation closes the channel-send
and async wrapper variants. An array-element reader
called inside spawn now also names the spawn closure in
Rust (it said "handler", and awaiting never joined it).
h.cb() inside spawn, where cb is a fn-typed field whose
handler writes a capture, is E233 naming that capture in
both checkers (Rust said E217, checker.gw E233 naming the
holder; outside spawn the spelling stays E217 in both,
write (h.cb)() instead): the race walk treats it as the
stored-handler call it is, and the Rust spawn site
race-checks a lambda argument before its body, mirroring
the .gw order. checker.gw also stops marking the whole
definition-site environment live: only captures the
lambda body references (nested lambda bodies included)
stay live, so spawn(fn() -> int = 1) no longer keeps
every enclosing local live. Six checker cases and three
ok-cases cover the cluster (checker 545 cases); a
52-case probe cluster around spawn/async/channel reader
closures, stored handlers, and h.cb() agrees exactly
(exit code and message) between gw check and
checker.gw. cargo test passes (173 tests) and
sh selfhost/check.sh passes (parser 175 files, checker
545 cases, emit corpus 175 positive and 44 negative, 9
runtime-fail and 48 runtime-error cases, emitter fixed
point stage2.c == stage3.c at 4,656,664 bytes), bounded
nice 19 on cores 0-6. The seed is stale by design in
this lane; merging must refresh it.
Lane gw213-stdparity (2027-01-02, base e415510 / 2.1.1;
lane commit only, not merged, seed not refreshed): std
single-source, finished as far as the current language
allows. Audit first: the checker already derives every
std signature, record field, and declaration origin by
parsing the one shared source copy (checker/std-register.gw
over std-dispatch.gw), and the C emitter merges those same
declarations, so no std signature table exists on either
side; 46 modules, 213 top-level functions, 21 records,
130 methods, 11 externs, 147,487 source bytes. What was
still duplicated: the Rust STD_* constants against the
self-hosted emit/std-*.gw wrappers (a hand-regenerated
copy, guarded byte-identical but with no generator in the
tree), the Rust module list twice (the std_module match
and the unknown-module available string), the Wasm
backend's own 46-branch route table duplicating
std_source_for, and the hand-written std_effect_of summary
with nothing checking its names still exist. The lane
collapses each: tools/gen-std-gw.py regenerates the
wrappers from src/main.rs in their historical byte-stable
styles (a no-change regeneration is a no-op, proven by
corrupting one wrapper and watching --check fail, then
regenerating back to a clean tree), so the STD_* constants
are the one authored copy and the wrappers are generated;
src/main.rs lists the modules once in STD_MODULES, with
the lookup and the available list both derived from it
(the unknown-module diagnostic is byte-identical);
wasm_std_source delegates to std_source_for, keeping only
the std:sql stub, the std:jsonpath text, and the
queue/time/uuid/base32 leading-newline strip, with
wasm/import.gw importing std-dispatch.gw instead of the
four wrapper files directly. check-std-table.sh now also
runs the generator check, proves the dispatch branches
are exactly the module list, fails on any Wasm copy or
per-module Wasm route beyond sql/jsonpath or a changed
strip set (proven by re-adding a copy and watching it
fail by name), and fails when std_effect_of names a
function or record no std module declares (proven the
same way). New selfhost/check-std-differential.sh proves
signature and origin registration for every module
against the Rust oracle: per module a colliding function
(origin module and line), a wrong-arity call (expected
count), a wrong-type first argument (parameter name and
expected type), and a colliding record where one exists,
plus the unknown-module list; 151 probes over 46 modules,
stdout, stderr, and exit code identical between gw and a
gwc rebuilt from the lane sources, as they were on the
base tree. A dump of wasm_std_source for all 46 modules
plus an unknown module is byte-identical before and
after the delegation, and the seven std Wasm corpus cases
(27, 59, 60, 61, 64, 65, 82) match gw run through
wat-run.py. cargo test --bin gw passes (58 tests), gw
check passes on wasm.gw, and the rebuilt gwc checks
gwc.gw and wasm.gw. What remains duplicated by design:
the generated wrappers themselves (removing them needs a
compile-time embed in the language), the gw-side module
list in std-dispatch.gw against the Rust table (guarded
for set, order, and branch coverage), the std_effect_of
effect summary (names guarded, effects still hand-derived
from the bodies), the two Wasm-specific std texts, and
the module lists in user documentation (STDLIB.md,
README, SKILL.md), which are docs, not compiler tables.
Seed refresh is owed at integration: wasm/import.gw and
std-dispatch.gw changed, so the checked-in seed no longer
re-emits the tree.

Lane gw208-errprefix (2027-01-02, base 8dbd9f9 / 2.0.6;
lane commit only, not merged, seed not refreshed): a
gwc-built program printed bare R-code runtime errors
while gw prefixes the entry file:line:column. The emit
loader now stamps every node with its packed native
location (line << 32 | column in the file it was written
in; float literals keep their spelling in raw), the
entry basename travels in EmitCtx, and every emitted
runtime helper that can fail takes the call site's
location and prints through gw_fail/gw_fail_map_key,
mirroring the native fail(): arithmetic, bounds, slice,
map key, parse, min/max, sum/cumsum/reduce, range,
join/replace/repeat, choice/unique/shuffle/sort/reverse
limits, read_file/read_bytes, unhex, rand_bytes/
rand_int, and recursion (the call site is stored in the
exception state before each user, method, and
function-value call, so gw_enter names the recursive
call). Failures the native runtime prints bare stay
bare: out of memory (now with its R004 code), thread
start, FFI callbacks, and equality depth. Adjacent
parity fixed on the way: abs of the most negative int
is itself, bool() takes "1"/"0", int(float) is R008
out of range instead of an undefined cast, split_ws
past its limits returns the empty array, and the
join/replace/sort/reverse/unique/shuffle limits and
messages match native. Crypto builtins stay
emit-subset rejected, so their R009 lengths have no
emitted site. check-emit.sh now byte-compares stdout,
stderr, and exit code for all 48 runtime-error cases
(35 new) plus positive case
134-runtime-error-parity; sh selfhost/check-emit.sh
passes (174 positive, 44 negative, 9 runtime-fail, 48
runtime-error, all exact) and sh selfhost/check.sh
passes (parser 171 files, checker 536 cases, emit
corpus, emitter fixed point). The seed is stale by
design in this lane; merging must refresh it.

Lane gw206-optmethod (2027-01-01, base ae23b14 / 2.0.4;
lane commit only): ?.len/recv/ready/wait on an optional
channel/future were accepted by both checkers with the
plain result type and void send/close allowed, while
both C emitters rejected or miscompiled it. Now ?.
follows the optional-record rules everywhere: none
short-circuits with arguments unevaluated, a present
container wraps the result, already-optional results
flatten (try_recv/recv_timeout, recv of an optional
element), and void send/close/recv-of-void are E212.
Wasm already rejected optional channel/future methods
clearly. Case 128-optional-channel-future-method
(renumbered at integration) plus two checker cases.

Lane gw206-assert (2027-01-01, base ae23b14 / 2.0.4;
lane commit only): a failing assert in a gwc-built
program printed only "assertion failed: ..." (twice
over with no message) while gw prints
"entry.gw:line:column R011 assertion failed" with the
message after ": " only when non-empty; assert_eq
rejected the optional message argument and printed
both sides in top-level form instead of the native
container-slot form. The emit loader stamps every
assert/assert_eq call with its native failure prefix,
the emitter prints it and writes the message and both
sides at exact length, and check-emit.sh gains a
runtime-fail corpus (9 cases byte-identical in stdout,
stderr, and exit code). Other emitted runtime errors
still lack the location prefix; see the fuzz lane.

Lane gw206-mapperf (2027-01-01, base ae23b14 / 2.0.4;
lane commit only): s + str(i) and str(i) + s allocated
the digit string through snprintf, then allocated
again to copy it. Both shapes now route to
gw_concat_int/gw_int_concat, hand-rolled digits into
the single result allocation, mirroring the native
gc_concat_int_fast; gw_str_int shares the digit
routine, operands evaluate left to right, and a user
function or variable named str never fuses.
Lane-measured map benchmark (100k insert + 100k
lookup): 153.6 to 93.5 ms default, 160.1 to 91.9 ms
--release. Case 129-str-int (renumbered).

Lane gw206-cache (2027-01-01, base ae23b14 / 2.0.4;
lane commit only): gwc_cache_key hashed entry plus
imports, mode, and cc, but nothing about the compiler
itself, so a patched gwc at the same --version served
the pre-patch binary from cache. The key now includes
gwc_compiler_identity(), the SHA-256 of the gwc
executable (checker, emitter, runtime template,
embedded std, payload archive), material
gwc-cache-v3; an unreadable executable disables the
cache rather than keying on anything weaker.
check-native.sh gains the patched-compiler case.

Lane gw207-regexperf (2027-01-02, base 21594b6 / 2.0.5;
lane commit only): the emitted regex core is
byte-identical to runtime/gw.c gwre_*, so the gap was
allocation. find/find_all/split materialize spans
through gw_regex_span_block (one pointer storage plus
one byte block) instead of a GC malloc per row and
span, and the core is emitted outside the
malloc->gw_gc_malloc macros, on the real C allocator
exactly like native. Case 127-regex-span-block.

Lane gw207-fib (2027-01-02, base 21594b6 / 2.0.5; lane
commit only): a --release payload build used TinyCC
code generation even with a system cc present (fib(32)
about 130 ms against about 8 ms for the same emitted C
at cc -O3). --release payload builds now probe a
system cc and compile at -O3 against the payload musl
(static musl kept, "(payload, cc -O3)" named, own cache
identity); no usable cc or a cc failure falls back to
the pruned, stripped payload TinyCC build with a note.
Default/run, --static, explicit CC, GW_NO_PAYLOAD, and
the extern-library decline keep their routes.
check-payload.sh proves the cc route, its cache
identity, and the failing-cc fallback.

Lane gw207-concat (2027-01-02, base 4418074, the fib
lane on 21594b6 / 2.0.5; lane commit only): proven
alias-free str builders carry a GwStrGrow companion
(ptr/len/cap/cp) beside the bare pointer, like a Rust
String; the fast path extends in place inline from the
companion alone, no gw_concat_owned call, registry
hash, or registered-length lookup per iteration. The
slow path grows by realloc through gw_gc_grow_block;
a foreign value copies first, plain rebinding resets
the companion, NUL-bearing values keep the length
registry via a negative cap, and len(x) answers from
the companion codepoint count when known. Case
126-growable-append-concat extended. Lane-measured
concat median 5.69 ms against Rust 6.08 ms, and
27.9 ms against 29.8 ms at 2M: a thin win, not a
fastest-on-everything claim.

Lane gw208-wasmregex (2027-01-02, base 8dbd9f9 / 2.0.6;
lane commit only): the Wasm backend refused the whole
regex family by name, which also refused the four
std: modules that reach for regex_match (money, semver,
units, validate). regex_match is now inlined as a
prelude Thompson NFA (prelude-regex.gw parser,
prelude-regex-vm.gw compile/simulate, injected only
when regex_match is referenced and not shadowed),
simulated as a set of states since only the boolean
matters. The parser mirrors the native gwre_* one rule
for rule: escapes and hex forms, classes with POSIX
forms, inline and argument flags, named and
non-capturing groups, brace quantifiers, assertions,
and every rejection (backreferences, lookaround,
double quantifiers, quantified anchors, unknown
escapes/flags/groups), with the native limits answering
false (pattern 8192 bytes, text 16 MiB, groups 32,
nesting 128, quantifier 1000, program 8192
instructions including save slots, classes 1024,
merged class ranges 512). The 32M step budget is
charged per closure visit instead of per Pike thread,
so its exact boundary is approximated, and an earliest
match answers true without running the budget out.
The rest of the family (find/find_all/split/replace/
valid) stays refused by name, regex_match as a value
stays refused like the other inlined builtins, and a
user or local regex_match still shadows it. Case
83-regex-match (direct coverage plus the four modules).
Proof, bounded nice 19 on cores 0-6: check-wasm.sh
passes (18 positive, 65 superset including
83-regex-match), and the engine differentially matches
the native builtin on 5,835 curated pattern/text/flag
cases and 3,000 seeded fuzz cases run under gw run,
invalid UTF-8 and NUL text included. The seed is stale
for these sources by design in this lane, so a merge
must refresh it.

Lane gw208-seedsize (2027-01-02, base 8dbd9f9 / 2.0.6;
lane commit only, not merged, not pushed, seed not
refreshed): the concat companion is limited to builder
loops. Only a proven alias-free str builder with a
concat-assign inside a loop (while/for/for-pair,
branches inside the loop included) gets a GwStrGrow
companion, and only its in-loop sites inline the fast
path; its sites outside the loop take one noinline
gw_concat_piece call that maintains ptr/len/cap/cp
(exact codepoint count included), and a straight-line
builder with no loop site keeps the amortized
gw_concat_owned registry path at one call per site.
Measured on the seed candidate (gwc emit of gwc.gw,
fixed point stage2.c == stage3.c byte for byte):
7,805,491 bytes, down from the 13,205,462-byte seed
(-41%), 1,163,406 gzipped against 1,641,170 (-29%);
inline gw_concat_grow sites fall from about 10,317 to
about 1,114, with about 2,410 gw_concat_piece and
6,815 gw_concat_owned sites. Self-emit time is
unchanged within noise (46.5-48.1 s against a 48.2 s
baseline, nice 19 on cores 0-6), cc -O1 builds the
candidate in 51 s to a 2.60 MB gwc against 4.78 MB
from the bloated stage1, and a --release concat
binary halves to 22,672 bytes from 46,648. Concat
benchmark (2M x 10 chars, median of 31 rotated runs,
nice 19, cores 0-6, another lane compiling): new
25.32 ms, previous companion-everywhere build
25.21 ms, Rust push_str 25.83 ms -- the loop win
survives, still thin. Case 126 extended with
straight-line builders, out-of-loop appends on a loop
builder, NUL/self-concat on both paths, and
for-pair/for-map/while builders; check-emit passes
in full. The checked-in seed still carries the old
13.2 MB form until a release refreshes it from a
merged tree.


Lane gw205-emitter (2027-01-01, base `ae23b14`, the 2.0.4
release; lane commit only, not merged, not released, seed
not refreshed): three emitter probes against the Rust gw
oracle. Bytes slice() already matched in every value
position and on R003 bounds (negative, reversed, and
past-the-end all error identically); what did not match
was a user fn named like a core builtin -- fn slice,
generic and async forms included -- which native rejects
E202 while the emitter emitted and called it, shadowing
the builtin lowering. Registration now rejects the 14
core builtin names for plain declarations; methods keep
their namespace (Bag.len still emits). A record method
used as a value (p.inc without a call) is native E217 in
every position; the emitter already rejected it, but
typed positions (argument, array, map, annotation,
assignment, ternary, record field) reported a blank type,
so node_type now fails by name for plain, generic,
inherited, and interface methods. The real gap was
shared-cell capture through spawn: a spawn closure
calling a captured closure variable
(spawn(fn() -> int { return get() })) was rejected
"call unknown get", because capture collection scanned
var nodes only and the callee name rides in the call node
text; collect_used now captures a called variable too,
so the fn value and the shared cell it reads reach the
worker, nested spawn included, while a local shadow
inside the closure stays local. Async ordering itself is
thread scheduling in both implementations (the oracle
prints both orders across runs), not eager execution.
Proof, bounded nice/taskset on the shared box:
check-emit.sh passes (165 positive cases match gw run
exactly, 44 negative rejected clearly, including new
124-spawn-captured-fn-call, 125-bytes-slice-positions,
reject-invalid/record-method-value, and
reject-invalid/fn-core-builtin), and gw check passes on
emit.gw. Left for the checker, by design: E233 capture
races through a called closure and core-builtin local or
parameter names, which native rejects and the emitter
alone still accepts.

Lane gw205-checker (2027-01-01, base `ae23b14`, the 2.0.4
release; lane commit only, not merged, not released, seed
not refreshed): checker unknown-typed holes in the
generics/containers/closures/async/spawn/channel area,
inventoried differentially against Rust `gw check` (the
2.0.2 oracle binary) before choosing the batch. Four
divergent clusters, all fixed in the .gw checker. A generic
instantiation whose type argument names an unknown type
was accepted whenever the argument value was unknown-typed
(id[[Nope]]([]), id[Nope?](none), id(channel[Nope]()),
id[[unknown]]([])); the clone check now validates the
substituted type arguments at the template, like the Rust
monomorphizer, so the E216 lands at the declaration. A fn
type whose parameter is itself a fn type (or a container of
one) was split at the inner arrow, truncating the expected
type in diagnostics and rejecting valid closures taking a
callback; fn_arrow now finds the top-level arrow at every
checker site, and FFI crossability rejects a nested
callback parameter/result and a record callback field,
which the truncated parse had masked or accepted. An
inferred generic call fed its arguments the expected type,
so an empty container, a none, and subtype/optional literal
conversions a concrete call accepts slipped through; Rust
checks such arguments against the pattern type with no
expected type, reports an optional-of-type-parameter part
fed a plain value in pattern spelling ([T?] with [1] is
"expected T?, got int"), and reports a concrete mismatch
inside a container/fn/generic argument at the differing
leaf ("expected int, got str", not the whole fn type),
including a generic method's own inferred parameters
beside the owner's concrete ones; explicit instantiation
keeps the whole-type report. 1,027 differential probes:
every probe agrees exactly after the fix except three
error-order probes (Rust checks function bodies before
top-level statements, so a body error beats a top-level
one; the .gw checker reports the top-level error first),
a general phase-order difference left as found. New
cases: 12 reject cases and 3 ok cases (lambda-fn-param-ok,
nested-fn-value-ok, generic-method-owner-own-ok). Bounded
on the shared box, nice and timeouts: sh selfhost/check.sh
passes (parser 171 files byte-identical to gw ast, checker
520 cases, emit corpus and emitter fixed point unchanged).

Lane gw205-wasmvalue (2027-01-01, base `ae23b14`, the
2.0.4 release; lane commit only, not merged, not
released, seed not refreshed): two Wasm acceptances of
programs both checkers refuse are closed. An inlined
builtin taken as a value (`let f = base64_encode`, the
json family, `chr`, `sha1`, `https_request`, the float
parser helpers) built a closure over the prelude
declaration the backend inlines to call it, where both
checkers refuse a builtin name as a value (E205 unknown
variable); prelude and float-parser declarations are
now stamped at injection and collected with
`WasmFn.is_builtin`, and inference and emission refuse
the name as a value, while a user function shadowing
the builtin name is never stamped and stays an ordinary
function value (case 46-host-builtin-shadow), as does a
std function. A result on the left of `??` unwrapped
like an optional, where both checkers refuse it (E213,
a generic `T!` instantiated to `int!` included);
inference, binary emission, and the long-chain emission
now accept an optional left only. The invalid forms
live in `wasm-cases/reject-invalid/` (4 cases), which
check-wasm.sh requires `gw run` and the backend both to
refuse. Proof, bounded on the shared box (nice 19,
taskset 0-6): the four invalid cases are refused by
both with the E205/E213 forms natively and the named
wasm subset refusal in the backend, the shadow and
std-function values and a generic optional `??` still
match `gw run` through wat-run.py, `gw check` accepts
wasm.gw and gwc.gw, and sh selfhost/check-wasm.sh
passes (18 positive cases match gw wasm byte for byte,
61 superset cases match gw run, the host cases as
before, 0 negative cases, 4 invalid cases refused by
both). The full suites and the seed refresh belong to
the integration release.

Lane gw206-shadow (2027-01-01, base ae23b14 / 2.0.4; lane
commit only, not merged or released, seed not refreshed):
a local lambda named chr printed B natively and 1066 in
self-hosted Wasm. Probe of all 250 builtin() names as a
local fn(int)->int and as a parameter: the 14 core names
(print len sum min max cumsum range str int float bool
bytes append slice) cannot be bound at all (E204, both
checkers); of the 236 bindable names the self-hosted
checker accepted every shadow, the Rust checker rejected
215 local / 228 parameter shadows by applying the builtin
signature (21 / 8 passed only where the builtin shape
coincided, still running the builtin: local abs printed
66, not 1066), and self-hosted Wasm rejected 69 local /
76 parameter host/ptr shadows by encoding "host/ptr
builtin wins over a local, as natively". A lambda
capturing a shadowing local (chr, read_file) also failed
in Wasm: builtin call names were excluded from capture
candidates, so the prelude chr was resolved instead.
Local ok/err ran the constructors natively (ok printed
ok(66), err did not build), and strict effects charged
the builtin fs for a local read_file, directly in Rust
and transitively/captured in both checkers' scope-blind
inferred-effects walks. Semantics, matching the
self-hosted checker/emitter and the existing
spawn/channel/select_recv/ok/err/some handling: a bound
local or parameter shadows every other meaning of the
name (builtin, host/ptr builtin, constructor); calling a
non-function binding is E206, never a builtin fallback;
no builtin effect is charged. Rust checker call() now
resolves any bound local/parameter through the value
(local_calls) and skips builtin effect charging;
expr_expected ok/err and the emitter ok/err wrap gained
the local/user-function guards some already had; the CLI
cache checker revision moved to checker-e234-1 so a
pre-fix cached binary cannot keep printing B. Self-hosted
Wasm dropped the host/ptr exception in call inference and
emission, and builtin names are capture candidates decided
by the creation scope (bound: captured, including
capture-by-reference cells; unbound builtin/declared
fn/const: global). Both inferred-effects walks are now
scope-aware (parameters, let/let-pattern, for, match/if-let
bindings, catch, comprehension/reduce variables, lambda
captures via reference sites, repeated until stable).
Post-fix probe: all 236 bindable names pass Rust check,
self-hosted check, self-hosted Wasm, and self-hosted emit
as local and as parameter; native and Wasm spot runs
(chr ord split abs read_file args ptr_alloc tcp_listen
json_parse spawn exit pi, plus captures) all print 1066.
Cases: ok-cases/builtin-shadow-local-ok, cases
builtin-shadow-{nonfn-call,param-nonfn-call,wrong-arg},
strict-cases/strict-shadow-read-file-ok, emit-cases/130-builtin-shadow
and wasm-cases/81-builtin-shadow (81 on the superset list:
Rust gw wasm still refuses lambdas/fn types outright).
Proof, bounded one suite at a time: cargo test passes
(163 tests); check.sh passes (parser 171 files, checker
510 cases, emit corpus 164 positive / 42 negative, emitter
fixed point 3,264,378 bytes); check-wasm.sh passes (18
byte-identical, 62 superset including 81-builtin-shadow).

Lane gw206-std (2027-01-02, base `ae23b14`, the 2.0.4
release; lane commit only, not merged, not released, seed
not refreshed): std modules parity audit. One
deterministic edge-heavy probe per std: module (46
modules; validation-error paths only for the network
modules, explicit timestamps for cache/ratelimit, shape
only for uuid) was run under the Rust `gw`, the
self-hosted `gwc`, and the Wasm backend, and checked
under `gw check` and `gwc check`. Checker parity is
exact: all 46 probes and the combo probes (all-46
import, double import, shadowed std name, unknown
module, wrong arity/type) produce identical diagnostics.
The cluster fixed is the Wasm std surface plus the two
wrong-answer bugs the probes exposed. Pure builtins the
std modules reach for are inlined as prelude
declarations (pi/e, repeat with the native 4 MiB cap,
pad_start/pad_end, trim_start/trim_end, count_substr,
map_keys, array_index/array_contains, reverse, unique,
first_opt/last_opt, get_or, gcd, and a pure sha256);
the float math family (sin/cos/tan/asin/acos/atan/
atan2/hypot/pow/log/log10/exp) and write_str cross as
env.* host imports, answered by the wat-run.py Math.*
host; round (half away from zero), sign, and
is_nan/is_inf/is_finite are emitted in-module. The array
`in` operator now resets its scan temps on every
evaluation, so a membership test inside a loop (std:graph
bfs/dfs) no longer resumes where the previous scan
stopped and returns duplicates or loops on a cyclic
graph. Index and slice bounds failures abort with the
exact native line (R003 index/slice, R002 str index,
entry-file:line:column prefix stamped at load like
assert/int) instead of trapping unreachable or, for an
array index, silently reading past the end; the str
slice syntax still clamps, substr stays strict. A
process-ending exit/assert/bounds abort after a tcp call
no longer hangs wat-run.py: hostExit stops the tcp
daemon, which inherits the stderr pipe the runner reads
to EOF. On the C emitter side, std:path's own path_join
definition now wins over the core builtin (the second
path_join branch in emit_call was unguarded, so the std
plain join compiled to the builtin's absolute-replaces
join); path_stem was already guarded, and the gwc
build cache version moves to v3 so a binary cached by
the old emitter cannot satisfy the same source. Cases:
wasm-cases/82-std-builtins.gw (superset, the builtins
plus std:geo/bloom/graph/ui/dotenv/unionfind/audio over
them), wasm-cases/host/{index,slice,substr,str-index}-oob.gw
(exact native stderr and exit code), and
emit-cases/131-std-path-join.gw. Proof, bounded and
one suite at a time on the shared box: check-wasm.sh
passes (18 positive, 62 superset including
82-std-builtins, 10 host process-ending cases including
the four bounds cases), check-emit.sh passes (164
positive, 42 negative), and check.sh passes (parser
171 files byte-identical, checker 505 cases including
the std-table guard, emit corpus 164/42, emitter fixed
point 3,264,479 bytes). After the fix the probe set is 41/46 exact under Wasm; the remaining five are
the four regex_match modules (money, semver, units,
validate: the native engine is a full Thompson NFA/Pike
VM, and a half prelude engine would be wrong, so the
regex family stays refused by name) and std:sql (the
intentional clear-error stub). Under gwc the probe set
matches gw except the R003 location prefix (gwc prints
the bare R003 line, gw prefixes entry-file:line:column)
and cc discarded-qualifier warnings on stderr for the
http/retry probes. Also noted, not fixed: Wasm array
append copies and leaks per append, so building a large
array in a loop (a one-second 44.1 kHz std:audio tone)
is quadratic in time and memory where the native
growable append is linear; the seed is stale for these
sources by design in this lane (make seed-plain fails
its fixed-point step), so a merge must refresh it.
Lane gw206-fuzz (2027-01-02, base `ae23b14`, the 2.0.4
release; lane commit only, not merged, not released, seed
not refreshed): differential fuzzing of the .gw checker and
C emitter against the Rust `gw` oracle (seeded grammar and
mutation families; `gw check` vs `gwc check` exact, then
`gw run` vs `gwc run` exact when both accept; every
invocation capped at 5 s with the case process group and
any detached case binary killed, two workers, nice 19 on
cores 0-6). Clusters fixed: the checker accepted
break/continue outside a loop, a value return at top level
or in a `-> void` body, and a bare return in a value
function; it pointed the `move` diagnostic at the keyword
instead of the operand and reported top-level errors before
declaration-body errors, the reverse of the Rust order.
The emitter rejected a bare scalar `err(...)` (it now
infers `(str, E)!` like the checker), rejected printing or
`str()` of a Future/Channel (the native `record` form),
treated string slice expressions as strict instead of
clamping both ends like native (substr stays strict), and
had no call-depth guard, so tail recursion looped forever
and non-tail recursion segfaulted instead of failing with
`R006 recursion too deep` at the native 10000 limit (depth
is per thread in the exception state block and restored on
throw, like native). Runtime messages now carry the native
R-codes (overflow, division by zero, index/slice bounds,
str index `R002 index out of range`, min/max of empty,
file read, thread start, invalid hex, map key, replace/
repeat/split_ws limits, assertion), and `int()`/`float()`
parse strictly like native (invalid grammar and overflow
are R008/R001, not strtoll saturation). The gwc build
cache key now includes a hash of the compiler executable
itself (cache v3): a same-version emitter fix no longer
serves a stale pre-fix binary, proven by running one
source through the pre- and post-fix compilers against one
cache directory and getting each compiler's own behaviour,
with the second post-fix run a fast cache hit. Native cc
invocations pass `-w`, so generated-C warnings no longer
leak into program stderr. Proof, bounded on the shared
box: check-only fuzz batches agree 600/600, 1000/1000 and
1000/1000 on fresh seeds; run batches of 200 agree except
the known runtime-error location prefix below and 5 s
timeouts that reproduce on the oracle too (channel recv
with no sender; `gw run` of an extern sqrt needs about
9 s of cc, over the cap, and then prints the same 4.0).
sh selfhost/check-emit.sh passes (165 positive cases match
gw run exactly, 42 negative rejected clearly, 13 new
runtime-error cases match the R-code text and the stdout
before the error). sh selfhost/check.sh passes (lexer,
parser 171 files byte-identical to gw ast, checker 514
cases, emit corpus, emitter fixed point 3,313,012 bytes).
sh selfhost/check-driver.sh passes (29 cases). New
regression cases: nine checker cases (break/continue,
return forms, move column, declaration-before-top-level),
emit cases 132-bare-err-scalar and
133-slice-clamp-future-print (renumbered at integration,
since both lane numbers were also used by sibling
gw206 lanes), and
emit-cases/runtime-errors/. Known remaining gaps, found
or confirmed by the fuzz and not fixed here: emitted
runtime errors still lack the native `file:line:column`
prefix (every remaining run mismatch in the final batches
is that prefix alone); a bare or annotated non-scalar
`err(...)` payload is still emit-subset rejected (the
boxed result error field is a C string); the volatile
qualifier mismatch in generated C is masked by `-w`, not
fixed at the root; and deep recursion inside a spawn
worker segfaults in the Rust oracle itself while the
emitted binary reports R006.

Lane gw204-std (2027-01-01, base `42ba2c0`, the 2.0.3
release; lane commit only, not merged, not released, seed
not refreshed): std single-source, continued. The Wasm
backend no longer carries its own copies of std:queue,
std:db, std:https, std:task, std:ai, std:time, std:uuid,
or std:base32: wasm_std_source in wasm/import.gw routes
all eight to the one shared copy in emit/std-*.gw that the
checker and C emitter already use (queue/time/uuid/base32
through a strip of the one leading newline the native
STD_* raw strings start with, which their Wasm texts
historically omitted, so the loaded Wasm text stays
byte-identical). The seven wasm_std_source_* copies in
wasm/std-inline.gw and wasm/std-extra.gw and the inline
Queue literal in wasm/import.gw are deleted; those two
files keep only the genuinely Wasm-specific texts,
std:sql (a clear-error stub: the host has no libsqlite3)
and std:jsonpath (over the Json record and parser it
carries). Proof, bounded on the shared box: a dump of
wasm_std_source against std_source_for for all 46 modules
is identical before and after (40 byte-equal, the 4
stripped modules differing only by that leading newline,
sql/jsonpath differing on purpose);
check-std-table.sh passes (46 modules byte-identical to
src/main.rs) and now also fails if a Wasm copy of a shared
module reappears or a shared route is dropped, proven by
re-adding one copy and watching it fail by name; the six
affected Wasm corpus cases (27-import-queue,
59-std-time-uuid, 60-std-base32-jsonpath, 61-std-https,
64-std-task-db, 65-std-ai-https) match gw run byte for
byte through wat-run.py; gw check passes on wasm.gw and
gwc.gw. What remains duplicated is the Rust STD_*
constants against emit/std-*.gw, still guarded
byte-identical by check-std-table.sh: collapsing that
last pair into one .gw source needs a compile-time embed
in the language or generated wrappers, neither of which
this lane invents.

Lane gw202-cifix (2027-01-01, base `0fe86d8`, the 2.0.2
release; lane commit only, not merged, not released, seed
refreshed in the same commit, provenance recorded as the
parent commit): gwc spawning itself no longer goes through
the Linux-only `/proc/self/exe` literal, which does not
exist on macOS and failed every checker subprocess there
(the seed-macos CI leg: check, build/run, eval/test, LSP
diagnostics, stdin forms). The emitted runtime carries
`gwejh_gwc_self_exe_path` (stmt-c-header-bounds.gw, in
every emitted program, unused elsewhere): readlink
`/proc/self/exe` on Linux, `_NSGetExecutablePath` on
macOS, `GetModuleFileNameA` on Windows, each
realpath-canonicalised, with `argv[0]` resolution (slash
form realpath'd, bare name searched on `PATH` for an
executable) as fallback; `gwc_self_exe()` in
tools/common.gw reaches it through an extern, so no
language builtin is added and the checker/emitter surface
is unchanged. Every spawn site uses it (gwc.gw check,
convergence, stdin run/build; driver-cli check-internal;
driver-eval run/check/emit-c/wasm/emit; lsp
check-document/check), and so do the companion-payload
lookup beside the executable and the embedded-payload
self-read. Seed refresh needed two bootstrap iterations
(the old gwc's emitter predates the runtime helper, so a
header-only candidate first produced a gwc whose emitter
knows it, and that gwc emitted the final seed): seed C
6,697,921 bytes, 1,045,408 gzipped, candidate re-emits
byte-identically. check-seed-xplat.sh now also extracts
and runs the self-exe block: linux native, apple and
win32 simulated on Linux with stub platform calls,
including a bare-`argv[0]` PATH run where the stubbed
primary fails and the fallback resolves (on Linux that
run re-proves the primary call). Bounded on the shared
box, nice and timeouts: seed-build.sh --no-payload passes
(fixed point, self-build, fixture 12503), the three xplat
modes pass, and spawn checks through a symlink, a
relative path, and a bare PATH name pass, with eval,
emit-c from stdin, run from stdin, and a check diagnostic
unchanged. CI seed jobs (Linux matrix, seed-macos,
seed-windows, release gwc-seed) tee the seed build log,
raise a public `::error` annotation with the log tail on
failure plus a job-level failure annotation, and upload
the log as an artifact. Not proven here: a real macOS
runner (clang, `_NSGetExecutablePath`, and the whole seed
build there) and a real Windows seed build (runtime body
still POSIX); the first green seed-macos run is that
proof, and until then macOS seed stays runner-pending.

Lane gw203-checker (2027-01-01, base `0fe86d8`, the 2.0.2
release; lane commits only, not merged, not released, seed
refreshed in the following lane commit): checker unknown
holes inventoried differentially against Rust `gw check`
before choosing the batch. The builtin signature table is
complete (245 table rows plus append/spawn/channel/
select_recv/unwrap_or handled beside it; `is_builtin`
matches the Rust `builtin()` list 250/250), and 922 probes
feeding wrong-typed values to every unknown-typed builtin
argument agree exactly. Unknown methods and fields on
known receivers (primitives, containers, optional/result,
enum, Json/TestCtx, Channel/Future, ptr, records) and the
match family (missing enum variant, duplicate case, case
after else, wrong-enum variant, some/none/ok/err pattern on
the wrong type, binding types, must-return interaction)
also agree: match exhaustiveness was then checked by
neither checker (superseded in 2.0.9: both checkers
now reject a non-exhaustive match with E211). The one divergent cluster was the builtin record
types. DateTime was known as a type name but carried no
fields, Json/TestCtx/DateTime record literals were unknown
records, bare Future/Channel types got the unknown-type
message instead of the generic rejection, a user generic
record named Json/DateTime/TestCtx accepted the bare
spelling, a user non-generic Future/Channel accepted
Future[int]/Channel[int], and none of the five names
collided with enum/const/extern/function/local
declarations. The checker now registers Json, DateTime,
and TestCtx with their Rust fields unless the program
declares its own record with the name (the user record
wins and can be a parent; extends/implements of the
builtin names stay unknown, like Rust expansion over user
declarations), so literals, field/optional-field access,
assignment, unknown field/method diagnostics, and FFI
crossability (DateTime/TestCtx cross, Json does not) flow
through the ordinary record paths. All five names occupy
the one namespace, and bare Future/Channel plus the user
generic/non-generic spellings match Rust. 1,338
differential probes in total: the 70 pre-fix divergences
were all this cluster, and every probe agrees exactly
after the fix, diagnostics included. New cases: 15 reject
cases and 2 ok cases (builtin-record-ok,
builtin-record-override-ok). Bounded on the shared box,
nice and timeouts: sh selfhost/check.sh passes (parser
171 files byte-identical to gw ast, checker 505 cases,
emit corpus and emitter fixed point unchanged).

Lane gw201-checker (2027-01-01, base `95385da`, the 2.0.1
release; lane commit only, not merged, not released, seed
not refreshed): the checker std signature table is
single-sourced. The hand-maintained signature table in
collect-and-check.gw and the origin table in
checker/std-origins.gw are deleted; checker/std-register.gw
parses each imported module's inline source (the single
copy in emit/std-*.gw) and registers signatures, record
fields, externs, generic parameters, and declaration
origins from it, expanding transitive std imports (std:ai
pulls std:https) in written order. The module list and
source dispatch move to selfhost/std-dispatch.gw, shared by
checker and emitter, and std:queue gains its inline source
there (the emitter still lowers Queue as a runtime type).
Differential proof before deleting the tables: the derived
rows match the old tables exactly, 375 signatures and 375
origins, and the inline sources match the Rust STD_*
constants byte for byte, 46 of 46 modules, after fixing
five drifted copies (std:color, std:math, std:path, and
std:text missing the leading newline; std:xml also had a
reworded comment). selfhost/check-std-table.sh guards that
copy and the module-list order against src/main.rs and runs
from check.sh. New cases: every std module imported in one
program (ok-cases/std-all-modules-ok.gw) and a std:math
collision pinned at its declaration line. The inferred
std effects summary (std_effect_of) stays by hand, and a
std source declaring a kind registration does not model
(const, enum, interface, trait, top-level, needs) is an
internal error, never a silent skip. Bounded on the shared
box, nice and timeouts: sh selfhost/check.sh passes
(parser 171 files byte-identical to gw ast, checker 488
cases, emit corpus 160 positive and 42 negative, emitter
fixed point), and the std differential cases match gw
check exactly, diagnostics included.

Lane gw200-listdir (2027-01-01, base `c2762b1`, the 1.9.9
release; lane commit only, not merged, not released, seed
not refreshed): the self-hosted C emitter now lowers the
filesystem builtins that were still rejected as outside the
subset -- `list_dir` (`[str]`, readdir order without `.` and
`..`, `[]` when the directory cannot be read, stopping just
past 100000 entries), `file_size` (`int?`, the stat size as
`some`, `none` when stat fails), and `temp_dir` (`$TMPDIR`,
`/tmp` only when unset, so an empty TMPDIR stays empty) --
plus the related missing `file_mode` (permission bits,
`-1` when missing or the path holds an embedded NUL),
`path_stem`, and `path_is_within` (lexical, whole-component
containment after cleaning), all mirroring the native
runtime including its embedded-NUL split (`list_dir` and
`file_size` truncate at the NUL, `file_mode` and
`path_is_within` refuse it). `path_extname` now matches
native too: the dot must sit inside the basename past its
first byte, so `a.b/c` and `.hidden` have no extension and
`a/b.txt/` gives `.txt`. The fs/path names joined
`is_builtin_name`, so closures may call them, while a user,
std, or extern function of the same name still wins (the
`std:path` `path_stem` keeps its own semantics). Corpus
case `120-list-dir-fs.gw` covers the family. Bounded
measurement on the lane: emit cases 15, 29, 69, and 116
match `gw run` byte for byte through emit + cc, shadow and
std-import probes match, `gw check` accepts the modified
emitter sources, and `sh selfhost/bootstrap.sh` passes
with the emitter fixed point intact. The full emit corpus
and the seed were not rerun or refreshed on this lane.

Measured 2027-01-01 on the 2.0.0 tree (the 1.9.9 release
c2762b1 plus CI parity lane e8499b5 cherry-picked as
345ccfc, Wasm effects/ownership lane 2e81dc4
cherry-picked as 4817d26 resolving its PARITY.md section
against the emitreject section, emitter lambda/builtin
lane 6174773 cherry-picked as 5b6d241, and the lambda
optional-return lane 059513f integrated as 21d4633 for
its non-duplicate corpus only -- its is_fn_type guard
already landed with 6174773 -- renumbered emit 114 to
118 and Wasm superset 75 to 79; the integration commit
is dae5083, and d7b95a4 then fixed gw_rand_float to cast
through long long after seed-no-cc-check failed on
__floatundidf, which the payload TinyCC/musl link does
not provide): the release suites pass on the merged
tree, run one at a time, bounded. cargo test passes 162
tests; the release gw and the seed-built gwc both
report 2.0.0. sh selfhost/check.sh passes (lexer, parser
167 files byte-identical to gw ast, checker 486 cases,
emit corpus 158 positive and 42 negative, emitter fixed
point 3,223,784 bytes). sh selfhost/check-wasm.sh
passes (18 positive cases match gw wasm byte for byte,
61 superset cases match gw run, 2 host-throw cases
caught in-module, 1 std stub case, 6 host
exit/assert/int/float cases, 1 https stub case, 1
record-callback host case, 3 atexit host cases, 0
negative cases rejected clearly; the reject directory
is empty). sh selfhost/check-driver.sh passes (29
cases). GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh measures all 49 examples:
emitter pass=49 reject=0 wrong=0 skip=0, checker
agree=49 disagree=0. sh selfhost/check-gwc.sh reaches
the unified gwc fixed point (6,690,092 bytes). sh
selfhost/check-tools.sh passes (fmt/pkg/bindgen
corpora, LSP diagnostics 316/316). The seed was
refreshed once from the merged tree through the Rust
stage-0 route; its provenance commit is d7b95a4, seed C
is 6,690,092 bytes, 1,045,954 gzipped, and the
candidate re-emits itself byte-identically. make seed
builds the embedded gwc (5,209,849 bytes, reports
2.0.0) and sh selfhost/check-payload.sh ./gwc passes.
make seed-check, sh selfhost/check-seed-xplat.sh, and
make seed-no-cc-check all pass. The CI parity matrix
added in this release is Linux x86-64 only and no
runner has verified it yet; the first green CI run is
the proof. Suites not rerun for this release keep their
earlier measurements below.

Measured 2027-01-01 on the 1.9.9 tree (the 1.9.8 release
493152b plus stored-closure spawn lane decb22b
cherry-picked as 4fce432, resolving its spawn typing
against the 1.9.8 partial non-variable branch -- the
lane version, with the variable-shadow guard and the
zero-parameter supported-return check, replaces it --
and binding-match/Wasm lane 1abd976 cherry-picked as
94f3daf; both lanes' PARITY.md sections are kept below,
and the integration commit is 833b964): the release
suites pass on the merged tree, run one at a time,
bounded. cargo test passes 162 tests; the release gw
and the seed-built gwc both report 1.9.9. sh
selfhost/check.sh passes (lexer, parser 167 files
byte-identical to gw ast, checker 485 cases, emit
corpus 155 positive and 42 negative, emitter fixed
point 3,189,046 bytes). sh selfhost/check-wasm.sh
passes (16 positive cases match gw wasm byte for byte,
59 superset cases match gw run, 2 host-throw cases
caught in-module, 1 std stub case, 6 host
exit/assert/int/float cases, 1 https stub case, 1
record-callback host case, 3 atexit host cases, 2
negative cases rejected clearly). sh
selfhost/check-driver.sh passes (29 cases).
GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh
measures all 49 examples: emitter pass=49 reject=0
wrong=0 skip=0, checker agree=49 disagree=0. sh
selfhost/check-gwc.sh reaches the unified gwc fixed
point (6,654,102 bytes). sh selfhost/check-tools.sh
passes (fmt/pkg/bindgen corpora, LSP diagnostics
316/316). The seed was refreshed once from the merged
tree through the Rust stage-0 route; its provenance
commit is 833b964, seed C is 6,654,102 bytes, 1,039,157
gzipped, and the candidate re-emits itself
byte-identically. make seed builds the embedded gwc
(5,197,521 bytes, reports 1.9.9) and sh
selfhost/check-payload.sh ./gwc passes. make seed-check,
sh selfhost/check-seed-xplat.sh, and make
seed-no-cc-check all pass. Suites not rerun for this
release keep their earlier measurements below.

Measured 2027-01-01 on the 1.9.8 tree (the 1.9.7 release
8da0fe7 plus checker-residual lane ec32c61 cherry-picked
as 8592431, resolving its PARITY.md section against the
1.9.7 section, and emitted-GC speed lane bf360cd
cherry-picked as 6726ad7; that lane's seed refresh
2562db2 was not cherry-picked -- its provenance is
bf360cd on the 1.9.6 tree and it conflicts with the
1.9.7 seed -- so the seed was refreshed once from the
merged tree instead, below; and the integration commit
b0d4d84): the release suites pass on the merged tree,
run one at a time, bounded. cargo check passes and
cargo test passes 161 tests; the release gw and the
seed-built gwc both report 1.9.8. sh selfhost/check.sh
passes (lexer, parser 167 files byte-identical to
gw ast, checker 481 cases, emit corpus 153 positive
and 42 negative, emitter fixed point 3,173,786 bytes).
sh selfhost/check-wasm.sh passes (15 positive cases
match gw wasm byte for byte, 59 superset cases match
gw run, 2 host-throw cases caught in-module, 1 std
stub case, 6 host exit/assert/int/float cases, 1 https
stub case, 1 record-callback host case, 3 atexit host
cases, 2 negative cases rejected clearly). sh
selfhost/check-driver.sh passes (29 cases).
GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh
measures all 49 examples: emitter pass=49 reject=0
wrong=0 skip=0, checker agree=49 disagree=0. sh
selfhost/check-gwc.sh reaches the unified gwc fixed
point (6,630,161 bytes). sh selfhost/check-tools.sh
passes (fmt/pkg/bindgen corpora, LSP diagnostics
313/313). The emitted GC collector now caches its
scratch buffers between collections, radix-sorts block
addresses, and sweeps in address order; on the lane
measurement (lab VPS under load, nice) the TinyCC seed
check of gwc.gw went from 150.7/155.3 s to 64.0 s and
the cc -O1 check from 62.2 s to 48.1 s. The seed was
refreshed once from the merged tree through the Rust
stage-0 route; its provenance commit is b0d4d84, seed
C is 6,630,161 bytes, 1,035,849 gzipped, and the
candidate re-emits itself byte-identically. make seed
builds the embedded gwc (5,189,249 bytes, reports
1.9.8) and sh selfhost/check-payload.sh ./gwc passes.
make seed-check, sh selfhost/check-seed-xplat.sh, and
make seed-no-cc-check all pass. Suites not rerun for
this release keep their earlier measurements below.

Lane gw200-httpssql (2027-01-01, base c2762b1, the
1.9.9 release): https and std:sql link no system library
on either native route. The Rust runtime dlopens libssl
by soname at the first https call (it previously linked
libssl.so.3/libcrypto.so.3 with --no-as-needed, so an
https program would not start without them) and the Rust
emitter resolves sqlite3 externs through a dlopen shim
(it previously linked -lsqlite3), matching the self-hosted
emitter. GW_LIBSSL / GW_LIBSQLITE3, when set, name the one
library to load, so a bundled copy beside the program
works without a system install; otherwise the usual
runtime sonames are tried (libssl.so.3/.so/.so.1.1 and
dylibs, libsqlite3.so.0/.so and dylibs). A missing library
is a clear err on every route, never a link/startup
failure or the sqlite shim exit(1) it replaces:
https err("https unavailable: libssl not found ..."),
sql_open err("sql unavailable: libsqlite3 not found ...")
(sqlite3_open shim -1), and the Wasm stubs keep the same
err shape (https/sql unavailable in the Wasm host). gwc
now also declines the static payload for an https call
(the /*gw-https*/ call-site marker), like sqlite, instead
of building a program whose https can only err. No
OpenSSL/SQLite code is bundled; the dependency is runtime
only and optional. Verified: sh selfhost/check-https-sql.sh
passes (both routes missing-library err forms byte-equal,
no libssl/libcrypto/libsqlite3 DT_NEEDED, bundled-copy
load via the env vars), the local-CA TLS fixture answers
verified https on both routes, emit case
119-std-https-sql agrees, the Wasm std stub prints the new
sql form, and the cli https/sql fallback + sql tests pass.
Full suites and the seed refresh stay with integration.

Lane gw199-emitspawn (2027-01-01, base `8da0fe7`, the
1.9.7 release; lane commit only, not merged, not released,
seed not refreshed): the self-hosted C emitter now spawns a
stored closure value, not only an inline lambda or a named
function. Any other `fn() -> T` expression -- a variable or
alias, an array/map/tuple element (dynamic index included),
a plain or generic record field, a nested container element
-- types as `Future[T]` in the emitter and runs through one
cached helper per closure type: the closure's env/fn pair
travels to the worker thread, which calls it once under the
same exception frame as the inline spawn, so captures read
through their shared cells at call time, a worker throw
reappears at await, and scalar, boxed, and void returns all
land in the future like native. Which stored closures may
spawn stays the checker's E233 call (an unknown-origin value
-- returned from a call, appended, unwrapped from an
optional, a stored named function -- is still rejected
there, unchanged). Corpus case
`114-stored-closure-spawn.gw` covers the stored forms,
reassignment, a local stored closure, a stored closure
spawning another, spawning one value twice, and
bool/float/void/boxed/throw/channel results. Bounded
measurement on the lane: the 16 spawn/closure emit cases
(19, 24, 25, 33, 57, 75, 76, 79, 81, 85, 87, 98, 102, 108,
111, 114) match `gw run` byte for byte through emit + cc,
and `sh selfhost/bootstrap.sh` passes with the emitter
fixed point intact (stage1.c == stage2.c == stage3.c,
3,167,631 bytes). The full emit corpus and the seed were
not rerun or refreshed on this lane.

Binding match patterns and Wasm optional match (lane on the
1.9.7 tree, not yet released): `case some(v)` / `case ok(v)` /
`case err(e)` bind the payload in the Rust checker, C emitter,
and Wasm backend and in the .gw checker, emitter, and Wasm
backend (`_` discards; the same name may bind different types
in sibling cases; a wrong subject shape is E211 and a name
already in use is E204, with identical diagnostics from both
checkers). The Rust Wasm backend also matches over optional,
result, and array subjects by structural equality (`case 41`
and `case none` against an `int?`, `case ok(7)` against an
`int!`), as the .gw Wasm backend already did; binding and
`none` cases there also work over optional/result records and
maps, which have no structural equality in that backend.
New corpus: emit case 115, Wasm case 75 (both backends), three
checker cases and one ok-case. Bounded checks on the lane:
the new cli test passes, the new emit/Wasm cases match
`gw run` in every backend, the pre-existing match emit cases
(17, 17-scalars, 21, 32, 51) and Wasm cases (12, 14) still
match, and `gw check` accepts the modified checker/emit/Wasm
.gw sources. Full suites and the seed refresh belong to the
integration release.

Wasm effects/ownership and float literals (lane
gw1100-wasmeffects on the 1.9.8 tree at 94f3daf, not yet
released, seed not refreshed): the self-hosted Wasm backend
now lowers the effects and ownership contracts exactly as
the Rust backend does -- a needs clause on a function,
method, or generic is accepted and dropped, a provide
block is an ordinary scoped block, and move/borrow infer
and emit the inner value unchanged -- so the last two
wasm-cases/reject/ programs (effects needs, ownership
move) joined the corpus as 76-effects-ownership (positive,
both backends) and 78-generic-effects-ownership
(superset), and the reject directory is empty with no
other valid-program reject known. A float literal now
crosses at its exact source spelling (the raw text
parselib keeps, as the C emitter already emitted) instead
of the %.15g AST-dump text, so 1.0000000000000002 keeps
its last bit and a below-maximum spelling is not clamped
to the maximum (77-float-literal-precision, positive).
Extern functions as values stay refused by name in the
backend, recorded here as a spec decision rather than a
subset gap: both checkers refuse the program itself (E205
unknown variable, checker case extern-fn-value), so
accepting it in Wasm alone would diverge from gw run.
Bounded measurement on the lane: sh selfhost/check-wasm.sh
passes (18 positive cases match gw wasm byte for byte, 60
superset cases match gw run, the host cases as before, 0
negative cases), examples/ownership.gw matches gw run
through the backend, examples/effects.gw runs through it,
and gw check accepts the modified wasm sources. The full
suites and the seed refresh belong to the integration
release.

Emitter rejects and lambda captures (lane gw1100-emitreject on
the 1.9.8 tree plus the stored-closure spawn and binding-match
lanes, not yet released): a lambda free name is now classified
at the lambda reference against its lexical environment, so
consts and every checker builtin -- some, first_opt, type_name,
format, floor, channel[T], an explicit generic call -- resolve
as globals inside a lambda instead of rejecting as a capture
not in scope, while a user variable or function shadowing a
builtin name still captures or resolves as the user
declaration, as native resolves it. A function returning an
optional (fn() -> int?) is a function type everywhere, not an
optional function; the boxed-optional classifier now guards
fn types the way the result classifier already did, so such a
lambda in a variable, container, record field, parameter, or
return emits compilable C instead of naming a GwOpt_ type that
was never declared. The emitter also gains the scalar and
random builtins it used to reject -- bool, clamp, gcd, sign,
is_nan/is_inf/is_finite, env_has, duration_str, rand_int,
rand_float, choice, and shuffle -- and parse_date now matches
native on a date alone, single digits, a T separator, and
month-day validation (it previously required a full timestamp
and accepted February 31). Corpus cases
116-lambda-captures.gw and 117-builtin-scalars.gw cover the
above; random results are asserted through invariants.
Bounded measurement on the lane: the two new cases and 19
related closure/builtin emit cases match `gw run` byte for
byte through emit + cc, and `sh selfhost/bootstrap.sh` passes
with the emitter fixed point intact (stage1.c == stage2.c ==
stage3.c, 3,223,762 bytes). The full emit corpus and the seed
were not rerun or refreshed on this lane.

Lambda optional-return corpus (lane gw1100-lambdaopt commit
059513f on the 1.9.8 tree, integrated for 2.0.0): its only
code change -- excluding function types from the boxed
optional predicate so fn() -> int? is not read as an
optional function -- already landed with the emitreject
lane above (the same is_fn_type guard in
is_boxed_optional_type), so that part is not applied
twice. The non-duplicate remainder is its broader corpus,
renumbered past the cases that took its numbers in 1.9.9
and this integration: emit case 114 becomes
118-lambda-optional-return (stored, annotated, immediate,
argument, returned, captured, container, record, tuple,
generic, channel, and spawn positions, plus str/bool/
float/array/record/enum optional returns), Wasm superset
case 75 becomes 79-lambda-optional-return, and the checker
ok-case lambda-optional-return-ok joins ok-cases. On the
lane, check-emit (154 positive, 42 negative), check.sh
(parser 167, checker 482, fixed point 3,173,865 bytes),
and check-wasm (15 positive, 60 superset) passed; the
merged-tree figures belong to the 2.0.0 release section.

Measured 2027-01-01 on the 1.9.7 tree (the 1.9.6 release
0722e77 plus checker unknown-return lane 0c410e2
cherry-picked as 6099dab, resolving its duplicate
check_recursive_returns against the 1.9.6 checker-parity
copy -- the lane implementation, with the synthetic
main and imported-module order, replaces it -- and
renaming its two cases that collided with 1.9.6 names so
both variants stay, and the integration commit
e41e320): the release suites pass on the merged tree,
run one at a time. cargo check passes and cargo test
passes 161 tests; the release gw and the seed-built gwc
both report 1.9.7. sh selfhost/check.sh passes (lexer,
parser 167 files byte-identical to gw ast, checker 478
cases, emit corpus 152 positive and 42 negative,
emitter fixed point 3,158,858 bytes); its first run
failed on the duplicate check_recursive_returns above,
fixed before the rerun. sh selfhost/check-wasm.sh
passes (14 positive cases match gw wasm byte for byte,
59 superset cases match gw run, 2 host-throw cases
caught in-module, 1 std stub case, 6 host
exit/assert/int/float cases, 1 https stub case, 1
record-callback host case, 3 atexit host cases, 2
negative cases rejected clearly). sh
selfhost/check-driver.sh passes (29 cases).
GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh
measures all 49 examples: emitter pass=49 reject=0
wrong=0 skip=0, checker agree=49 disagree=0. sh
selfhost/check-gwc.sh reaches the unified gwc fixed
point (6,586,519 bytes). sh selfhost/check-tools.sh
passes (fmt/pkg/bindgen corpora, LSP diagnostics
313/313); its LSP document count is now taken from the
cases corpus itself instead of the hard-coded 235,
which was already stale. The seed was refreshed once
from the merged tree through the Rust stage-0 route;
its provenance commit is e41e320, seed C is 6,586,519
bytes, 1,028,047 gzipped, and the candidate re-emits
itself byte-identically. make seed builds the embedded
gwc (5,172,449 bytes, reports 1.9.7) and sh
selfhost/check-payload.sh ./gwc passes. make seed-check,
sh selfhost/check-seed-xplat.sh, and make
seed-no-cc-check all pass. Suites not rerun for this
release keep their earlier measurements below.

Measured 2027-01-01 on the 1.9.6 tree (the 1.9.5 release
2a9f409 plus checker parity 07b5b0f and a7017d0, Wasm
extern callbacks 80aaa89 and record callbacks 273ca84,
and parser chains 7ae031e cherry-picked, the wat-run
atexit stack fix 69062c6, and the integration commit
5638594): the release suites pass on the merged tree, run
one at a time. cargo test passes 161 tests; the release
gw and the seed-built gwc both report 1.9.6. sh
selfhost/check.sh passes (lexer, parser 167 files
byte-identical to gw ast, checker 466 cases, emit corpus
152 positive and 42 negative, emitter fixed point
3,158,858 bytes). sh selfhost/check-wasm.sh passes (14
positive cases match gw wasm byte for byte, 59 superset
cases match gw run, 2 host-throw cases caught in-module,
1 std stub case, 6 host exit/assert/int/float cases, 1
https stub case, 1 record-callback host case, 3 atexit
host cases, 2 negative cases rejected clearly); the
extern-callback lane predated the 1.9.5 native reentrant
FFI change, so wat-run now keeps distinct atexit handlers
on a last-registered-first stack (and per-call
qsort/bsearch comparators), matching gw run on case 73
and the atexit host cases. sh selfhost/check-driver.sh
passes (29 cases). GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh measures all 49 examples:
emitter pass=49 reject=0 wrong=0 skip=0, checker
agree=49 disagree=0. sh selfhost/check-gwc.sh reaches
the unified gwc fixed point (6,556,799 bytes). The seed
was refreshed once from the merged tree through the Rust
stage-0 route; its provenance commit is 5638594, seed C
is 6,556,799 bytes, 1,025,286 gzipped, and the candidate
re-emits itself byte-identically. make seed builds the
embedded gwc (5,172,337 bytes, reports 1.9.6) and sh
selfhost/check-payload.sh ./gwc passes. make seed-check
and sh selfhost/check-seed-xplat.sh pass. make
seed-no-cc-check first failed: the TinyCC-built,
unoptimized gwc-seed exceeded the 120 s
GW_DRIVER_TIMEOUT_MS checking gwc.gw (E_CLI timeout);
seed-build.sh now aligns that inner budget with
GW_SEED_TIMEOUT_S unless set explicitly, and the rerun
passes. Suites not rerun for this release keep their
earlier measurements below.

Measured 2027-01-01 on the 1.9.5 tree (the 1.9.4 release
caaaca0 plus runtime 49d26ce and payload 0eb5dcc
cherry-picked, the integration commit fcd718f, and the
driver -w fix f03109b): the release suites pass on the
merged tree, run one at a time. cargo check passes and
cargo test passes 158 tests; the release gw and the
seed-built gwc both report 1.9.5. sh selfhost/check.sh
passes (lexer, parser, checker, emit corpus, emitter
fixed point 2,884,102 bytes). sh selfhost/check-wasm.sh
passes (14 positive cases match gw wasm byte for byte, 57
superset cases match gw run, 2 host-throw cases caught
in-module, 1 std stub case, 6 host exit/assert/int/float
cases, 1 https stub case, 2 negative cases rejected
clearly). It first failed on the extern-record and
NUL-string superset cases: on a cache-miss compile, cc
builtin-mismatch warnings for the extern redeclarations
leaked into gw run stderr and broke the byte comparison;
the driver now passes -w to cc like gwc.gw, verified
silent with GW_NO_CACHE=1, and the suite then passes.
sh selfhost/check-driver.sh passes (29 cases).
GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh
measures all 49 examples: emitter pass=49 reject=0
wrong=0 skip=0, checker agree=49 disagree=0.
sh selfhost/check-gwc.sh reaches the unified gwc fixed
point. The seed was refreshed once from the merged tree
through the Rust stage-0 route; its provenance commit is
f03109b, seed C is 6,077,941 bytes, 944,386 gzipped, and
the candidate re-emits itself byte-identically.
make seed-check, sh selfhost/check-seed-xplat.sh, and
make seed-no-cc-check all pass. The default make seed
now embeds the TinyCC/musl payload on Linux x86-64: the
embedded gwc is 5,096,137 bytes, reports 1.9.5, and
sh selfhost/check-payload.sh ./gwc passes (embedded,
companion, corrupt-archive and tampered-cache fallbacks,
manifest refusal, opt-outs, deterministic re-embed).
Suites not rerun for this release keep their earlier
measurements below.

Lane gw196-parser record (2027-01-01, base `caaaca0`, the
1.9.4 release; lane commit only, not merged, not released,
seed not refreshed): the parser expression-height limit
(128) is removed in both parsers, so long flat chains --
binary operators, concatenation, calls, index, slice,
field, method, pipe, and right-associative `??` -- parse,
check, and emit with memory linear in the chain instead of
rejecting past about 120 terms. The checker (including the
race walk), C emitter, and Wasm backend walk a chain spine
iteratively in both the Rust authority and the `.gw`
implementation, staging each level once; short chains keep
the exact recursive path and diagnostics, and a type error
deep in a chain still reports at its own operator. True
nesting (parentheses, nested call arguments, blocks, types,
unary prefixes, ternary branches, nested literals) still
rejects at depth 48 with `too much nesting` in both. The
AST dump of a chain still indents one level per link, so
its output grows quadratically by format definition; the
walk itself is iterative. Measured under hard caps
(`ulimit -s 8192`, Rust `ulimit -v 1048576`, `.gw` binaries
`ulimit -v 8388608`, timeout 120): a 20000-term binary
chain checks in 0.71s/23 MB (Rust) and 2.36s/112 MB
(checker.gw), emits C in 1.55s/28 MB and 3.51s/249 MB,
and emits Wasm in 0.60s/16 MB and 4.82s/385 MB; a
20000-term string concatenation is similar. 5000-link
method, slice, pipe, `??`, `&&`/`||`, and 5000-part
template chains also pass check/emit/Wasm in both.
`cargo test` passes 161 tests, `sh selfhost/check.sh`
passes (long-chain AST and checker parity cases added),
and `sh selfhost/check-wasm.sh` passes (14 positive, 57
superset, 2 host-throw, 1 std stub, 6 host
exit/assert/int/float, 1 https stub, 2 negative). The
seed-built `gwc` keeps the old height limit until the
seed is refreshed at integration.

Checker unknown-return lane (based on 1.9.5 `2a9f409`):
the two unknown-typed value sources that let a field or
method access slip through unchecked are closed. A
recursive function without a return annotation is now
E208 before any body is checked, with the Rust
call_order cycle grouping and report order (mutual
recursion, record methods linked by name, lifted
lambdas, the synthetic main, and imported modules in
first-encounter order), and an unannotated lambda gets
its return type inferred at its reference site, so its
call result is concrete (void included: a field or
method on a void value is E212 at the value, like
Rust). Ten reject cases and two ok cases cover these in
`cases/` and `ok-cases/`. A 351-probe differential sweep
over field/method/optional access on unknown-typed
values (generic, recursive, lambda, void, spawn,
channel, and import shapes) found no remaining
field/method-on-unknown verdict or diagnostic
differences; the differences left in that sweep are
pre-existing and outside this lane (spawn of a stored
closure, the select_recv error code, a `some(...)`
match pattern, and an annotated optional lambda
returning a ternary with `none`). `sh selfhost/check.sh`
passes on the lane (parser 166 files byte-identical to
`gw ast`, checker 433 cases agree with `gw check`, emit
corpus and emitter fixed point as in 1.9.5).
`sh selfhost/check-tools.sh` stops at its hard-coded
LSP document count (235, already stale against the 264
cases at the base; 274 with this lane) before the LSP
diagnostic comparison runs.

Measured 2027-01-01 on the 1.9.4 tree (the 1.9.3 release
5322cc7 plus two lanes cherry-picked clean: gw195-docs
7066db6 as 35f7b98 and gw195-wasm2 674b072 as dbae31b,
plus the integration commit 4517349): the release suites
pass on the merged tree, run one at a time. make test
passes 158 tests and the release gw reports 1.9.4.
sh selfhost/check.sh passes (lexer, parser, checker, emit
corpus, emitter fixed point). sh selfhost/check-wasm.sh
passes (14 positive cases match gw wasm byte for byte, 57
superset cases match gw run, up from 52 with the new
NUL-string, extern-record, and nested/bare Json cases,
2 host-throw cases caught in-module, 1 std stub case,
6 host exit/assert/int/float cases, 1 https stub case,
2 negative cases rejected clearly: the extern-callback
rejects replacing the retired NUL-string and extern-record
rejects). sh selfhost/check-driver.sh passes (29 cases).
GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh
measures all 49 examples: emitter pass=49 reject=0
wrong=0 skip=0, checker agree=49 disagree=0.
sh selfhost/check-gwc.sh reaches the unified gwc fixed
point. The seed was refreshed once from the merged tree
through the Rust stage-0 route; its provenance commit is
the integration commit 4517349, seed C is 6,045,239
bytes, 937,777 gzipped, and the candidate re-emits itself
byte-identically. make seed-check, sh
selfhost/check-seed-xplat.sh, and make seed-no-cc-check
all pass. Suites not rerun for this release keep their
earlier measurements below.

Lane gw195-payload2 (on the 1.9.3 tree, no `.gw` or seed
change): the plain seed build now embeds the TinyCC/musl
payload by default on Linux x86-64, so `make seed` /
`seed-build.sh ./gwc` produce the single-file gwc that
needs no companion `gwc-payload/` and no system cc at use
time; `--payload` forces the embed, `--no-payload` (or
`make seed-plain`) forces the plain gwc, and off Linux
x86-64, with `GW_NO_PAYLOAD` set, or with a payload build
tool missing, the default build names the reason and
produces the plain gwc. The verified mechanism is
unchanged -- appended gzip/ustar archive, footer SHA-256,
pure-.gw inflate, atomic cache extraction, and
`MANIFEST.sha256` re-verified on extraction and every
cache reuse; linking libtcc in instead still needs
headers/crt/archives as pathnames and would break the
cc-only seed build. Measured on the lab VPS under load:
plain gwc 2,419,472 bytes, embedded 5,062,740 bytes
(payload gzip 2,643,204 bytes, tar 5,457,920 bytes,
extracted cache 5.8 MB, 245 manifest files); `--version`
median 4.6 ms plain vs 5.4 ms embedded and `check`
fixture 19.2 ms vs 14.0 ms (no startup penalty outside
noise; the archive is not read until build/run), and
embedded `run fixture.gw` median 4,297 ms with a cold
extraction cache vs 4,066 ms warm, both dominated by
emit + manifest verification + TinyCC, not extraction.
Verified: default `make seed` (embedded, lone-copy proof
inside seed-build), `check-payload.sh ./gwc` (embedded,
companion, corrupt-archive and tampered-cache fallbacks,
manifest refusal, opt-outs, deterministic re-embed),
`check-driver.sh` (29 cases), and `--no-payload`
producing a plain gwc byte-identical to the stripped
embedded one. Residuals: the payload is still extracted
to a verified cache (not in-process libtcc), still Linux
x86-64 only, and a default build elsewhere is still the
plain gwc needing a companion or a system cc.

Measured 2027-01-01 on the 1.9.3 tree (the 1.9.2 release
`3aedbac` plus six queued lanes based on the 1.9.1 release
`6cd69c9`: gw194-seedci `182a20e` merged clean as
`db6a7d5`; gw194-diag `0623688` merged clean as `2216551`;
gw194-cmp `129949c` merged as `a240e5b`, keeping the 1.9.2
shift/equality chain groups while dropping comparison
flattening per the lane, its emit case renumbered 105 to
110; gw194-rtrace `6b9f000` merged as `18f34d3`, combining
the lane gw_future_join claim with the 1.9.2 failed/error
rethrow on every await variant, the gc stats lock
unconditional, the gc runtime taken from the lane, and its
emit cases renumbered 105/106 to 111/112; gw194-wasmgen
`e1bcc06` merged as `2254836` with the check-wasm superset
unioned and its wasm case renumbered 57 to 62; and
gw194-wasmstd `2bb2ebc` merged as `6220d06` with its wasm
cases renumbered 57-60 to 63-66, the superset unioned with
57-62, the duplicate wasm_std_source_https dropped from
wasm/std-extra.gw in favour of the wasm/std-inline.gw
https_request stub copy, and float-parse plus prelude
injection both kept; plus one integration fix retiring the
wasm reject cases for json_stringify and std:db, which the
wasmstd lane now implements, replaced by NUL-string and
extern-record reject cases): the related suites pass on
the merged tree, run one at a time. `cargo test --jobs 1`
passes 158 tests and the release `gw` reports 1.9.3.
`sh selfhost/check.sh` passes (lexer ok; parser 165 files
byte-identical to `gw ast`, 5 broken files rejected the
same; checker parse diagnostics and parser residuals
match; checker 421 cases agree; emit corpus 151 positive
cases match `gw run` exactly, 42 negative cases rejected
clearly; emitter fixed point stage2.c == stage3.c at
2,851,864 bytes, stage1.c matching as well), and
`sh selfhost/check-emit.sh` passes the same corpus
standalone. `sh selfhost/check-wasm.sh` passes (14
positive cases match `gw wasm` byte for byte, 52 superset
cases match `gw run`, 2 host-throw cases caught in-module,
1 std stub case, 6 host exit/assert/int/float cases match
`gw run` exit codes, 1 https stub case, 2 negative cases
rejected clearly). `sh selfhost/check-driver.sh` passes
(29 cases). `GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh` measures all 49 examples:
emitter pass=49 reject=0 wrong=0 skip=0, checker
agree=49 disagree=0 (at the default 10s step timeout five
reference runs timed out under load and measured wrong;
the 30s rerun is clean). `sh selfhost/check-gwc.sh`
reaches the unified gwc fixed point (compiler A from
5,997,168 bytes of C; B checks, builds, and runs without
Rust). The seed was refreshed once from the merged tree
through the Rust stage-0 route; its provenance commit is
the integration commit `952f6c2`, seed C is 5,997,168
bytes, 930,443 gzipped, and the candidate re-emits itself
byte-identically. Suites not rerun for this release keep
their earlier measurements below.

Measured 2026-12-31 on the 1.9.2 tree (the 1.9.1 release
`6cd69c9` plus four queued lanes: gw193-async `6ce2014`
merged as `d318208` with its PARITY record unioned and its
emit case renumbered 108, since 101 is the generic-record
alias case; gw193-wasm `4d5be17` merged clean as `7e640de`;
gw193-std `ae55a67` merged as `ea1ce75`, unioning the
emit/gwc imports and the std dispatch, keeping the list
form of is_builtin_name plus write_file_atomic, dropping
the duplicate std_source_https copy from
emit/std-db-task-ai.gw in favour of the identical
emit/std-extra.gw copy, and taking the identical
stmt-c-header-https add/add as one file, its emit cases
105-107 keeping their numbers; and gw193-depth `801b0f7`
merged as `ab6bff4` with its emit case renumbered 109,
since 102 is the fn-container-address case, the C emitter
generic type depth raised to the checker parity 48 under
the registry byte bounds and the Wasm depth staying 20):
the related suites pass on the merged tree, run one at a
time. `cargo test --jobs 1` passes 158 tests and the
release `gw` reports 1.9.2. `sh selfhost/check.sh`
passes (lexer ok; parser 160 files byte-identical to
`gw ast`, 5 broken files rejected the same; checker
parse diagnostics and parser residuals match; checker
412 cases agree; emit corpus 148 positive cases match
`gw run` exactly, 39 negative cases rejected clearly;
emitter fixed point stage2.c == stage3.c at 2,831,792
bytes, stage1.c matching as well), and
`sh selfhost/check-emit.sh` passes the same corpus
standalone. `sh selfhost/check-wasm.sh` passes (14
positive cases match `gw wasm` byte for byte, 47
superset cases match `gw run`, 2 host-throw cases caught
in-module, 6 host exit/assert/int/float cases match
`gw run` exit codes, 1 https stub case, 2 negative cases
rejected clearly). `sh selfhost/check-driver.sh` passes
(29 cases). `GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh` measures all 49 examples:
emitter pass=49 reject=0 wrong=0 skip=0, checker
agree=49 disagree=0. `sh selfhost/check-gwc.sh` reaches
the unified gwc fixed point (compiler A from 5,863,662
bytes of C; B checks, builds, and runs without Rust).
The seed was refreshed once from the merged tree through
the Rust stage-0 route, since the previous gwc candidate
was not a fixed point against the new emitter; its
provenance commit is the depth merge `ab6bff4`, seed C
is 5,863,662 bytes, 907,793 gzipped, and the candidate
re-emits itself byte-identically, and `make seed-check`
passes (fixed point, self-build, and fixture verified,
no Rust invoked). Suites not
rerun for this release keep their earlier measurements
below.

Measured 2026-12-31 on the 1.9.1 tree (the 1.9.0 release
`97cf38e` plus five queued lanes: gw190-emit `ef11780`
merged as `cc6af33` with its emit cases renumbered
101-103 and the heap-pointer optional-generic handling
superseding the by-value GwOptRec form, gw190-payload
`d1045be` merged clean as `702fc2a`, gw191-seed
`b707ff6` merged clean as `c030fd4`, gw191-examples
`e8958d8` merged as `5778fd1` with its PARITY record
unioned and its emit case renumbered 104, and
gw192-expansion `2b1c17b` merged as `80733a4` with
the two expanding-generic guards unified at the stricter
E216 limits (emit type depth 20, registry key 1024
bytes, instantiation count 128, registry 16384 bytes, one
shared message), plus two integration fixes: `52c125e`
the generic-record alias case sends a fresh box through
channel/spawn, since E233 forbids using a sent alias, and
`c630bbe` payload runtime pruning survives the https
dlsym loader, refusing only when a string literal names
a runtime function): the related suites pass on the
merged tree, run one at a time. `cargo test` passes 158
tests. `sh selfhost/check.sh` passes (lexer ok; parser
157 files byte-identical to `gw ast`, 5 broken files
rejected the same; checker parse diagnostics and parser
residuals match; checker 412 cases agree; emit corpus
143 positive cases match `gw run` exactly, 39 negative
cases rejected clearly; emitter fixed point stage2.c ==
stage3.c at 2,811,118 bytes, stage1.c matching as well),
and `sh selfhost/check-emit.sh` passes the same corpus
standalone. `sh selfhost/check-driver.sh` passes (29
cases). `GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh` measures all 49 examples:
emitter pass=49 reject=0 wrong=0 skip=0, checker
agree=49 disagree=0. `sh selfhost/check-gwc.sh`
reaches the unified gwc fixed point (B checks, builds,
and runs without Rust). `sh selfhost/check-payload.sh
./gwc` passes on the seed-built gwc: one embedded file
alone builds and runs with no system cc, the fixture
payload build is 52,708 bytes pruned and 36,612 bytes
stripped on --release, and the companion/named/cc
fallbacks and static musl results behave as documented.
The seed was refreshed from the merged tree, so its
provenance commit is the integration fix `c630bbe`;
seed C is 5,787,544 bytes, 894,586 gzipped, the
candidate re-emits itself byte-identically, `make
seed-check` passes (fixed point, self-build, and
fixture verified, no Rust invoked), and `make
seed-no-cc-check` passes (the payload TinyCC compiles
the seed and the result self-builds through the payload
with no cc, gzip, tar, make, or Rust on PATH). Suites
not rerun for this release keep their earlier
measurements below.

Lane gw193-async, based on the 1.9.0 release `97cf38e`:
the emitted-C exception state (frame stack and payload) was
shared globals, so a throw in an async/spawn worker longjmped
into whichever try frame another thread had pushed and ran
that catch on the worker stack (emit case 91 stack-smashing
about 3 runs in 30). The state is now per thread in a
pthread-key slot, every thread wrapper catches in its own
frame and caches the failure message on the future, and await
rethrows it on every await, like native; GC block-list
insertion is mutex-guarded once workers run and the OOM
collection fallback stays off then. New emit case
108-async-throw-await pins async/spawn/void throws, double
await, and wait/ready on a failed future. Measured on the
lane: case 91 and case 108 emitted binaries 30/30 capped
runs each matching `gw run`, and the async/spawn/throw/
exception/GC chunk of the emit corpus 25/25 matching
`gw run` exactly. Full check-emit was not rerun on the lane
and the seed was not refreshed, so the checked-in seed still
emits the old shared-global form until the release refresh.

Measured 2026-12-31 on the 1.9.0 tree (the 1.8.9 release
`161776e` plus four lanes based on 1.8.7 `0c1c7ba`:
gw190-parser `a93252d` merged clean as `4a0cfb8`,
gw190-checker `0f5f72f` merged as `8a78960` with its
PARITY record unioned beside the 1.8.8/1.8.9 records,
gw191-strict `07745dd` merged clean as `0904b3d`, and
gw191-race `5e2d4ce` merged as `b34a123` with the
field/index alias-ownership and channel closure-store
rules unioned at the shared assignment site in both
checkers, plus an integration fix `e9dce4e`: closure
literals carry no race identity of their own and handlers
nested in a literal container sent through a channel are
spawned handlers, so a capture-free closure received in a
tuple can be called while a capturing one still keeps its
captures live): the related suites pass on the merged
tree, run one at a time. `cargo test` passes 157 tests.
`sh selfhost/check.sh` passes (lexer ok; parser 155 files
byte-identical to `gw ast`, 5 broken files rejected the
same; checker parse diagnostics match `gw check` exactly;
parser residuals match; checker 411 cases agree; emit
corpus 139 positive cases match `gw run` exactly, 35
negative cases rejected clearly; emitter fixed point
stage2.c == stage3.c at 2,811,906 bytes, stage1.c
matching as well). `sh selfhost/check-driver.sh` passes
(29 cases, `--strict-effects` on build/run/test/eval
included). `sh selfhost/check-gwc.sh` passes (unified
gwc fixed point at 5,789,538 bytes; B checks, builds, and
runs without Rust). The seed was refreshed once from the
merged tree, so its provenance commit is the integration
fix `e9dce4e`; seed C is 5,789,538 bytes, 890,553
gzipped, the candidate re-emits itself byte-identically,
and `make seed-check` passes (fixed point, self-build,
and fixture verified, no Rust invoked). Suites not rerun
for this release keep their earlier measurements below.

Measured 2026-12-31 on the 1.8.9 tree (the 1.8.8 release
`8311e1a` plus lane gw189-gwc `8dc85bb`, based on `ea29320`,
merged as `4f00cf6` with its PARITY record unioned beside
the gw189-wasm record, plus lane gw190-wasm `b52b341`,
based on `39f8994`, merged clean as `bfdf8dd`, plus an
integration fix `9686ffe`: forward typedefs completed
without C11 typedef redefinition, a weak `__data_start`
so GC-using programs link under musl aarch64, and silent
zig cc target builds): the related suites pass on the
merged tree, run one at a time. `cargo test` passes 157
tests. `sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 42 superset cases match `gw run`,
2 host-throw cases caught in-module, 4 host
exit/assert/int cases match `gw run` exit codes and
stderr, 2 rejected clearly; `int(str)` conversion and
native `ptr`/closure print forms included).
`sh selfhost/check-driver.sh` passes (28 cases, bindgen
and pkg publish included) and
`sh selfhost/check-tools.sh` passes (fmt/pkg/bindgen
corpora, LSP diagnostics 235/235).
`sh selfhost/check-gwc.sh` passes (unified gwc fixed
point at 5,648,628 bytes; B checks, builds, and runs
without Rust). The seed was refreshed once from the
merged tree, so its provenance commit is the integration
fix `9686ffe`; seed C is 5,648,628 bytes, 869,524
gzipped, and the candidate re-emits itself
byte-identically. Suites not rerun for this release keep
their earlier measurements below.

Measured 2026-12-31 on the 1.8.8 tree (the 1.8.7 release
`0c1c7ba` plus lane gw188-emit `be2bd12`, based on the
1.8.5 tree, merged as `299fedc` with its emit cases
renumbered 93-100 and its depth helpers superseding the
1.8.6 GwStr additions, plus lane gw189-wasm `39f8994`,
based on `ea29320`, merged clean as `2cf0a34`): the
related suites pass in parallel on the merged tree.
`cargo test` passes 157 tests.
`sh selfhost/check-emit.sh` passes (139 positive cases
match `gw run` exactly, 35 negative cases rejected
clearly; generic records in containers and recursive
generic records included). `sh selfhost/check-wasm.sh`
passes (14 cases match `gw wasm` byte for byte, 41
superset cases match `gw run`, 2 host-throw cases caught
in-module, 2 host exit/assert cases match `gw run` exit
codes, 2 rejected clearly; fd_poll host imports,
non-eager async on the second thread, and the exact
R011 assert line included). `sh selfhost/check-gwc.sh`
passes (unified gwc fixed point; B checks, builds, and
runs without Rust). The seed was refreshed once from the
merged tree, so its provenance commit is the merge commit
`2cf0a34`; seed C is 5,196,530 bytes, 820,218 gzipped,
and the candidate re-emits itself byte-identically.
Suites not rerun for this release keep their earlier
measurements below.

Checker unknown-builtin lane (based on 1.8.7 `0c1c7ba`):
every Rust builtin name is in the self-hosted table or
special-cased (spawn/channel/select_recv/append/unwrap_or),
and a 3,705-probe differential sweep over builtin arity and
argument shapes found no verdict differences. The holes
closed were unknown-typed paths around the table:
comprehension/reduce sources are now checked as array-or-map
with map keys bound as `str`, `Future.await()` and `?.` on a
non-optional Channel/Future are rejected like Rust,
`assert_eq`/`format` reject void values, `if let`/`if ok`
reject non-optional/non-result sources, and the std:http /
std:ws scheduler functions and records
(http_sched_*/ws_sched_*/HttpSchedConn/WsSchedConn) joined
the std signature table. Ten reject cases and four ok cases
cover these in `cases/` and `ok-cases/`.

Measured 2026-12-31 on the 1.8.7 tree (the 1.8.6 release
`662aa61` plus lane gw188-parser `9881df1`, based on the
1.8.5 tree, merged clean as `ea29320`): the related suites
pass in parallel on the merged tree. `cargo test` passes
157 tests. `sh selfhost/check.sh` passes (lexer ok; parser
152 files byte-identical to `gw ast`, 5 broken files
rejected the same; checker parse diagnostics match
`gw check` exactly; checker 381 cases agree; emit corpus
and emitter fixed point as in 1.8.6 below).
`sh selfhost/check-driver.sh` passes (26 cases) and
`sh selfhost/check-tools.sh` passes (fmt/pkg corpora, LSP
diagnostics 235/235). The seed was refreshed once from the
merged tree, so its provenance commit is the merge commit
`ea29320`; seed C is 5,031,632 bytes, 799,347 gzipped, and
the candidate re-emits itself byte-identically. Suites not
rerun for this small release keep their 1.8.6 measurement
below.

Measured 2026-12-31 on the merged 1.8.6 tree (the 1.8.5
release `36fd26e` plus eight lanes based on 1.8.3 `f015150`:
gw186-p1 data-race E233, gw186-p3 scheduler reactor,
gw187-checker, gw187-emit, gw187-wasm thread, gw187-payload,
gw187-seed xplat, gw187-speed; integration fixes unioned the
alias/strict checker with the loop-frame and pure-effects
rules, adapted the race check to the snapshot environment
(no globals map), renumbered colliding emit cases 89-92 and
wasm cases 50-53, retired the wasm reject assert/exit cases
(now supported), and aligned a few diagnostic positions and
the pure-plus-effects reading between the Rust and
self-hosted checkers; the seed was refreshed once from the
merged tree, so its provenance commit is the merge parent
`38cf317`): all suites pass in parallel in separate clones.
`cargo test` passes 157 tests. `sh selfhost/check.sh`
passes (lexer ok; parser 152 files byte-identical to
`gw ast`, 5 broken files rejected the same; checker 381
cases agree with `gw check`; emit corpus 131 positive
cases match `gw run` byte for byte, 33 negative cases
rejected clearly; emitter fixed point stage2.c ==
stage3.c at 2,668,213 bytes, stage1.c matching as well,
stage-3 probes 4/4). `sh selfhost/check-wasm.sh` passes
(14 cases match `gw wasm` byte for byte, 39 superset
cases match `gw run`, 2 host-throw cases caught in-module,
2 host exit/assert cases match `gw run` exit codes, 2
rejected clearly). `sh selfhost/check-tools.sh` passes
(fmt/pkg corpora, LSP diagnostics 235/235).
`sh selfhost/check-driver.sh` passes (26 cases).
`sh selfhost/check-gwc.sh` reaches the unified fixed
point (5,023,331 bytes). `sh selfhost/check-native.sh`
passes (bootstrap without Rust, release, cache, runtime
marker). `sh selfhost/check-seed-xplat.sh` passes (Linux
branch compiled and ran natively; the macOS/Windows
branches are compiled and run against stub APIs, not on
real runners). `sh selfhost/check-payload.sh` passes on a
seed-built gwc: one embedded gwc file alone builds and
runs with no system cc, the payload cache is verified
against its MANIFEST.sha256 on every use, and the
companion/named/cc fallbacks and static musl results
behave as documented. `make seed-check` passes (seed C
5,023,132 bytes, 797,767 gzipped, fixed point,
self-build, fixture verified, no Rust invoked).
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=44 reject=0 wrong=0 skip=5 of 44
measured examples and checker agree=49 disagree=0.
Spawn/async data races are rejected at compile time
(E233) by both checkers, std:http/std:ws serve on the
M:N cooperative scheduler reactor, Wasm spawn runs on a
second host thread over shared memory (a serve+client
pair in one program runs), and throw/catch carries boxed
payloads of any supported type. Still a subset, not
100% self-hosting: the Rust `gw` remains the stage-0
bootstrap and the release/CI binary source (the seed
path is proven on Linux x86-64 only; macOS/Windows seed
branches are guarded and stub-tested, not runner-proven,
and Windows is frontend-only); Wasm async calls still
run eagerly on the calling thread and its assert message
omits the native file:line R011 prefix; the embedded
payload is an appended archive extracted to a verified
cache, not a compiler linked into gwc, a plain gwc still
needs a companion payload or a system cc, and payload
builds get no optimization, section garbage collection,
or stripping. The lane records that fed earlier merges
follow.

Lane gw193-wasm record (2026-12-31, base `97cf38e`, the
1.9.0 release; seed kept, refreshed once at release): the
Wasm leftovers close. `float(str)` runs the merged exact
parser in `wasm/float-parse.gw` (strtod grammar: decimal
and hex floats, `inf`/`infinity`/`nan`, an optional sign,
no whitespace or trailing junk; 1200 significant digits
plus a sticky bit into a base-1e9 big integer, 61 mantissa
bits extracted by doubling, round-to-nearest ties-to-even
with subnormals; invalid input and overflow abort
uncatchably with the exact native `file:line:column`
`R008` line through `env.assert_fail`, host cases
float-invalid/float-range), and `parse_float_try` is the
native recoverable form (case 57). A `Future`/`Channel`
prints as the native bare word `record` at the top level
and in a container slot, an optional/result payload, a
record field, an `assert_eq` line, and a thrown message
(case 58). `std:time`, `std:uuid`, `std:base32`, and
`std:jsonpath` are inlined from the native sources
(`wasm/std-extra.gw`; jsonpath over the `Json` record and
parser it carries, with the native input/depth/node/string
limits, strict UTF-8, and duplicate-key overwrite; cases
59-60), and `std:https` keeps the native validation
exactly and then returns a clear err, since the Wasm host
has no TLS service (case 61 validation, host https-stub
for a validated request). Still rejected clearly:
`std:db` and the text-level JSON builtins such as
`json_stringify` (the reject corpus), the remaining
non-inlined std: modules, and everything else outside
the subset. Measured on the lane:
`sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 47 superset cases match `gw run`,
2 host-throw cases caught in-module, 6 host
exit/assert/int/float cases match `gw run` exit codes and
stderr, 1 https stub case, 2 rejected clearly), and
`gw check` passes on `selfhost/wasm.gw` and
`selfhost/gwc.gw`.

Lane gw190-wasm record (2026-12-31, base `39f8994`, the
gw189-wasm lane; merged and released in 1.8.9, seed
refreshed once at release): the last two Wasm reject cases close.
`int(str)` is the native `gc_parse_int` exactly: an
optional `-` then one or more digits and nothing else (no
whitespace, no `+`, no trailing junk; empty and a bare `-`
are invalid), accumulated negatively so
`-9223372036854775808` parses and `9223372036854775808`
overflows. Invalid input and overflow abort uncatchably
(a surrounding try does not catch them, as natively) with
the exact native line, entry file, line, and code-point
column plus `R008 invalid integer`/`R001 integer
overflow`, through `env.assert_fail`, the location prefix
stamped into the call node at load time like an assert's
(host cases int-invalid/int-overflow). A `ptr` prints in
the native forms: `ptr:0`/`ptr:0x..` (lowercase hex, no
leading zeros) at the top level (print, `str`, template)
and its signed decimal address in a container slot, an
optional/result payload, an `assert_eq` failure line, and
a thrown value's message; a closure is `<fn>` at the top
level and its decimal address in those slot forms, which
also aligns the `assert_eq`/throw formatting of enums
(ordinal) and optionals (`[41]`) with the native slot form
(case 56, deterministic ptrs only, so it matches `gw run`
byte for byte; an allocated ptr or a container of closures
prints its linear-memory offset in the same decimal form,
which cannot match a native address, and `ptr_from_int(-1)`
reads `ptr:0xffffffff` for the 32-bit address where native
reads sixteen f digits, the same truncation `ptr_to_int`
already had). Measured on the lane:
`sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 42 superset cases match `gw run`,
2 host-throw cases caught in-module, 4 host
exit/assert/int cases match `gw run` exit codes and stderr,
2 rejected clearly: `float(str)` conversion and printing a
Future). Still open: everything the 1.8.6 measurement above
lists besides the Wasm lines the gw189/gw190 lanes close,
and the seed/payload refresh for these sources.

Lane gw189-wasm record (2026-12-31, base `ea29320`, the
merged 1.8.6 tree; merged and released in 1.8.8,
seed refreshed once at release): the last three Wasm gaps close. `fd_poll` and
`fd_poll_write` cross as `env.fd_poll`/`env.fd_poll_write`
host imports over the wat-run tcp daemon with the native
per-fd flags (1 ready, 0 not ready, -1 unknown, closed, or
out of range, a huge fd never truncating, duplicates
answered per entry, an empty or all-invalid list sleeping
out its timeout; case 54, including a lambda call).
Async fn calls are non-eager as natively: arguments are
evaluated on the calling thread and parked in a slot
object, the body runs on the second host thread through
the same `gw_spawn_run` dispatcher (direct, generic, and
method/dispatch entries), the Future comes back pending
so `ready()`/`wait(0)` answer false while the body runs,
and a throw is captured for `await` to rethrow (case 55;
async generic templates, refused before by a name-part
miss, instantiate now). `assert`/`assert_eq` print the
exact native line -- entry file, line, code-point column,
`R011` prefix, an empty message printing no colon or
parentheses, and the `assert_eq` note argument supported
-- stamped into the call node at load time before files
merge (host assert-fail stderr now matches `gw run` byte
for byte; case 53). Measured on the lane:
`sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 41 superset cases match
`gw run`, 2 host-throw cases caught in-module, 2 host
exit/assert cases match `gw run` exit codes, 2 rejected
clearly: `int(str)` conversion and printing a `ptr`).
Still open: everything the 1.8.6 measurement above lists
besides the Wasm async/assert lines, and the seed/payload
refresh for these sources.

Lane gw189-gwc record (2026-12-31, base `ea29320`, the
merged 1.8.6 tree plus the gw188 parser lane; merged and
released in 1.8.9, seed refreshed once at release): gwc gains the two
Rust commands it still lacked. `gwc bindgen` mirrors
src/wit.rs whole: WIT to .gw stubs (records, enums,
flags, payload variants, resources with constructor and
static methods, aliases inlined at use sites, `use`
opaque types, inline/local/external world items),
`--component` Component Model WAT (scalar exports lifted
from a core stub with canon lift, compound exports
imported and re-exported), and `--validate` structural
checking, with the Rust CLI shape (repeated flags and
-o last-wins, no stdin form, --validate winning over
--component) and its E_WIT/E_WAT/E_CLI/E_IO messages,
Debug-shaped token errors included. `gwc pkg publish`
mirrors src/pkg.rs publish: a package folder copied
under packages/<name>/<version>/ beside a local registry
index (folder or .json path), canonicalized root and
package paths with the overlap refusal, immutable
name+version (identical republish inherits descriptions,
different content refused), entries sorted by name and
numeric version, and the index written through a
pid temporary and rename. The package hash now reads raw
file bytes in component-wise path order, as the Rust
package_hash does, and a repeated registry field keeps
its first value. A differential probe against `gw`
matches stdout, stderr, and exit code on 111 bindgen
cases (sample, resource, alias cycle and override,
keyword and %-names, empty declarations, duplicate
types/exports/imports, validator refusals) and on 42
publish steps in twin directories (fresh, republish,
immutable, version sorting, custom index, overlap,
symlinked registry, invalid UTF-8 package/manifest/
index, dest and index refusals), trees and indexes
included. `sh selfhost/check-tools.sh` passes (bindgen
and publish twin cases included, LSP diagnostics
235/235) and `sh selfhost/check-driver.sh` passes (28
cases, bindgen and publish included).

Lane gw191-examples record (2026-12-31, base `0c1c7ba`, the
1.8.7 tree; merged and released in 1.9.1, seed
refreshed once at release):
example execution parity is now measured for all 49 examples,
with no skips on a machine that has openssl, python3-ssl, and
an SDL2 runtime library. `GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh` measures emitter pass=49 reject=0
wrong=0 skip=0 (measured 49) and checker agree=49
disagree=0. The five former skips run through local fixtures
only: https.gw against a throwaway-CA local TLS server
(parity-https-server.py) with only the URL rewritten in a
scratch copy and SSL_CERT_FILE set, so certificate and
hostname verification stay on; stdlib.gw with the std:log
timestamp digits normalized; stdlib2.gw and stdlib3.gw
against their own 127.0.0.1 servers, sequentially; ffi-sdl.gw
with the dummy SDL drivers and a scratch libSDL2.so symlink
to the versioned runtime library. Measuring them exposed
real emitter gaps, now fixed: std:https, std:time, std:uuid,
std:base32, and std:jsonpath inline sources (emit/std-extra.gw,
copied verbatim from the STD_* constants) plus the
https_request builtin over a dlopened OpenSSL
(emit/stmt-c-header-https.gw, mirroring runtime/gw.c error
strings and always-verified TLS); json_* builtins inside a
closure are no longer read as captures (is_builtin_name is a
list now, after the || chain outgrew the parser depth limit);
json_as_int_or/json_as_float_or coerce int/float Json values
like native, and gw_json_get_int range-checks the float
truncation. It also exposed a native bug: the weak OpenSSL
declarations meant GNU ld --as-needed dropped libssl from
https programs, so the first https call segfaulted through a
null weak symbol; the backend now links the https libraries
with --no-as-needed on Linux, runtime/gw.c reports the
missing-libssl error instead of calling a null pointer, and
the build cache hashes the C runtime on every platform so a
cached pre-fix executable is not reused. Emit case
104-std-extra.gw covers the five modules deterministically
(https validation errors only, no network). Still unsupported
in the emitter: std:db, std:task, and std:ai (no example
imports them); the Wasm backend still refuses
https/time/uuid/base32/jsonpath. Suites: `cargo test` passes 157 tests, `sh
selfhost/check-emit.sh` passes (132 positive cases match
`gw run` exactly, 33 negative cases rejected clearly), and
`sh selfhost/check.sh` passes (lexer ok; parser 154 files
byte-identical to `gw ast`, 5 broken files rejected the
same; checker 381 cases agree; emit corpus as above;
emitter fixed point stage2.c == stage3.c at 2,715,583
bytes, stage1.c matching as well), and
`sh selfhost/check-driver.sh` passes (26 cases).

Lane gw188-parser record (2026-12-31, base `36fd26e`, the
1.8.5 tree; merged and released in 1.8.7, seed refreshed once at release):
checker.gw parse failures print the Rust diagnostic line
exactly (`path:line:column E_PARSE message`, code-point
columns; `E_LEX` for lexical failures and `E_MAIN` for
top-level statements mixed with `fn main`), including an
imported file naming itself, and the gwc check conversion
reads that shape back for plain and `--json` output. The
parser no longer loops on a match guard (`case 1 if ...`):
the match, enum, interface, record-literal, and map loops
stop once an error is recorded, as the block and list loops
already did. Declaration-anchored errors (empty
record/enum/interface, import and extern shape, a match
without a case, top-level/`fn main`, integer and float
literal range, template `${...}` bounds) report at the
Rust position, and the expected-type, extern, try/catch,
and unexpected-character messages match word for word. A
differential probe of 82 broken programs against
`gw check` matches the full line and exit code on 78; the
rest are a template-fragment sub-error the Rust parser
reports at 1:1, the parser depth limit (200 here, 48 in
Rust), a record literal the Rust parser reads as a variable
plus map (a type error, not a parse error), and one case
both accept. `sh selfhost/check.sh` passes (parser 151
files, parse diagnostics exact, checker 326 cases, emit
corpus 127 positive and 33 negative, fixed point),
`sh selfhost/check-driver.sh` passes (26 cases, match
guard and lex error check/`--json` included), and
`sh selfhost/check-tools.sh` passes (LSP diagnostics
193/193).

Lane gw190-parser record (2026-12-31, base `0c1c7ba`, the
1.8.7 tree; not merged, not released, seed not refreshed):
the three parser residuals left by lane gw188-parser are
closed in `parselib.gw`. A template fragment is parsed by a
sub-parser at offset zero, as in Rust, so a fragment lexical
or parse error keeps its fragment-relative position (near
1:1 in the file) instead of the file position, while a
successful fragment's nodes and lambdas are shifted to their
file positions and lambda names keep the fragment-relative
position, matching `gw ast` byte for byte; comments inside a
fragment are dropped, as the Rust lexer drops them. The
nesting depth limit is the Rust 48 and the expression height
limit the Rust 128, counted at the same points (nested
types, block statements, `else if` links, prefixes, and
sub-expressions for depth; grown postfix, pipe, binary,
ternary, and assignment-target nodes for height, with the
height reset per statement value), so both limits reject at
the same token with the same diagnostic. Generic call and
record speculation falls back on any failure, as in Rust, so
`Box[int]{v: 1, "w": 2}` reads as a variable indexed by
`int` followed by a map literal, a type error rather than a
parse error, with height and lambdas from the failed attempt
kept. `selfhost/check.sh` gains differential cases for all
three (exact parse diagnostics, exact ASTs at the depth and
height boundaries, and the generic-record fallback). The
parser portion of `check.sh` passes (152 files byte-identical
to `gw ast`, parse diagnostics exact, residuals exact),
`checker.gw` checks itself and `gwc.gw`, and
`sh selfhost/check-driver.sh` passes (26 cases).

Lane gw190-emit record (2026-12-31, base `be2bd12`, the
generic-records-in-containers lane on the 1.8.5 tree; not
merged, not released, seed not refreshed): every generic
record is a heap pointer like a plain record, so mutation
through any alias (variable, container element, field,
argument, method receiver, closure capture, channel, future)
is visible through every other alias, closing the
struct-value divergence the container lane documented; an
optional generic record is that pointer or NULL, and only the
`GwFfi_` twin crosses FFI by value, now including a concrete
generic record as a direct return. A bare function prints as
`<fn>`; inside a container, optional, or result it prints its
closure address as a decimal integer like native, with the
env token keeping identity (one closure, one number; distinct
closures distinct), asserted through portable facts in case
98 since the value is process-specific. The parser no longer
loops forever on an enum variant payload or a stray interface
token (both parse errors), and expanding generic recursion
is rejected at the instantiation registry by key-size and
nesting-depth bounds instead of expanding until memory runs
out. `check-emit.sh` bounds every gw/cc/binary run
(timeout, virtual-memory ulimit, nice). Cases
101-generic-record-alias, 102-fn-container-address, and
103-ffi-generic-return cover the lane, with reject-invalid
cases for the enum payload, interface token, recursive and
non-scalar generic FFI, and expanding generics; the emit
corpus passes in bounded sequential chunks under load
throttling (138 positive cases match `gw run`, 37 negative
cases rejected clearly; case 57 needs the 1.8.5 `gw`, since
the 1.8.7 checker rejects its spawn capture assignment as a
data race).

Lane gw185-a record (2026-12-31, base `f015150`, the 1.8.3
tree; not merged, not released, seed not refreshed):
channel `try_recv`/`recv_timeout`/`select_recv` over tuple
and function elements print and compare as natively. A tuple
inside any container prints as the bare word `record` (array,
map value, record field, nested tuple, `some(record)`,
`(1, [record])` from select, and the same through `str()`),
while a top-level tuple still expands; `some`/`ok`/`err`
print a tuple, result, or optional inner in container form
(`some([3])`, `ok(1)` for an enum). Tuple elements may be
tuples or functions, so a channel of `(int, fn() -> int)`
works, and maps may hold tuple, function, or optional-tuple
values with lookup, put, merge, values, and print helpers.
Tuples carry an identity field: equality inside a container
compares identity as native does, direct tuple equality
stays structural. Printing a function or optional function
keeps the `<fn>` convention, since the native form is a raw
address. Case 88-channel-tuple-fn covers the lane;
`sh selfhost/check-emit.sh` passes (123 positive cases match
`gw run` byte for byte, 33 negative cases rejected clearly),
and the emitter still emits itself to C that passes
`cc -fsyntax-only`.

Lane gw187-wasm (base 1.8.3 `f015150`): the self-hosted
Wasm backend gains a real second thread. A program that
spawns imports a shared `env.memory` (maximum 65536
pages), the heap pointer moves to the shared cell at
address 0 seeded by `gw_thread_init` and bumped through
`env.alloc_bump`, `env.spawn_thread` runs the exported
`gw_spawn_run` dispatcher on a second host instance over
the same memory (exception globals stay per-instance),
Future state/ready/wait/await synchronize through
`env.future_wait`/`future_notify`, channels take a lock
slot through `env.chan_lock`/`chan_unlock` and recv/
recv_timeout/select_recv wait for a producer, and the
wat-run tcp daemon is threaded with request ids so a
blocking accept/recv never stalls another thread's
connect/send. A serve+client pair in one program runs
(wasm-cases 51), as do pending-future waits, delayed
producers, two-producer sends, and nested spawn (52).
`assert`/`assert_eq`/`exit` cross as `env.assert_fail`/
`env.exit` (53 plus host exit/assert exit-code cases;
the assertion message omits the native file:line R011
prefix, and exit from a spawn thread records its code
for wat-run.py, since a Node Worker `process.exit` ends
only the worker). Measured on the lane: `sh
selfhost/check-wasm.sh` passes (14 cases match `gw wasm`
byte for byte, 36 superset cases match `gw run`, 1
host-throw case caught in-module, 2 host exit/assert
cases match `gw run` exit codes, 3 rejected clearly:
`args`, `env_has`, printing a `ptr`). Still open: async
function calls run eagerly on the calling thread, the
seed/payload refresh for these sources, and everything
the 1.8.3 measurement above lists besides the
serve+client pair.

Measured 2026-12-31 on the merged 1.8.2 tree (the 1.8.1
release `9b6a41a` plus lane gw181-c embedded payload
`aef6abb`, merged with the gwc.gw usage line combining the
lane-a silent/default-output build text with the lane-c
payload/flags text, plus the 1.8.2 version bump and one
seed refresh in the same commit as the source changes it
embeds, so the seed provenance commit recorded in
`selfhost/seed/README.md` is the merge parent `9b6a41a`):
`make test` passes 140 tests. `sh selfhost/check.sh`
passes (lexer ok; parser 151 files byte-identical to
`gw ast`, 5 broken files rejected the same; checker 315
cases agree with `gw check`; emit corpus 119 positive
cases match `gw run` byte for byte, 33 negative cases
rejected clearly; emitter fixed point stage2.c ==
stage3.c at 2,489,936 bytes). `sh selfhost/check-wasm.sh`
passes (14 cases match `gw wasm` byte for byte, 28
superset cases match `gw run`, 1 host-throw case caught
in-module, 3 rejected clearly: async-function value,
`env_get`, printing a `ptr`). `sh selfhost/check-tools.sh`
passes (fmt/pkg corpora, LSP diagnostics 191/191). `sh
selfhost/check-driver.sh` passes (26 cases). `sh
selfhost/check-gwc.sh` reaches the unified fixed point
(stage2.c == stage3.c, 4,564,243 bytes). `sh
selfhost/check-payload.sh` passes on a seed-built gwc:
one embedded gwc file alone in an empty directory runs,
builds, and `--static`-builds the fixture at 12503 with
failing cc shims (embedded file 4,494,497 bytes: 1,862,072
base + 2,632,361 gzipped payload archive + 64-byte
footer; static, no PT_INTERP, concurrent first
extractions included), and the companion/named/cc
fallbacks, `GW_NO_PAYLOAD`, explicit-CC, and
extern-library cases behave as documented; re-embedding
is byte-identical. `make seed-check` passes (seed C
4,564,243 bytes, 725,378 gzipped, fixed point,
self-build, fixture 12503, no Rust invoked).
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=44 reject=0 wrong=0 skip=5 of 44
measured examples and checker agree=49 disagree=0. All
nine suites ran in parallel in separate clones of the
release tree. Still a subset, not 100% self-hosting: the
embedded payload is an appended archive extracted to a
cache, not a compiler linked into gwc like the Rust `gw`
payload; a plain gwc still needs a companion payload or a
system cc; payload builds get no optimization, section
garbage collection, or stripping; the extraction cache
is trusted like the build cache; the seed/payload path
is proven on Linux x86-64 only; a serve+client pair in
one Wasm program needs a second thread (shared-memory
redesign); the emitter rejects clearly spawn closures
returning anything but int, str, bool, or void, channels
of non-scalar element types, and maps whose value type
is an optional function. The 1.8.1 measurement and the
lane records that fed this merge follow.

Measured 2026-12-31 on the merged 1.8.1 tree (lanes
gw181-b Wasm rest/run_cmd `5a732bd`, gw181-d checker
generics `2e77040`, gw181-a driver `abd888b`, merged at
`ebbd744`, plus the 1.8.1 version bump and the seed refresh
in the same commit as the source changes it embeds, so the
seed provenance commit recorded in `selfhost/seed/README.md`
is the merge parent `ebbd744`; the embedded-payload lane
gw181-c is not in this release): `make test` passes 140
tests. `sh selfhost/check.sh` passes (lexer ok; parser 151
files byte-identical to `gw ast`, 5 broken files rejected
the same; checker 315 cases agree with `gw check`; emit
corpus 119 positive cases match `gw run` byte for byte, 33
negative cases rejected clearly; emitter fixed point
stage2.c == stage3.c at 2,489,936 bytes, stage1.c matching
as well, stage-3 probes 4/4). `sh selfhost/check-wasm.sh`
passes (14 cases match `gw wasm` byte for byte, 28 superset
cases match `gw run`, 1 host-throw case caught in-module, 3
rejected clearly: async-function value, `env_get`, printing
a `ptr`). `sh selfhost/check-tools.sh` passes (fmt/pkg
corpora, LSP diagnostics 191/191). `sh
selfhost/check-driver.sh` passes (26 cases; its aarch64
keep-output case now chmods the previous output executable,
since the lane-a output guard refuses a non-executable
existing file with E_IO before the E_BUILD path it tests).
`sh selfhost/check-gwc.sh` reaches the unified fixed point
(stage2.c == stage3.c, 4,472,953 bytes, stage1.c matching
as well). `sh selfhost/check-payload.sh` passes (payload
build/run with failing cc shims, static musl verified).
`make seed-check` passes (seed C 4,472,953 bytes, 713,592
gzipped, fixed point, self-build, fixture 12503, no Rust
invoked). `GW_PARITY_TIMEOUT=30 sh
selfhost/measure-parity.sh` measures emitter pass=44
reject=0 wrong=0 skip=5 of 44 measured examples and checker
agree=49 disagree=0. Still a subset, not 100% self-hosting:
the payload is a companion directory, not embedded in
`gwc`, and payload builds get no optimization or stripping;
a serve+client pair in one Wasm program needs a second
thread (shared-memory redesign). The lane
records below fed this merge; the 1.8.0 measurement follows
them.

Lane gw183-a record (2026-12-31, base `9b6a41a`, the 1.8.1
tree; not merged, not released, seed not refreshed): the three
emitter rejects named above are closed. Spawn closures, named
functions, and async functions may return any supported type,
and channels may carry any supported element type: scalar forms
keep their dedicated C structs, other values ride boxed in a
heap copy (`GwFutureBox`/`GwChanBox`) unwrapped at the
await/recv site, with try_recv/recv_timeout/select_recv wrapping
the element optional type (a boxed `{has, val}` optional covers
bases with no dedicated representation, such as tuples and
another optional). Generic `Future[T]`/`Channel[T]` patterns
unify, substitute, and check like other containers. Maps whose
value type is an optional function get their own helper set
(lookup, put, merge, values, identity equality, `[<fn>]`/`[]`
container print), including nested maps, arrays of such maps,
and functions returning arrays. A fn type returning an array is
no longer misread as a generic record. Cases
81-spawn-non-scalar, 82-channel-non-scalar, and
83-map-optional-fn cover the three; `sh selfhost/check-emit.sh`
passes (122 positive cases match `gw run` byte for byte, 33
negative cases rejected clearly), and the emitter still emits
itself to C that passes `cc -fsyntax-only`. Remaining known
gaps, rejected clearly: async generic functions, futures and
channels nested in record fields or containers, and
`channel[void]`.

Lane gw181-d record (2026-12-31, base `32f82f5`, the merged
1.8.0 tree; not merged, not released, seed not refreshed --
the seed refresh stays a release step): the two gaps named at
the end of the 1.8.0 measurement below are closed.
`checker.gw` now checks generic templates the way Rust does:
template bodies are skipped as written, each concrete call
records an instantiation, and the substituted clone is
checked, so field, method, call, await, index, binary, and
coalesce operations on a bare type parameter are judged per
instantiation, a never-instantiated template is not
body-checked, nested and recursive-growing generics match
(E216 when instantiation does not converge), explicit
type-argument arity and an unbound type parameter are E216,
unknown type names are validated everywhere Rust validates
them (E216, with the E203 storage rules), a lambda inside a
generic body captures nothing, and an async function used as
a value has the plain function type. The emitter now emits
optional function values instead of rejecting them: `??`,
`is_none`, if-let, `unwrap_or`, `len`, and equality over an
optional function, in arrays, tuples, and generic record
fields. A continued differential probe over std, ownership,
async, and FFI programs (64 checker programs, the valid ones
also emit-compared against `gw run`) found and fixed four
more mismatches: ownership state at a catch arm now starts
from the merged explicit-throw states, a statement after one
that returns on every path is unreachable (E210), awaiting a
joined future returns its stored value instead of exiting,
generic and std function names are not closure captures, and
channel `close` ignores its arguments without evaluating
them, like the native runtime. `sh selfhost/check.sh` passes
(parser 151 files byte-identical to `gw ast`, 5 broken files
rejected the same; checker 315 cases agree with `gw check`
-- 87 accepted, 191 error cases, 37 generated import/std/pkg
cases; emit corpus 119 positive cases match `gw run` byte
for byte, 33 negative cases rejected clearly; emitter fixed
point stage2.c == stage3.c at 2,489,936 bytes, stage1.c
matching as well, stage-3 probes 4/4). `sh
selfhost/check-tools.sh` passes (fmt/pkg corpora, LSP
diagnostics 191/191). Named remaining gaps from this lane's
probe, all rejected clearly with `error: emit subset:` rather
than emitted wrongly: spawn closures returning anything but
int, str, bool, or void; channels of non-scalar element
types; maps whose value type is an optional function.
Printing an optional function or a `ptr` stays
address-dependent, and the null `ptr` spelling follows the
linked libc (glibc `ptr:(nil)`, musl `ptr:0`), as a native
FFI build does.
Lane gw181-c (embedded payload, measured 2026-12-31 on
this lane before the 1.8.1 merge): `gwc` now carries the
TinyCC/musl payload embedded in the single file when built
with `seed-build.sh --payload` -- the payload directory
from `payload-build.sh` archived as a deterministic ustar
(5,437,440 bytes), gzipped (2,632,375 bytes), and appended
after the ELF with a 64-byte magic/lengths/SHA-256 footer
by `payload-embed.sh`; the seed-built embedded gwc is
4,473,495 bytes (1,841,056 plain). At build/run time gwc
verifies the archive SHA-256, inflates it with a
pure-Gwejh-Code puff-style inflate (the emitter subset has
no `gzip_decompress`), checks CRC-32/ISIZE, and extracts
atomically into a SHA-256-named payload cache; a corrupt
embedded archive falls back to a companion `gwc-payload/`,
then a system cc, with a note. `check-payload.sh` passes:
one embedded gwc file alone in an empty directory runs,
builds, and `--static`-builds the fixture at 12503 with
failing cc shims (static, no PT_INTERP, concurrent first
extractions included), the companion/named/cc fallbacks,
`GW_NO_PAYLOAD`, explicit-CC, and extern-library cases
behave as documented, and re-embedding is byte-identical.
`seed-build.sh --payload` passes end to end (seed C
4,516,544 bytes, 716,591 gzipped, fixed point, fixture,
lone-file payload proof). Still a subset, not 100%
self-hosting: the embedded payload is an appended archive
extracted to a cache, not a compiler linked into gwc like
the Rust `gw` payload; a plain gwc still needs a companion
payload or a system cc; payload builds get no
optimization, section garbage collection, or stripping;
the extraction cache is trusted like the build cache; and
the seed/payload path is proven on Linux x86-64 only. The
merged 1.8.0 measurement follows; refresh the seed again
after merging lanes that also touch `gwc.gw`.

Measured 2026-12-31 on the merged 1.8.0 tree (lanes
gw180-a driver parity `3392952`, gw180-b Wasm
future/ptr `55625ac`, gw180-c companion payload
`f0dbb29`, gw180-d checker/emitter parity `c6e18f6`,
merged at `b9ec42e`, plus the silent-check script fixes,
the 1.8.0 version bump, and the seed refresh in the same
commit as the source changes it embeds, so the seed
provenance commit recorded in `selfhost/seed/README.md`
is the merge parent `b9ec42e`): `make test` passes 140
tests. `sh selfhost/check.sh` passes (lexer ok; parser
151 files byte-identical to `gw ast`, 5 broken files
rejected the same; checker 301 cases agree with
`gw check` -- 83 accepted, 181 error cases, 37 generated
import/std/pkg cases; emit corpus 117 positive cases
match `gw run` byte for byte, 33 negative cases rejected
clearly; emitter fixed point stage2.c == stage3.c at
2,484,999 bytes, stage1.c matching as well, stage-3
probes 4/4). `sh selfhost/check-wasm.sh` passes (14
cases match `gw wasm` byte for byte, 26 superset cases
match `gw run`, 1 host-throw case caught in-module, 3
rejected clearly: rest-function values, printing a
`ptr`, `run_cmd`). `sh selfhost/check-tools.sh` passes
(fmt/pkg corpora, LSP diagnostics 181/181). `sh
selfhost/check-driver.sh` passes (23 cases; `--version`
and `-V` match `gw` byte for byte, plain `check` is
silent on success with the `file:line:column` diagnostic
on stderr, stdin `run`/`build`, and `build --target
aarch64` produces a verified AArch64 ELF with no cache
and the `gw` target/toolchain errors). `sh
selfhost/check-gwc.sh` reaches the unified fixed point
(stage2.c == stage3.c, 4,425,311 bytes, stage1.c
matching as well) and B checks/builds/runs without
Rust. `sh selfhost/check-payload.sh ./gwc` passes: with
a `gwc-payload/` beside `gwc` (or `$GW_GWC_PAYLOAD`),
build/run compile through its TinyCC against its musl
with failing system-cc shims -- always a static musl
binary, no system cc at use time; an explicit
`$CC`/`$GW_MUSL_CC` wins over the beside-executable
payload, `$GW_NO_PAYLOAD=1` disables it, an unusable
`$GW_GWC_PAYLOAD` is a hard error, and a non-libc extern
library falls back to the system cc with a note.
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=44 reject=0 wrong=0 skip=5 of 44
measured examples and checker agree=49 disagree=0.
`make seed` and `make seed-check` pass (seed sums
verified, seed C 4,425,311 bytes / 704,290 gzipped,
cc-only build under failing gw/cargo/rustc/rustup
shims, fixed point byte-identical, self-build, fixture
12503, no Rust invoked). Still a subset, not 100%
self-hosting: the payload is a companion directory, not
embedded in `gwc` like the Rust `gw` payload on Linux
x86-64, and payload builds get no optimization, section
garbage collection, or stripping (TinyCC has none); a
serve+client pair in one Wasm program needs a second
thread; operations on a bare generic type parameter are
only checked per instantiation by Rust, and the emitter
still rejects an optional-function `??` clearly instead
of emitting it; the seed path is proven on Linux only.
The lane records and the 1.7.9 measurement follow.

Measured 2026-12-31 on the merged 1.7.9 tree (lanes
gw179-a driver parity `104d25e`, gw179-b checker parity
`1a7f07a`, gw179-c Wasm channel scheduler `66f0302`,
gw179-d C seed bootstrap `56c356f`, merged at `d97f7dd`,
plus the release seed refresh and a tuple-index error
position fix so LSP diagnostics match exactly; the seed
provenance commit recorded in `selfhost/seed/README.md`
is the merge parent `d97f7dd`, since the seed was
refreshed in the same commit as the source changes it
embeds): `make test` passes 140 tests. `sh
selfhost/check.sh` passes (lexer ok; parser 151 files
byte-identical to `gw ast`, 5 broken files rejected the
same; checker 280 cases agree with `gw check`; emit
corpus 115 positive cases match `gw run` byte for byte,
30 negative cases rejected clearly; emitter fixed point
stage2.c == stage3.c at 2,481,714 bytes, stage1.c
matching as well, stage-3 probes 4/4). `sh
selfhost/check-wasm.sh` passes (14 cases match `gw wasm`
byte for byte, 24 superset cases match `gw run`, 1
host-throw case caught in-module, 3 rejected clearly:
rest-function values, `ptr_alloc`, `run_cmd`). `sh
selfhost/check-tools.sh` passes (fmt/pkg corpora, LSP
diagnostics 164/164). `sh selfhost/check-driver.sh`
passes (19 cases; the `gwc` driver surface matches `gw`:
eval, test, fuzz, signatures, guide, --licenses,
check --json/--lib, stdin, emit-c/wasm aliases). `make
seed-check` passes (seed sums verified, seed C 4,346,136
bytes / 692,749 gzipped, cc-only build under failing
gw/cargo/rustc/rustup shims, fixed point byte-identical,
self-build, fixture 12503, no Rust invoked).
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=44 reject=0 wrong=0 skip=5 of 44
measured examples and checker agree=49 disagree=0. `sh
selfhost/check-gwc.sh` reaches the unified fixed point
(stage2.c == stage3.c, 4,346,136 bytes, stage1.c matching
as well) and B checks/builds/runs without Rust. Still a
subset, not 100% self-hosting: `gwc` has no embedded
TinyCC/musl payload (build/run use the companion
`gwc-payload/` beside it or a system cc), the Wasm
rejects above stand plus `future.ready()`/`wait(ms)`
there, a serve+client pair in one Wasm program needs a
second thread, `spawn` of an unknown-typed closure still
types as unknown in the self-hosted checker, and the seed
path is proven on Linux only. The lane records below fed
this merge; the 1.7.8 measurement follows them.

Lane gw185-b (base 1.8.3 `f015150`): the self-hosted Wasm
backend gains the rest of the random/clock/env/args
family. `rand_int`, `rand_float`, `rand_bytes`, `env`,
`env_has`, `env_set`, `args`, `format_wib`/`format_utc7`,
`date_parts`, `parse_date`, `duration_str`, `iso8601`, and
`epoch_from_parts` join the host-builtin table as
`env.<name>` imports with the native signatures and
semantics (the `wat-run.py` host answers with crypto
randomness -- `rand_int` uniform on the inclusive range
over the full i64 span, `rand_float` in `[0, 1)` -- its
own environment, no program arguments for `args`, and
BigInt civil-date arithmetic matching the C runtime,
`parse_date` returning the `int?` object itself since any
millisecond count is a valid some); `choice`/`shuffle`
are emitted in-module over `env.rand_int` through the
8-byte element slot, shuffle Fisher-Yates on a copy.
Bounds failures (`rand_int` `lo > hi`, `choice` of empty,
negative `rand_bytes`) throw the catchable form of the
native `R010`/`R008` aborts. The `args`/`env_has` reject
cases move into the corpus; `exit`/`assert` take their
place as named rejects. Measured on the lane: `sh
selfhost/check-wasm.sh` passes (14 cases match `gw wasm`
byte for byte, 34 superset cases match `gw run`, 2
host-throw cases caught in-module, 3 rejected clearly:
`assert`, `exit`, printing a `ptr`). The 1.8.3
measurement above predates this lane.

Lane gw183-b (base 1.8.1 `9b6a41a`): the self-hosted Wasm
backend gains async functions and functions with parameter
defaults as values, `env_get`, and host builtins inside a
lambda. An async or defaulted function as a value has the
plain `fn(params) -> ret` type, exactly as natively: a call
through the value runs the body at once (no `Future` is
built, a throw propagates to the caller) and supplies every
argument, defaults included, while a direct call still
builds the `Future` or fills the defaults; the closure
dispatcher already called the function that way, so the
change is the inference refusal lifted (extern functions as
values stay refused, as natively they are not values).
`env_get(name, fallback)` joins the host-builtin table as
the `env.env_get` import (the variable when set, an empty
value staying empty, else the fallback), with the
`wat-run.py` host answering from its own environment. A
host builtin called inside a lambda was refused as a
closure capture not in scope: the capture collector's
builtin list now covers every host builtin (tcp/clock/fs/
env, `http_get`/`http_post`, `select_recv`, plus
`hex`/`unhex`/`type_name`) and a `channel[T]()` construction,
while a user function of the same name still shadows the
builtin. Measured on the lane: `sh selfhost/check-wasm.sh`
passes (14 cases match `gw wasm` byte for byte, 33 superset
cases match `gw run`, 1 host-throw case caught in-module,
3 rejected clearly: `args`, `env_has`, printing a `ptr`).
The 1.8.1 measurement above predates this lane.

Lane gw181-b (base 1.8.0 `32f82f5`): the self-hosted Wasm
backend gains rest functions as values and
`run_cmd`/`run_cmd_input`. A rest function or lambda as a
value has type `fn(fixed..., [T]) -> ret` (the parameter
list already carries the rest parameter as `[T]`), so the
closure dispatcher calls it with the tail array exactly as
natively, while a direct call still packs the variadic
tail. Both subprocess builtins emit
as the one `env.run_cmd` host import (argv, stdin,
timeout_ms, max_output) returning the host-allocated
`(int, str, str)` tuple; the `wat-run.py` host runs the
child without a shell in its own session through a bounded
Python helper -- stdin fed while both streams drain under
the per-stream cap (the child still reaches its own exit
past the cap), the deadline kills the process group and
answers -1 with partial output, exec failure is 127,
empty/over-long/NUL argv is -2, a signal death is
128 + signal, and timeout/cap clamp to the native ranges.
A serve+client pair in one program was evaluated for a
second host thread and left open: spawn is eager, the
emitted memory is non-shared, heap/exception state is in
instance globals, the assembler/emitter have no atomics or
shared-memory form and no exported spawn dispatcher, and
the lab Node (18) has no JSPI, so a worker instance would
not share the closure heap; that needs a shared-memory
redesign of the module shape. Measured on the lane:
`sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 28 superset cases match `gw run`,
1 host-throw case caught in-module, 3 rejected clearly:
async-function value, `env_get`, printing a `ptr`). The
1.8.0 measurement above predates this lane.

Lane gw180-b (base 1.7.9 `1f23f84`): the self-hosted Wasm
backend gains `future.ready()`/`wait(ms)` and the `ptr`
builtins. Async/spawn already ran eagerly, so the future is
done at spawn: ready/wait answer true at once for any
timeout and never throw, even for a failed future, while
await rethrows it every time, exactly as natively once the
thread has finished (the receiver, then the timeout, are
still evaluated once). A `ptr` is a raw linear-memory
address: `ptr_alloc` bump-allocates through `gw_alloc` over
fresh zeroed pages, so it reads as the native `calloc`
(one byte for a size of zero or less, an absurd size traps
instead of wrapping), `ptr_free` is a no-op (reuse would
break the zeroed guarantee), `ptr_read_int`/`byte`/`float`/
`ptr` and the matching writes move the native widths at
`ptr + offset`, unaligned included, `ptr_null`/
`ptr_from_int`/`ptr_to_int`/`ptr_is_null` convert as
natively, and `str_ptr`/`ptr_str` cross through a
NUL-terminated copy. Printing a `ptr` stays refused (it is
a native address, not a linear-memory offset), which
replaces `ptr_alloc` in the reject corpus. Measured on the
lane: `sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 26 superset cases match `gw run`,
1 host-throw case caught in-module, 3 rejected clearly:
rest-fn value, printing a `ptr`, `run_cmd`). Still open: a
serve+client pair in one Wasm program (needs a second
thread) and the remaining rejects above. The 1.7.9
measurement above predates this lane.

Lane gw180-d (base 1.7.9 `1f23f84`): checker/emitter parity
from a differential probe of edge programs (generics,
interface, ownership, async, FFI, std; 133 checker programs
plus emit comparisons). Field access on Channel[T]/Future[T]
no longer panics the Rust checker (clean E217, `?` on the
optional form, matching checker.gw). `spawn` rejects an
unknown-typed argument like Rust (type variables inside a
generic body stay exempt): std:retry is registered as the
generic `fn() -> T! -> T!` it is, instead of leaking
`unknown`, and an optional function type is tracked apart
from a function returning an optional, so spawn/call/??/
is_none agree. Generic and extern functions are not plain
values, generic shape arguments ([T], T?, T!, Box[T], ...)
and concrete subtype arguments in generic calls are checked
like Rust, and calling a known non-function is rejected.
Format templates scan the decoded text in checker.gw and
emit.gw: `{{`/`}}`, escaped quotes/backslashes and `\0`
agree, `{+0}`/`{01}` are accepted, and huge indexes report
has-no-argument (u64::MAX) or the placeholder-shape error
(past it) instead of overflowing; the Rust checker no longer
accepts the u64::MAX index through a wrapping `index + 1`.
Measured on the lane: `make test` passes 140 tests, `sh
selfhost/check.sh` passes (181 checker error cases, 10
ok-cases, emit corpus 117 positive cases matching `gw run`
and 33 reject-invalid cases rejected clearly, emitter fixed
point stage2.c == stage3.c at 2,484,999 bytes), and `sh
selfhost/check-tools.sh` passes (LSP diagnostics 181/181).
Still open: operations on a bare generic type parameter
(field/method/call/await on T) are only checked per
instantiation by Rust, and the emitter still rejects an
optional-function `??` clearly instead of emitting it.

Lane gw179-c (base 1.7.8 `dbd3165`): the self-hosted Wasm
backend gains the channel scheduler surface --
`channel.try_recv()`/`recv_timeout(ms)`/`len()` and
`select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)` -- on
the eager single thread with the native semantics (first
queued channel wins by index, (-1, none) / none on timeout,
a positive timeout sleeps through the host first, a closed
and drained channel throws "recv on closed channel" from
recv/recv_timeout/select_recv while try_recv stays none,
and a wait only another thread could fill traps), plus a
catchable host `read_file`/`read_bytes` throw (the host
answers a null pointer, the module throws the gw exception
"R007 cannot read file"; native aborts with that R007 line,
so that case checks against its expected output, not
`gw run`). Measured on the lane: `sh selfhost/check-wasm.sh`
passes (14 cases match `gw wasm` byte for byte, 24 superset
cases match `gw run`, 1 host-throw case caught in-module,
3 rejected clearly: rest-fn value, `ptr_alloc`, `run_cmd`).
Still open: a serve+client pair in one Wasm program (needs
a second thread), `future.ready()`/`wait(ms)` in Wasm, and
the remaining rejects above. The 1.7.8 measurement below
predates this lane.

Measured 2026-12-31 on the merged 1.7.8 tree (lane
gw178-z `7bbaa5e` on the 1.7.7 base `de2f897`, plus the
`none_ret` rename so emit.gw emits itself and the
check-tools LSP corpus count): `make test` passes 140
tests. `sh selfhost/check.sh` passes (lexer ok; parser
145 files byte-identical to `gw ast`, 5 broken files
rejected the same; checker 236 cases agree with
`gw check`; emit corpus 115 positive cases match
`gw run` byte for byte, 30 negative cases rejected
clearly; emitter fixed point stage2.c == stage3.c at
2,481,714 bytes, stage1.c matching as well, stage-3
probes 4/4). `sh selfhost/check-wasm.sh` passes (14
cases match `gw wasm` byte for byte, 22 superset cases
match `gw run`, 5 rejected clearly: rest/async/extern
functions as values, `ptr_alloc`, `run_cmd`,
`select_recv`, channel `try_recv`), `sh
selfhost/check-tools.sh` passes (LSP diagnostics
126/126), `sh selfhost/check-driver.sh` passes (9
cases), `sh selfhost/check-native.sh` passes (Rust-free
bootstrap, release, cache, runtime marker, static), and
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=44 reject=0 wrong=0 skip=5 of 44
measured examples (the scheduler example now passes) and
checker agree=49 disagree=0. `sh selfhost/check-gwc.sh`
reaches the unified fixed point (stage2.c == stage3.c,
4,158,257 bytes, stage1.c matching as well) and B
checks/builds/runs without Rust. Still a subset, not
100% self-hosting, and producing the first `gwc` binary
still needs the Rust bootstrap; the current limits are
the ones in the 1.7.8 README entry. The lane records
below fed earlier merges.

Measured 2026-12-31 on the merged 1.7.7 tree (lanes gw177-x
`0e7e1cc` and gw177-y `e5e5412` on the 1.7.6 base `3ea9ed3`,
plus the checker scheduler sync): `make test` passes 139
tests. `sh selfhost/check.sh` passes (lexer ok; parser 145
files byte-identical to `gw ast`, 5 broken files rejected
the same; checker 234 cases agree with `gw check`; emit
corpus 113 positive cases match `gw run` byte for byte, 30
negative cases rejected clearly, no valid-program emit
reject left; emitter fixed point stage2.c == stage3.c at
2,445,393 bytes, stage1.c matching as well, stage-3 probes
4/4). `sh selfhost/check-wasm.sh` passes (14 cases match
`gw wasm` byte for byte, 19 superset cases match `gw run`,
5 rejected clearly: `http_serve`, `now_ms`, `read_file`,
rest/async/extern functions as values, tcp builtins), `sh
selfhost/check-tools.sh` passes (LSP diagnostics 124/124),
`sh selfhost/check-driver.sh` passes (9 cases), `sh
selfhost/check-native.sh` passes (Rust-free bootstrap,
release, cache, runtime marker, static), and
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=43 reject=1 wrong=0 skip=5 of 44
measured examples (the reject is `examples/scheduler.gw`:
channel scheduler methods are outside the emit subset) and
checker agree=49 disagree=0. `sh selfhost/check-gwc.sh`
reaches the unified fixed point (stage2.c == stage3.c,
4,111,959 bytes, stage1.c matching as well) and B
checks/builds/runs without Rust. The self-hosted checker
types `future.ready()`/`wait(ms)`, `channel.try_recv()`/
`recv_timeout(ms)`/`len()`, and `yield_now()` like the Rust
checker. Still a subset, not 100% self-hosting, and
producing the first `gwc` binary still needs the Rust
bootstrap; the current limits are the ones in the 1.7.7
README entry. The lane records below fed earlier merges.

Lane gw178-z (base 1.7.7 `de2f897`): the C
emitter gains the scheduler methods (`future.ready()`/
`wait(ms)`, `channel.try_recv()`/`recv_timeout(ms)`/`len()`,
`yield_now()`; emit-cases/75, `examples/scheduler.gw` now
emits and matches), multi-channel
`select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)` lands
native (Rust checker/emit/runtime, global select cond, no
polling) plus self-hosted checker and emitter (emit-cases/76,
checker cases select-*), and the Wasm backend gains the
tcp/clock/fs builtins as `env.<name>` host imports with
native signatures and failure values, `http_serve` in-module
over the tcp host, and a real wat-run host (fs/clock sync,
tcp through a Python socket daemon; wasm-cases 33-35).
Measured on the lane: `sh selfhost/check-wasm.sh` passes
(14 match `gw wasm`, 22 superset match `gw run`, 5 rejected:
rest-fn value, ptr, run_cmd, select_recv, channel try_recv),
`sh selfhost/check-emit.sh` passes (115 positive match
`gw run`, 30 rejected), and the select/scheduler CLI tests
pass. Still open: Wasm `select_recv` and channel scheduler
methods (eager channels), a serve+client pair in one Wasm
program (needs a second thread), and host `read_file`
throwing uncatchably instead of a gw exception. (The
full check.sh/check-gwc fixed-point rerun on the merged
tree is the 1.7.8 measurement above; it first caught a
local named `none` in chan_helpers, renamed `none_ret`,
and the check-tools LSP corpus count, now 126.)

Measured 2026-12-31 on the merged 1.7.6 tree (lanes gw176-v
`c6f4a60` and gw176-w `b1c98af` on the 1.7.5 base `5a37566`;
merge resolution keeps the chunk builders and hash map index
with NUL-aware hashing/comparison, Json map slots beside the
bare flag, a linear find fallback for maps populated outside
put such as `Json.obj`, and index growth that fits
pre-populated maps): `make test` passes 138 tests.
`sh selfhost/check.sh` passes (lexer ok; parser 144 files
byte-identical to `gw ast`, 5 broken files rejected the same;
checker 229 cases agree with `gw check`; emit corpus 112
positive cases match `gw run` byte for byte, 31 negative
cases rejected clearly; emitter fixed point stage2.c ==
stage3.c at 2,442,724 bytes, stage1.c matching as well,
stage-3 probes 4/4). `sh selfhost/check-emit.sh` passes on
its own (112/31), `sh selfhost/check-wasm.sh` passes (14
cases match `gw wasm` byte for byte, 15 superset cases match
`gw run`, 5 rejected clearly), `sh selfhost/check-tools.sh`
passes (LSP diagnostics 120/120), and
`GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh` measures
emitter pass=43 reject=0 wrong=0 skip=5 of 43 measured
examples and checker agree=48 disagree=0. `sh
selfhost/check-gwc.sh` reaches the unified fixed point
(stage2.c == stage3.c, 4,026,853 bytes, stage1.c matching as
well) and B checks/builds/runs without Rust. Still a subset,
not 100% self-hosting, and producing the first `gwc` binary
still needs the Rust bootstrap; the current limits are the
ones in the 1.7.6 README entry. The lane records below fed
this merge.

Lane gw176-w (base 1.7.5 `5a37566`, not pushed): the C emitter
gains the full dynamic regex family over the embedded native
NFA/Pike core (emit-cases/72), runtime/const/format NUL strings
length-prefixed end to end (71), `Json.obj` and `{str: Json}`
with shared aliasing (70), and FFI concrete generic records
with scalar fields (73); generic FFI returns, non-scalar
generic fields, and interfaces reject clearly. The Wasm
backend gains rest parameters with spread, eager
async/spawn/await/channel, `sleep_ms`, a libc extern
whitelist, `std:queue`, and pure `std:http` helpers/router
(wasm-cases 24-28); network http, unknown externs, bytes
values, rest-fn values, and tcp builtins reject clearly.
Measured: `sh selfhost/check-wasm.sh` passes (14 positive,
15 superset, 5 reject) and `sh selfhost/check-emit.sh`
passes (112 positive cases match `gw run` exactly, 31
negative cases rejected clearly).

Measured 2026-12-31 on the merged 1.7.5 tree (lanes gw175-r,
gw175-s, gw175-t, gw175-u on the 1.7.4 base `c88fb58`, plus the
origin docs merge): `sh selfhost/check.sh` passes (lexer ok;
parser 145 files byte-identical to `gw ast`, 5 broken files
rejected the same; checker 229 cases agree with `gw check`;
emit corpus 108 positive cases match `gw run` byte for byte,
30 negative cases rejected clearly; emitter fixed point
stage2.c == stage3.c at 2,241,705 bytes, stage-3 probes 4/4).
`sh selfhost/check-wasm.sh` passes (14 cases match `gw wasm`
byte for byte, 10 superset cases match `gw run`, 5 rejected
clearly). `GW_PARITY_TIMEOUT=30 sh selfhost/measure-parity.sh`
measures emitter pass=43 reject=0 wrong=0 skip=5 of 43 measured
examples and checker agree=48 disagree=0 (at the default 10 s
per-step bound, `examples/ffi.gw` reference run alone takes
about 10 s and counts as a reference-timeout). `sh
selfhost/check-tools.sh` passes after rebuilding `./gw` from
the 1.7.5 Cargo version (LSP diagnostics 120/120), and `make
test` passes 138 tests. `sh selfhost/check-gwc.sh` reaches the unified fixed
point (stage2.c == stage3.c, 3,733,277 bytes, stage1.c matching
as well) in 17m44s total; one self-build stage measured about
13 minutes, past the old 600 s per-stage bound, so the default
bound in `check-gwc.sh`/`check-native.sh` is now 1800 s. After
the lane gw176-v string-builder/map-index work the same script
reaches the fixed point (3,798,348 bytes, stage1.c matching as
well) in about 5m53s under parallel load; emitting `gwc.gw`
alone measured 155 s before and 41 s after, checking it 111 s
before and 18 s after, same session. The 1800 s bound stays. The
lane measurements below are the per-lane records that fed this
merge; where a lane note says a gap is still open (variadic
parameters, git/registry pkg, the native backend, Wasm
generic/inherited/import refusals, 117/120 LSP diagnostics),
the sibling lane in this merge closed it, and the current
limits are the ones in the 1.7.5 README entry. Still a subset,
not 100% self-hosting, and producing the first `gwc` binary
still needs the Rust bootstrap.

Measured 2026-12-31 on lane gw175-r (base 1.7.4 `c88fb58`)
with `sh selfhost/measure-parity.sh`: emitter pass=43 reject=0
wrong=0 skip=5 of 43 measured examples (48 in total); checker
agree=48 disagree=0 of 48 examples. `foundations.gw`, the last
example reject on 1.7.4, now emits, compiles, and matches
`gw run` byte for byte. The 5 skips are the HTTPS client, the
two localhost HTTP servers, the SDL example, and `stdlib.gw`,
which emits, compiles, and runs but whose `std:log` line
carries a millisecond timestamp, so stdout can never match
byte for byte between two runs; the measured diff is the
timestamp alone. The `gc.gw` pass normalizes digits on its
first five lines, because arena byte counts and gc_stats
numbers are implementation-defined; its labels and final
saved-chain total match exactly. Emit corpus: 106 positive
cases match `gw run` byte for byte, 30 negative cases rejected
clearly (2 in emit-cases/reject/: a lazy regex quantifier and
a dynamic regex pattern; 28 in emit-cases/reject-invalid/);
`check-emit.sh` passes. Lane gw175-r added variadic parameters
and spread (plain, generic, method, async, and lambda rest
parameters; spread in calls and array literals), record
destructuring, `format()`, `unique`/`array_contains`/
`first_opt`/`last_opt`/`get_or`, str-in-str, the regex family
(`regex_find`/`find_all`/`split`/`replace`/`valid` plus a
wider `regex_match`) over a literal pattern transformed to
POSIX ERE with UTF-8 codepoint groups for dot and negated
classes, JSON values (`Json` type, parse/build/stringify and
the `json_get_*` family), base64/url/crc32/sha1/md5 and WIB
date helpers, `assert`/`assert_eq`, `std:http` inline
(`emit/std-http.gw`, copied exactly from `STD_HTTP`) over new
`tcp_*` builtins, FFI object records by value (fields in
ancestor-first order, no vtable; the returned object carries
its vtable), and length-prefixed NUL `str` literals: the byte
length is recorded in a registry beside the allocation and
concat/len/slice/contains/index/equality/print/bytes consult
it, so a NUL literal survives assignment and those operations;
a runtime-built NUL (for example from `chr(0)` joined into a
str, or a `const` NUL literal) is still outside the subset.
Lane gw174-n inlines the remaining pure `std:` source
modules into the emitter (`emit/std-sources.gw`, copied exactly
from the `STD_*` constants in `src/main.rs`: set, csv, hash,
fuzzy, stack, deque, dotenv, retry, validate, semver, cache,
heap, sql, plus their sibling modules config, log, ui, image,
audio, glob, graph, unionfind, bitset, roman, money, geo,
units, ratelimit, diff, bloom, trie), merging records, consts,
enums, interfaces/traits, and externs as well as functions,
with clear duplicate-name rejections; `std:sql` resolves
libsqlite3 through `dlopen` on the runtime soname instead of a
`-lsqlite3` link flag. Supporting emitter work: int bitwise
operators, float math builtins, `pad_start`/`pad_end`,
`input`, `read_bytes`/`write_bytes`, `bytes(chr(n))` keeping a
NUL byte, `sha256`/`hex`/`unhex`, `regex_match` for a literal
POSIX-ERE-compatible pattern subset with literal `i`/`m` flags
(anything else rejects clearly), and generic unification and
substitution through fn/result/optional/map/tuple types. Lane
gw174-q added the GC/arena builtins over the emitted
mark-sweep heap (after a thread has spawned, `gc_collect`
returns -1 and `arena_reset` refuses, since other threads'
stacks cannot be scanned), generic tuple/fn-type/map/optional/
result patterns, method type parameters, generic default
parameters, optional generic records with `?.` access, maps of
optional plain and generic records, float/bool throw/catch
payloads, bool/float channels, float match, and spawn closures
assigning captured variables through shared heap cells;
generic records inside tuple, fn, or array types are refused
clearly instead of emitting C that names a typedef before it
exists. Lane gw174-o widened the Wasm subset to records with
methods and field defaults, enums, `{str: V}` maps, optionals,
results, tuples, `match`, `if let` / `if ok`, `try`, `??`,
`?.`, destructuring lets, and closures; `check-wasm.sh` passes
with 14 positive cases matching `gw wasm` output byte for byte
under one host, 2 superset cases (string interpolation,
tuples/closures) matching `gw run`, and 7 reject cases refused
clearly (capture mutation, captured assignment, generic
record, inherited record, import, lambda without a return
annotation, string indexing). Lane gw174-p made `gwc lsp`
full: initialize with the Rust capabilities, diagnostics with
the Rust range, code, and message (the checker reports
`error: CODE@byte: message` over `Node.pos`), formatting,
hover, completion, definition, references, rename, document
symbols, and semantic tokens; measured against the Rust server
over the 120 `cases/*.gw` documents, 117 diagnostics match
exactly and the other 3 are `std:` import collisions that
`gwc` reports because it follows imports when checking a
document, where the Rust server checks the single document
only. `check-tools.sh` passes against `gw` (fmt, local-folder
pkg, and the full LSP session reply for reply). Lane gw175-s
(base 1.7.4 `c88fb58`, measured 2026-12-31) then widened the
Wasm backend past the Rust `gw wasm` subset: generic records
and functions monomorphized per instantiation (nested
generics, generic methods, explicit type arguments),
inheritance with interfaces and traits dispatched on a
concrete-type tag (print and equality follow the static
type, as natively; `?.` method calls dispatch statically,
also as natively), imports (local files and `pkg:` resolved
like the C emitter, the pure `std:` modules inlined from the
same sources, declarations filtered by reachability so an
unused out-of-subset std function cannot fail a program),
by-reference capture through heap cells (counter closures,
assignment after creation, per-iteration loop cells),
lambdas without a return annotation, character-indexed
string indexing and slicing (`len` counts characters, as
natively), array slicing, spread, comprehensions and
`sum`/`min`/`max` reduce generators, array concatenation,
and the `concat`/`clamp`/`min`/`max`/`substr`/`contains`/
`starts_with`/`ends_with`/`index_of`/`replace`/`split`/
`join`/`trim`/`upper`/`lower`/`sort`/`slice` builtins.
`check-wasm.sh` passes with the same 14 positive cases
matching `gw wasm` output byte for byte under one host, 10
superset cases matching `gw run` (the 2 above plus generic,
inheritance, std import, local import, capture mutation,
inferred lambda return, string index/slice, and
slice/spread/comprehension/concat), and 5 reject cases
refused clearly (async function, extern, the non-inlined
`std:queue` import, rest parameter, spawn/channel). Bounds
failures (array/string index, slice, `substr`) trap with
`unreachable` instead of the native runtime message, as
array indexing already did; `upper`/`lower` fold ASCII
only. `check.sh`
passes with parser AST byte-identical on 139 files and checker
agreement on 229 cases. Bootstrap stage 2 reaches the fixed
point: compiler A (built by the Rust `gw`) emits the emitter
source, compiler B built from that C emits it again, stage2.c
== stage3.c byte for byte (1,903,755 bytes), and stage1.c
matches stage2.c as well. Stage 3 probes pass 4/4 as-is files
(checker, driver, parser, lexer). The unified `gwc` fixed
point also holds with std inlining, tools, and Wasm merged in:
`check-gwc.sh` stage2.c == stage3.c byte for byte
(3,325,497 bytes), stage1.c matching as well, and compiler B
checks/builds/runs without Rust. The previous measurement, on
the merged 1.7.3 batch (base 1.7.2 `b483b88`), was emitter
pass=28 reject=16 wrong=0 skip=4 of 44 measured examples,
checker agree=48 disagree=0, an 84-positive / 42-negative emit
corpus, parser 120 files, and a `gwc` fixed point of 2,399,205
bytes. Still a subset, not 100% self-hosting: variadic
parameters, the `regex_match` subset boundary, the Wasm
refusals above, the 3/120 LSP diagnostic differences,
git/registry package sources, and the native backend and
runtime have no `.gw` counterpart, and producing the first
`gwc` binary still needs the Rust bootstrap. The tables below
are the older 1.6.7-era measurement and are kept as history,
not current state. Nothing in this file is a target or a
promise; every number here came from running the commands and
recording the exit code and first output line.

Lane gw175-t (on the 1.7.4 base above) closes three of the
listed gaps. `gwc pkg` covers git sources
(`[git+]URL[#REV[:SUBDIR]]`, shallow clone through `git`)
and the registry (`search`, `add NAME` against the
`GW_REGISTRY` index with hash check), twin-directory
compared against `gw` in `check-tools.sh` over a local
`file://` repository and index, including hash mismatch
and clone failure. `gwc lsp` diagnostics check the single
document alone (imports not followed, `std:` names not
registered), so all 120 `cases/*.gw` diagnostics match the
Rust server exactly. The emitter `regex_match` takes
dynamic pattern/text/flags and translates the native
syntax to POSIX ERE at runtime (`\d`-style classes,
non-capturing/named groups, lazy quantifiers, inline
`(?ims)` scoping, `\b`/`\B`, `\A`/`\z`, codepoint dot,
POSIX classes, non-ASCII literals and positive classes);
invalid pattern/flag is `false` like native, and the
remaining limits are a negated class with a non-ASCII
member and a class range expanding past 512 codepoints,
both `false` instead of matching. Emit corpus gains
`68-regex-match.gw`. Still a subset: the Wasm refusals above and those two
regex limits (variadic parameters and the native
backend/runtime are covered by the sibling lanes).

Lane gw175-u (native backend/runtime, base 1.7.4 `c88fb58`)
measured on the lab VPS: `gwc build` gained `--release`
(`-O3` + `-Wl,--gc-sections` + `-s`, flags after the file and
`-o` as in `gw build`), `--static` through `$GW_MUSL_CC`, a
probed musl-gcc, `$CC`, or `cc -static`, and a build/run
cache keyed by SHA-256 over the entry plus transitive
imports, mode, and cc (`GW_CACHE_DIR` / `GW_NO_CACHE=1` as
in `gw`). `sh selfhost/check-native.sh <old-gwc>` passed
with failing `gw`/`cargo`/`rustc` shims on `PATH`: the old
`gwc` built a new `gwc` from `gwc.gw`, the new one checked
its own source, a release build ran stripped, a repeat build
was `(cached)` with zero cc calls (counted through a `CC`
wrapper) while an imported-file edit, a corrupted entry, and
`GW_NO_CACHE=1` each rebuilt, the `gw-runtime` SHA-256
marker verified over the 184,609-byte emitted header, and
`--release --static` produced a statically linked, stripped
binary that ran. No musl toolchain is installed on the lab
box, so that static binary is static glibc (833,520 bytes
for a hello program against 42,808 for `gw --release` with
its pruned embedded musl runtime); the musl pathway itself
was exercised only with a fake `musl-gcc` shim delegating to
cc. The runtime is the `emit/*.gw` template text, verified
by the marker before cc runs, not `runtime/gw.c`;
`copy_file`/`make_dir`/`chmod_file`/`home_dir` joined the
emit subset (`emit-cases/69-file-builtins.gw`), and
`check-emit.sh` passed on its lane with 98 positive / 31
negative cases (108 / 30 after the merge).
Still not 100%: no embedded TinyCC/musl payload, no
`--target aarch64`, no default output name, FFI `--static`
depends on static archives for the linked libraries, and
producing the first `gwc` binary still needs the Rust stage
0 (after that, `check-native.sh` is the whole chain).

## Method

Emitter, per file in `examples/*.gw` (40 files):

1. `timeout 15 ./gw run selfhost/emit.gw -- FILE`
2. If that exits 0: `cc` the emitted C, run the binary, and compare stdout
   and exit code against `timeout 15 ./gw run FILE`.
3. A file counts as *pass* only if emit, `cc`, and the output comparison
   all succeed. A nonzero emit whose output contains `error: emit subset:`
   counts as *rejected (subset)*. Anything else counts as *wrong*.

Checker, per file in `examples/*.gw` plus `guide.gw` and `guide-mini.gw`
(42 files): `timeout 15 ./gw check FILE` against
`timeout 15 ./gw run selfhost/checker.gw -- FILE`. *Agree* means both exit
0 or both exit nonzero. The 10 negative cases in `selfhost/cases/*.gw`
were run the same way, with the extra condition that both messages contain
the core text in the matching `.txt` file.

Four examples were not executed under `gw run`, so no output comparison
exists for them; the emitter verdict was still recorded because emitting
only parses the file:

| File | Why it was not run |
| --- | --- |
| `examples/https.gw` | Fetches `https://example.com/` (external network) |
| `examples/stdlib2.gw` | Binds a localhost HTTP server on port 18923 |
| `examples/stdlib3.gw` | Binds a localhost HTTP server on port 18925 |
| `examples/ffi-sdl.gw` | Needs SDL2 and a display; headless dummy driver not assumed |

The other 36 examples all exit 0 under `gw run` (36/36).
`examples/stdlib.gw` takes about 12 s, almost all of it compile time for
its eight `std:` imports, so a 15 s timeout is tight for that one file.

`sh selfhost/check.sh` also passes on this tree: lexer fixture diff clean,
parser AST byte-identical on 57 files, 5 malformed files rejected by both
parsers, checker agreement on its curated 83 cases, and the two synthetic
emitter programs (fib/while/for-range, and the `str?` program) compile
with `cc` and match `gw run` output. Note the curated checker list in
`check.sh` covers 37 of the 40 examples; `wasm8.gw`, `wasm9.gw`, and
`wasm10.gw` are not in it, which is exactly where the disagreements below
sit.

## Numbers at a glance

| Measurement | Result |
| --- | --- |
| Emitter on `examples/*.gw`: pass (emit + `cc` + same output) | 0/40 |
| Emitter on `examples/*.gw`: rejected with `error: emit subset:` | 40/40 |
| Emitter on `examples/*.gw`: wrong (bad C, `cc` failure, output differs) | 0/40 |
| Emitter on the two synthetic programs in `check.sh` | 2/2 pass |
| Emitter on `selfhost/*.gw` (7 files incl. `fixture.gw`) | 0/7 pass, 7/7 rejected (subset) |
| Checker vs `gw check` on examples + guide (42 files) | 39/42 agree |
| Checker vs `gw check` on `examples/*.gw` alone | 37/40 agree |
| Checker vs `gw check` on `selfhost/cases/*.gw` (both reject, same core message) | 10/10 |
| Checker on selfhost entry files (`lexer`, `parser`, `checker`, `emit`, `fixture`) | 5/5 accept, same as `gw check` |
| Checker on selfhost libraries (`lexlib.gw`, `parselib.gw`) | accepts both; `gw check` rejects both (`E200 missing main function`), `gw check --lib` accepts both |
| Parser (`parser.gw`) vs `gw ast`, per `check.sh` | 57/57 byte-identical |

Reading of the emitter row: the subset boundary is honest on the example
corpus — nothing is silently miscompiled there, because nothing gets
through. The subset itself covers none of the examples yet.

## Emitter: first rejection per example

The emitter stops at the first construct outside its subset, so this table
shows the first blocker only; later blockers in the same file are masked.
Reasons below are English equivalents of the historical
measurement, with a gloss in the count table; current `emit.gw`
wording may differ in detail.

| First rejection reason | Gloss | Files |
| --- | --- | --- |
| `declaration import` | import declaration | 14 |
| `declaration record` | record declaration | 12 |
| `expression array` | array expression | 5 |
| `statement throw` | throw statement | 2 |
| `type [int]` | `[int]` type | 2 |
| `type fn() -> int` | function type | 1 |
| `return needs str` | return needs `str` | 1 |
| `declaration extern` | extern declaration | 1 |
| `declaration interface` | interface declaration | 1 |
| `string concat only with str (str? use ?? first)` | string concat needs `str` on both sides | 1 |

Per file, with the checker verdict from the next section folded in
(`agree` = checker and `gw check` both accept; all 42 files are accepted
by `gw check`):

| File | Emitter | Checker |
| --- | --- | --- |
| `examples/async.gw` | rejected: `statement throw` | agree |
| `examples/closure.gw` | rejected: `type fn() -> int` | agree |
| `examples/effects.gw` | rejected: `return needs str` | agree |
| `examples/exceptions.gw` | rejected: `statement throw` | agree |
| `examples/ffi-sdl.gw` | rejected: `declaration extern` | agree |
| `examples/ffi.gw` | rejected: `declaration record` | agree |
| `examples/foundations.gw` | rejected: `declaration import` | agree |
| `examples/gc.gw` | rejected: `declaration record` | agree |
| `examples/generics.gw` | rejected: `declaration record` | agree |
| `examples/https.gw` | rejected: `declaration import` | agree |
| `examples/inheritance.gw` | rejected: `declaration interface` | agree |
| `examples/schedule.gw` | rejected: `expression array` | agree |
| `examples/cashier.gw` | rejected: `string concat only with str (str? use ?? first)` | agree |
| `examples/student-grades.gw` | rejected: `expression array` | agree |
| `examples/ownership.gw` | rejected: `type [int]` | agree |
| `examples/recap.gw` | rejected: `type [int]` | agree |
| `examples/sqlite.gw` | rejected: `declaration import` | agree |
| `examples/stdlib.gw` | rejected: `declaration import` | agree |
| `examples/stdlib2.gw` | rejected: `declaration import` | agree |
| `examples/stdlib3.gw` | rejected: `declaration import` | agree |
| `examples/stdlib4.gw` | rejected: `declaration import` | agree |
| `examples/stdlib5.gw` | rejected: `declaration import` | agree |
| `examples/stdlib6.gw` | rejected: `declaration import` | agree |
| `examples/stdlib7.gw` | rejected: `declaration import` | agree |
| `examples/stdlib8.gw` | rejected: `declaration import` | agree |
| `examples/stdlib9.gw` | rejected: `declaration import` | agree |
| `examples/stdlib10.gw` | rejected: `declaration import` | agree |
| `examples/stdlib11.gw` | rejected: `declaration import` | agree |
| `examples/stock.gw` | rejected: `expression array` | agree |
| `examples/voucher.gw` | rejected: `expression array` | agree |
| `examples/wasm.gw` | rejected: `expression array` | agree |
| `examples/wasm2.gw` | rejected: `declaration record` | agree |
| `examples/wasm3.gw` | rejected: `declaration record` | agree |
| `examples/wasm4.gw` | rejected: `declaration record` | agree |
| `examples/wasm5.gw` | rejected: `declaration record` | agree |
| `examples/wasm6.gw` | rejected: `declaration record` | agree |
| `examples/wasm7.gw` | rejected: `declaration record` | agree |
| `examples/wasm8.gw` | rejected: `declaration record` | **disagree** (below) |
| `examples/wasm9.gw` | rejected: `declaration record` | **disagree** (below) |
| `examples/wasm10.gw` | rejected: `declaration record` | **disagree** (below) |
| `guide.gw` | rejected: `declaration record` | agree |
| `guide-mini.gw` | rejected: `declaration record` | agree |

Two first-rejection reasons deserve a note because they are not missing
features but type-tracking limits inside the current subset:

- `examples/effects.gw`: `fn load(path: str) needs fs -> str` returns
  `read_file(path)`. The emitter does not know `read_file` returns `str`,
  so its return check fires. The `needs` clause is never reached.
- `examples/cashier.gw`: `"Total: " + str(total)` — `str(...)` is a builtin
  call, and builtin calls carry no known return type in the emitter, so
  the concat check treats the right side as non-`str`.

### Emitter holes inside the current subset

Small probe programs that `gw run` accepts, fed through emit + `cc`.
These are the cases where the emitter neither passes nor rejects cleanly:

| Probe | `gw run` | Emitted C |
| --- | --- | --- |
| `let x = 1.5` then `print(x)` | `1.5` | prints `1` (declared `long long`, value truncated) |
| `print(1.5)` | `1.5` | prints `1` (`%lld` format for a double argument) |
| `print(len("hello"))` | `4` | `cc` link failure: call to undefined `len` |
| `print(substr("hello", 1, 3))` | `al` | `cc` link failure: undefined `substr` |
| `print(len(args()))`, `read_file(...)` | runs | `cc` link failure, same cause |
| Mutual recursion returning `str` (`a` calls `b` defined later) | runs | `cc` failure: no prototypes are emitted, so the forward call has no declaration |
| `let f = fn(x: int) -> int = x + 1` then `print(f(1))` | `2` | `cc` failure: lifted `__lambda_*` function assigned to a `long long` variable |
| `print(9223372036854775807 + 1)` | exits 1, `R001 integer overflow` | prints `-9223372036854775808`, exit 0 |
| `print(1 / 0)`, `print(1 % 0)` | exits 1, `R002 division by zero` | killed by SIGFPE (exit 136) |

Probes that behave correctly today: negative division/modulo signs match
C (`-7 / 2` is `-3`, `-7 % 2` is `-1` in both), `exit(3)` works because
the emitted call lands on libc `exit`, ternary string choice and string
equality work, and `const`, map literals, array literals, for-over-array,
record/field, and `try` are all rejected with a subset message.

The pattern behind the first five rows: the emitter tracks only
`int`/`bool`/`str`/`str?` for variables it has seen declared, and any call
it does not recognize is copied into the C output as a plain call. That is
why unknown builtins reach the linker instead of the subset error.

## Checker: where it disagrees

39/42 agree. The three disagreements are all false rejections of optional
elements inside array literals:

| File | `gw check` | `checker.gw` |
| --- | --- | --- |
| `examples/wasm8.gw` | accept | `error: array element: expected int, got none` |
| `examples/wasm9.gw` | accept | `error: array element: expected {str:int}, got none` |
| `examples/wasm10.gw` | accept | `error: array element: expected {str:float}, got none` |

Minimal reproductions, all accepted by `gw check` and rejected by
`checker.gw`:

```gw
let xs: [int?] = [1, none, 3]
record G { score: [int?] }
let g = G{score: [none, 4]}
let ys: [int?] = [1]
print(append(ys, none))
```

The common shape: an expected type (`[int?]`, a record field type, the
element type of `append`) is not propagated into the array literal, so the
literal is inferred from its non-`none` elements as `[int]` and `none`
then fails the element check. `let xs = [1, none]` without annotation is
rejected by both, so the fix is propagation of the expected type, not
accepting `none` in unannotated literals.

Probe programs where the checker accepts what `gw check` rejects
(false accepts; none of these occur in the example corpus):

| Probe | `gw check` | `checker.gw` |
| --- | --- | --- |
| `print(len(1))` | reject: `len` expects array/map/str/bytes/optional/tuple | accept |
| `print(substr("hello", "x", 2))` | reject: expected `int`, got `str` | accept |
| `let xs = [1]` then `print(append(xs, "a"))` | reject: append expected `int` | accept |
| `let xs = [1, 2]` then `print(xs.nosuchmethod())` | reject: cannot call method on `[int]` | accept |
| `const LIMIT: int = 10` then `let LIMIT = 3` | reject: name already in use | accept |
| Statement after `return` in a function body | reject: unreachable statement | accept |
| Library file with no `main` and no top-level code | reject: `E200 missing main function` | accept (matches `gw check --lib`) |

The first four share a cause stated in the `checker.gw` header: core
builtins are known by name but typed `unknown`, and methods on `unknown`
are not checked. `std:` imports are in better shape — their argument types
come from the signature table and are checked, as the `check.sh` cases for
`std:math`, `std:queue`, `std:heap`, and others show.

Other known checker divergences, already documented in `check.sh` or the
`checker.gw` header and re-confirmed here: an import cycle is rejected by
`checker.gw` but accepted by `gw check` (each file loaded once); a generic
function's type variable appears in error text as `T` where `gw check`
prints the instantiated type (verdict still agrees); match exhaustiveness
was then checked by neither (superseded in 2.0.9:
both checkers enforce it with E211).

One parser finding that the checker and emitter both inherit
from `parselib.gw`: a malformed `match` without `case` keywords,

```gw
enum Color { Red, Blue }
let w = Color.Red
match w { Color.Red => print("m") }
```

makes `parser.gw` (and therefore `checker.gw`) run past a 30 s timeout
with no output, where `gw check` reports a parse error immediately. A
plain truncated file (`let x =`) is rejected cleanly by both, so this is
specific to the match-parsing path not advancing on unexpected tokens.

## What the compiler itself uses

Bootstrap priority comes from the six compiler files — `lexer.gw`,
`lexlib.gw`, `parser.gw`, `parselib.gw`, `checker.gw`, `emit.gw` —
3,431 lines in total. Node-kind counts below are from `./gw ast` on those
six files; call counts likewise.

| Construct | Count in the six files | Emitter today |
| --- | --- | --- |
| `import` of a sibling `.gw` file | 5 (every entry file except `lexlib.gw`) | rejected |
| Record declarations | 6 (`Token`, `Node`, `Parser`, `Checker`, `Loader`, `EmitCtx`) | rejected |
| Field access | 791 | rejected (no field expression) |
| Assignment to a field (`p.i = ...`, compound included) | 76 of 375 assignments | rejected |
| Assignment to an index (`m[k] = ...`) | 24 of 375 assignments | rejected |
| Array literals | 61 | rejected |
| Map literals | 15 | rejected |
| Index expression (array, map, string) | 263 | rejected |
| Slice expression | 17 | rejected |
| `for` over array/field/call result | 89 of 90 `for` loops | rejected; only `for ... in range(...)` works, and the compiler uses that once |
| `in` operator | 13 | not handled |
| Record-typed parameters | 83 of 162 parameters (`Parser` 28, `Node` 27, `Checker` 17, `EmitCtx` 9, `Loader` 2) | rejected (`type Parser` etc.) |
| Array/map `let` annotations (`[str]`, `[Node]`, `{str:str}`, `[Token]`, `[bool]`) | 58 | rejected |
| Functions returning a record or array | 22 of 93 `returns` (`Node` 15, `Token` 3, `[str]` 2, `[Token]` 1, `[Node]` 1) | rejected |
| Builtin calls | 492 calls, 32 distinct names | copied verbatim into C; only `print`, `is_none`, and accidentally `exit` work |
| Float literal / `float(...)` call | 1 each, both in `parselib.gw` | silently truncated (see holes) |
| `const`, `enum`, `match`, `try`, `throw`, lambda, method call, `extern`, generics, optional types | 0 in the six files | various; not needed to compile the compiler |

The 32 builtins, by call count: `len` 135, `append` 65, `substr` 48,
`str` 33, `map_has` 33, `starts_with` 31, `join` 22, `split` 21,
`index_of` 20, `print` 12, `replace` 9, `bytes` 8, `ends_with` 8,
`exit` 6, `args` 4, `read_file` 4, `slice` 4, `path_join` 4,
`path_dirname` 3, `is_file` 3, `map_del` 3, `write_str` 2, `int` 2,
`concat` 2, `path_clean` 2, `path_basename` 2, `float` 1, `repeat` 1,
`path_is_absolute` 1, `cwd` 1, `array_index` 1, `range` 1.

Record semantics the emitter has to match: `Parser`, `Checker`, and
`EmitCtx` are passed into functions and mutated through fields
(`p.i += 1`, `ctx.str_vars[name] = true`), and the caller observes the
mutation. A C struct passed by value would break that; records need
heap allocation and pointer passing. `Node` is recursive
(`kids: [Node]`), and arrays are replaced rather than mutated in place
(`toks = append(toks, ...)`), which fits a `{len, cap, data}` value type
with copy-on-append. Nothing in the six files needs a freeing GC for a
single compiler run; leaking arena-style is a legitimate first step, as
long as it is written down as such.

## Gaps in priority order

### Emitter

1. **Close the silent holes in the current subset.** Reject (or correctly
   emit) float literals and float-valued expressions; reject calls to
   names that are neither declared functions nor a known builtin with a
   known lowering; emit prototypes for all declared functions before any
   body so forward and mutual references compile; decide overflow and
   division-by-zero semantics (checked arithmetic matching `R001`/`R002`,
   or an explicitly documented divergence). Until this is done, "rejected
   or correct" is only true on the example corpus, not in general.
2. **Multi-file imports.** Inline relative `.gw` imports transitively,
   each file once, the way `checker.gw` already loads them. This is the
   first blocker for 14 examples and for every selfhost entry file except
   `lexlib.gw`. Bootstrap per entry point (`lexer`, `parser`, `checker`,
   `emit` as separate binaries sharing `lexlib`/`parselib`): the six
   files contain four `main` functions, so one merged program is the
   wrong unit.
3. **Records.** Declaration, literal, field read, field assignment,
   record-typed parameters and returns, recursive records. First blocker
   for 12 examples; 791 field accesses in the compiler itself.
4. **Arrays.** Literals, index, slice, `len`, `append`, for-over-array,
   array-typed `let`/parameters/returns, element types `str`, `int`,
   `bool`, `Token`, `Node`. First blocker for 5 examples directly and
   present in nearly every other one behind import/record.
5. **Maps** `{str: str}` and `{str: bool}`: literal, index read/write,
   `map_has`, `map_del`. The checker's and emitter's own state is maps.
6. **Builtin runtime.** Lower the 32 builtins above to a small C runtime
   shipped with the emitted code, with byte-oriented string semantics
   matching the Rust compiler (`substr`, `index_of`, `bytes`, `slice`).
   String builtins also fix the `cashier.gw`/`effects.gw` class of false
   rejections, because `str(...)` and `read_file(...)` gain known return
   types. `args`, `read_file`, `write_str`, `is_file`, `cwd`, and the
   `path_*` group are the OS surface; the rest is pure string/container
   work.
7. **Remaining statements the compiler uses:** `for` over a value (89
   loops), `in` (13), compound assignment to field/index targets,
   index assignment. Break/continue/while/ternary already work.
8. **Example-corpus features the compiler does not use**, in
   first-blocker order after the items above: `throw`/`try`/`catch`
   (2 examples), function types and closures with captures
   (`closure.gw`), `extern` FFI (`ffi.gw`, `ffi-sdl.gw`), `interface`/
   inheritance (`inheritance.gw`), effects `needs`/`provide`
   (`effects.gw`), ownership `move`/`borrow` (`ownership.gw`), generics
   (`generics.gw`), `std:` imports (the 11 `stdlib*.gw` files plus
   `foundations`, `sqlite`, `https` — these need the std library itself
   emitted or linked, a separate decision from relative imports), and
   printing of arrays/records/floats/optionals in native format.

### Checker

1. **Propagate expected types into array literals** so `[int?]` literals
   containing `none` check, including record fields and `append`. This is
   the only disagreement on the 42-file corpus (wasm8/9/10) and the only
   reason the curated `check.sh` list and the full corpus differ.
2. **Type the core builtins** the compiler itself calls — at minimum
   `len`, `append`, `substr`, `str`, `split`, `join`, `index_of`,
   `starts_with`, `ends_with`, `map_has`, `map_del` — with argument and
   return types, the way `std:` signatures are already tabled. Today
   `checker.gw` accepting its own source proves nothing about its 492
   builtin calls.
3. **Reject unknown methods on known receiver types** instead of treating
   the result as `unknown`.
4. **Name-collision and unreachable-statement checks** (`let` shadowing a
   `const`, code after `return`), matching `E204`/`E210`.
5. **A `--lib` mode** so library files are an explicit choice rather than
   silent acceptance; until then, "checker accepts" and "`gw check`
   accepts" differ for any file without `main`.
6. **Parser progress guarantee** in `parselib.gw`: every parse loop must
   consume a token or return an error node. The malformed-`match` hang
   above is the known instance; a fuzz pass over truncated example files
   would find its siblings.

## Bootstrap sequence

Each step has a check that can fail; a step is done when its check passes,
not when the code is written.

1. **Harden the subset** (emitter gap 1). Check: the nine probe programs
   in the holes table each either match `gw run` output or exit with
   `error: emit subset:`; the two `check.sh` synthetic programs still pass.
2. **Imports + prototypes** (emitter gap 2). Check: a two-file program
   where the entry file calls a function from an imported file, and the
   imported file calls back, emits, compiles, and matches `gw run`.
3. **Records, arrays, maps, builtins, for-over-value** (emitter gaps
   3–7), in that order, since each is exercised by the previous one's
   test programs. Check after each: the corresponding first-blocker
   examples move from *rejected* to the next blocker or to *pass*, and
   the count table at the top of this file is re-measured.
4. **Emit the lexer entry point** (`lexer.gw` + `lexlib.gw`): smallest
   complete compiler piece, records and arrays but no maps. Check: the
   compiled binary tokenizes `selfhost/fixture.gw` byte-identically to
   `fixture-tokens.txt` and tokenizes all six compiler files without
   error.
5. **Emit the parser entry point** (`parser.gw` + `parselib.gw` +
   `lexlib.gw`). Check: its AST output is byte-identical to `gw ast` on
   the same 57 files `check.sh` uses.
6. **Emit the checker entry point** (`checker.gw` + `parselib.gw` +
   `lexlib.gw`), after checker gaps 1–2 so the gate means something.
   Check: agreement with `gw check` on the 42-file corpus is 42/42, and
   `selfhost/cases/` stays 10/10, run through the compiled checker.
7. **Emit the emitter entry point** (`emit.gw` + `parselib.gw` +
   `lexlib.gw`) using the Rust-hosted emitter. Check: the resulting
   binary emits C for the `check.sh` synthetic programs that compiles and
   matches `gw run`.
8. **Fixed point.** Use the step-7 binary to emit `emit.gw` again.
   Check: second-generation C is byte-identical to first-generation C,
   or every diff is explained; the second-generation binary passes the
   step-7 check. At that point the emitter no longer needs the Rust
   compiler to rebuild itself, and the same fixed-point check applies to
   lexer, parser, and checker binaries from steps 4–6.
9. **Widen to the example corpus** (emitter gap 8, checker gaps 3–5),
   re-measuring the top table after each feature. The `std:` decision —
   emit the std library from source, link a prebuilt runtime, or keep
   `std:` programs on the Rust compiler — is made here, with the
   14 import-blocked examples as the test set.
