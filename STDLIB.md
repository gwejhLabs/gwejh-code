# Gwejh Code standard library reference

Reference for Gwejh Code 0.12, verified against the `gw` 0.10.0 binary
and the compiler/runtime sources (`src/check.rs`, `runtime/gw.h`,
`src/main.rs` for the `std:` modules). Every core builtin is listed
below with its exact signature. Run `gw guide` for a runnable syntax
summary, and see `TUTORIAL.md` (English) / `TUTORIAL.id.md` (Indonesian) to learn the
language step by step.

## Conventions

- Core builtins need no import. Built-in modules are imported with
  `import "std:name"`; they are written in Gwejh Code itself and
  versioned with the compiler.
- Types: `int` (signed 64-bit), `float` (64-bit), `bool`, `str`
  (UTF-8), `bytes`, `[T]` array, `{str: T}` map, records, `T?`
  optional, `T!` result (`ok`/`err`), tuples `(A, B)`, `void`.
- Arrays and strings are immutable: functions return new values.
  Records and maps are shared references: mutation is visible
  through every alias.
- Recoverable failures use a wrapper instead of aborting: `[T]`
  with one element on success and `[]` on failure (decrypt,
  compression, JSON parse, base64 decode, ...), `T?` with `none`
  (file size, date parse), or `T!` with `err("...")` (the `std:`
  HTTP helpers). Plain variants such as `int("x")` or
  `read_file(missing)` abort with a located runtime error.
- `int` and `float` never mix implicitly; convert with `int(x)` /
  `float(x)`.

## Core: output, conversion, sequences

| Function | Description |
| --- | --- |
| `print(values...) -> void` | Print one or more values separated by a space, plus a newline. Works structurally on arrays, maps, records, optionals (`some(9)` / `none`), results, and enums. |
| `write_str(text: str) -> void` | Print text without a trailing newline. |
| `len(x) -> int` | Code points for `str` (O(1), cached), bytes for `bytes`, elements for `[T]`, entries for `{str: T}`, 0/1 for `T?`, arity for a tuple. |
| `str(x) -> str` | Convert any value to text, same rendering as `print`. |
| `int(x) -> int` | From `str` (aborts if not a plain integer), `float` (truncates toward zero), `bool` (1/0), or an enum (its index). |
| `float(x) -> float` | From `int`, `str` (aborts if invalid), or `bool`. |
| `bool(x) -> bool` | From `str` (`"true"`/`"false"` only, aborts otherwise), `int`, or `float` (nonzero is true). |
| `bytes(text: str) -> bytes` | UTF-8 bytes of a string. `str(bytes)` converts back. |
| `hex(data: bytes) -> str` | Lowercase hex encoding. |
| `unhex(text: str) -> bytes` | Decode hex; aborts (`R008`) on invalid input. |
| `range(end: int) -> [int]` | `0 .. end-1`, computed lazily; empty when `end <= 0`. |
| `range(start: int, end: int) -> [int]` | `start .. end-1`; ascending only, end excluded. |
| `sum(xs: [int]) -> int` / `sum(xs: [float]) -> float` | Total; `0` / `0.0` for an empty sequence. Also accepts a reduction: `sum(x * x for x in xs if x > 0)`. |
| `min(xs) -> int\|float`, `max(xs) -> int\|float` | Smallest/largest element or reduction value; aborts on an empty sequence. |
| `min(a, b)`, `max(a, b)` | Smaller/larger of two `int` or two `float` values. |
| `cumsum(xs: [int]) -> [int]` / `cumsum(xs: [float]) -> [float]` | Running totals, same length as the input. |
| `append(xs: [T], value: T) -> [T]` | New array with `value` at the end; the original is unchanged. |
| `append(data: bytes, byte: int) -> bytes` | New bytes with one byte appended. |
| `slice(xs: [T], start: int, end: int) -> [T]` | Elements `start .. end-1`. Same for `bytes`. Syntax form: `xs[start:end]`, `xs[start:]`, also on `str`. |
| `type_name(x) -> str` | Static type name, e.g. `"int"`, `"[int]"`, `"str"`. |
| `format(template, args...) -> str` | Positional formatting; the template must be a string literal. `{}` takes the next argument, `{0}`/`{1}` pick by index, `{{` and `}}` are literal braces. For dynamic text use `"${x}"` interpolation. |

## Text

All text functions are byte-oriented for ASCII case/whitespace and
leave UTF-8 bytes untouched where noted. Indexes count Unicode code
points unless stated otherwise.

| Function | Description |
| --- | --- |
| `contains(text: str, part: str) -> bool` | True when `part` occurs in `text`. Also `part in text`. |
| `starts_with(text: str, prefix: str) -> bool` | Prefix test. |
| `ends_with(text: str, suffix: str) -> bool` | Suffix test. |
| `index_of(text: str, part: str) -> int` | Code-point index of the first occurrence, `-1` when absent. |
| `substr(text: str, start: int, end: int) -> str` | Code points `start .. end-1` (end exclusive), like `text[start:end]`. |
| `split(text: str, sep: str) -> [str]` | Split on every `sep`, keeping empty parts: `split("a,,b", ",")` is `["a", "", "b"]`. Empty `sep` gives `[]`. |
| `split_ws(text: str) -> [str]` | Split on runs of ASCII whitespace, dropping empties; for parsing commands. |
| `join(parts: [str], sep: str) -> str` | Join with `sep` between parts. |
| `trim(text: str) -> str` | Strip ASCII whitespace (`" \t\r\n\v\f"`) from both ends. |
| `trim_start(text: str) -> str` / `trim_end(text: str) -> str` | Strip ASCII whitespace from one end. |
| `lower(text: str) -> str` / `upper(text: str) -> str` | ASCII-only case conversion; UTF-8 bytes pass through. |
| `replace(text: str, from: str, to: str) -> str` | Replace every non-overlapping occurrence, left to right. |
| `repeat(text: str, n: int) -> str` | `text` repeated `n` times; aborts when `n < 0` or the result is too large. |
| `pad_start(text: str, width: int, fill: str) -> str` | Pad on the left with `fill` until `width` code points; no truncation. |
| `pad_end(text: str, width: int, fill: str) -> str` | Pad on the right. |
| `count_substr(text: str, part: str) -> int` | Non-overlapping occurrences; empty `part` counts 0. |
| `parse_int_try(text: str) -> [int]` | `[value]` or `[]`. Optional sign, no spaces, whole text must be the number. |
| `parse_float_try(text: str) -> [float]` | `[value]` or `[]`. Rejects spaces and written `inf`/`nan`. |

## Regex (anti-ReDoS)

Thompson NFA + Pike VM: no backtracking, so patterns like `(a+)+$`
cannot hang the program. Backreferences and lookaround are rejected.
An invalid pattern never aborts: results are `false` / `[]` /
unchanged text. Check first with `regex_valid` when it matters.
The optional last argument is flags: any combination of `"i"`
(case-insensitive), `"m"` (`^`/`$` per line), `"s"` (`.` matches
newline).

| Function | Description |
| --- | --- |
| `regex_match(pattern: str, text: str [, flags: str]) -> bool` | True when the pattern matches anywhere in `text`. |
| `regex_find(pattern: str, text: str [, flags: str]) -> [str]` | `[]` for no match, else `[full, group1, ...]`; a group that did not participate is `""`. |
| `regex_find_all(pattern: str, text: str [, flags: str]) -> [[str]]` | One `[full, group1, ...]` per match. |
| `regex_replace(pattern: str, text: str, replacement: str [, flags: str]) -> str` | Replace every match. |
| `regex_split(pattern: str, text: str [, flags: str]) -> [str]` | Split `text` on matches. |
| `regex_valid(pattern: str [, flags: str]) -> [str]` | `[]` when valid, else `[error message]`. |

## Arrays

| Function | Description |
| --- | --- |
| `sort(xs: [T]) -> [T]` | New array, ascending, stable. `T` must be `int`, `float`, `str`, `bool`, or an enum. |
| `reverse(xs: [T]) -> [T]` | New array in reverse order. |
| `unique(xs: [T]) -> [T]` | New array without duplicates; first occurrence wins. |
| `shuffle(xs: [T]) -> [T]` | New array in random order (cryptographic randomness). |
| `concat(a: [T], b: [T]) -> [T]` | New array with `b` after `a`. Also `a + b` for arrays and `bytes`. |
| `array_contains(xs: [T], value: T) -> bool` | Membership test; also `value in xs`. |
| `array_index(xs: [T], value: T) -> int` | Index of the first equal element, `-1` when absent. |
| `first_opt(xs: [T]) -> T?` | First element, or `none` when empty. |
| `last_opt(xs: [T]) -> T?` | Last element, or `none` when empty. |
| `get_or(xs: [T], index: int, fallback: T) -> T` | Element at `index`, or `fallback` when out of range (including negative). |
| `choice(xs: [T]) -> T` | One random element. Fails at runtime on an empty array. |

Comprehensions cover mapping and filtering:
`[x * 2 for x in xs if x > 1]`.

## Maps

Maps are `{str: T}`, insertion-ordered, and shared by reference.
`m[key]` reads (missing key aborts with `R009`), `m[key] = value`
inserts or replaces, `for k in m` iterates a snapshot of the keys
in insertion order.

| Function | Description |
| --- | --- |
| `map_has(m: {str: T}, key: str) -> bool` | True when `key` is present. |
| `map_get(m: {str: T}, key: str, fallback: T) -> T` | Value for `key`, or `fallback` when absent. |
| `map_keys(m: {str: T}) -> [str]` | Keys in insertion order. |
| `map_values(m: {str: T}) -> [T]` | Values in insertion order. |
| `map_del(m: {str: T}, key: str) -> bool` | Remove `key`; true when it existed. |
| `map_clear(m: {str: T}) -> bool` | Remove every entry (visible through aliases); returns true. |
| `map_merge(a: {str: T}, b: {str: T}) -> {str: T}` | New map with `a` then `b`; on duplicate keys `b` wins. Neither input changes. |

## Optional and result helpers

| Function | Description |
| --- | --- |
| `is_none(x: T?) -> bool` / `is_none(x: T!) -> bool` | True for `none`, or for an `err` result. |
| `unwrap_or(x: T?, fallback: T) -> T` / `unwrap_or(x: T!, fallback: T) -> T` | The wrapped value, or `fallback`. Syntax forms: `x ?? fallback`, `x?.field`, `if let v = x { ... }`, `if ok v = r { ... }`, and `try expr` inside a `-> T!` function. |

## Math and random

Float domain errors produce `nan`/`inf` (IEEE), never an abort.

| Function | Description |
| --- | --- |
| `floor(x: float) -> float` / `ceil(x: float) -> float` | Round down / up to an integral float. |
| `round(x: float) -> float` | Round half away from zero. |
| `trunc(x: float) -> float` | Drop the fraction (toward zero). |
| `sqrt(x: float) -> float` | Square root; `nan` for negative input. |
| `pow(x: float, y: float) -> float` | `x` raised to `y`. |
| `log(x: float) -> float` / `log10(x: float) -> float` | Natural / base-10 logarithm. |
| `exp(x: float) -> float` | e raised to `x`. |
| `sin(x: float) -> float`, `cos(x: float) -> float`, `tan(x: float) -> float` | Trigonometry, radians. |
| `asin(x: float) -> float`, `acos(x: float) -> float`, `atan(x: float) -> float` | Inverse trigonometry. |
| `atan2(y: float, x: float) -> float` | Angle of the point `(x, y)`. |
| `hypot(x: float, y: float) -> float` | `sqrt(x*x + y*y)` without overflow. |
| `abs(x: int) -> int` / `abs(x: float) -> float` | Absolute value, same type as the input. |
| `sign(x: int) -> int` / `sign(x: float) -> float` | `-1`, `0`, or `1` in the input type. |
| `clamp(x, lo, hi)` | `x` limited to `lo .. hi`; all three `int` or all three `float`. |
| `gcd(a: int, b: int) -> int` | Greatest common divisor, always `>= 0`; `gcd(0, 0)` is `0`. |
| `pi() -> float` / `e() -> float` | The constants π and e. |
| `is_nan(x: float) -> bool` / `is_inf(x: float) -> bool` / `is_finite(x: float) -> bool` | Float classification. |
| `rand_int(lo: int, hi: int) -> int` | Cryptographic random integer, both ends inclusive (`rand_int(1, 6)` is a die). Aborts when `lo > hi`. |
| `rand_float() -> float` | Cryptographic random float in `[0, 1)`. |
| `rand_bytes(n: int) -> bytes` | `n` cryptographic random bytes. |

## Date and time

WIB is UTC+7. Epoch values below say explicitly whether they are
seconds or milliseconds.

| Function | Description |
| --- | --- |
| `now() -> int` | Current epoch time in **seconds**. |
| `wall_ms() -> int` | Current epoch time in **milliseconds**. |
| `now_ms() -> int` | Monotonic milliseconds for deadlines/timers; not wall time. |
| `sleep_ms(n: int) -> void` | Sleep `n` milliseconds. Inside a spawn/async task this suspends the task on the M:N scheduler timer instead of blocking its worker thread; on the main thread it sleeps the thread. |
| `yield_now() -> void` | Inside a spawn/async task, requeue it behind other runnable tasks on the M:N scheduler (worker pool: online CPUs clamped to 2..8, or `GW_WORKERS=1..64`); on the main thread, `sched_yield`. `await`, channel `recv`/`recv_timeout`/`select_recv`, and `future.wait(ms)` inside a task likewise suspend it instead of blocking its worker, so no manual `select_recv` polling is needed; see `examples/scheduler.gw`. Stage 2: a task whose slice (`GW_TASK_SLICE_MS`, default 5, `0` disables) expires while another task is queued is yielded at loop back-edges and function entry (cooperative safe points, not async-signal preemption); blocking builtins in a task (tcp accept/recv/send/connect/poll/recv_timeout/connect_timeout/reactor_wait, `fd_poll`, file read/write/copy/list, `input`, `read_key`, `run_cmd`, `https_request`) run on a helper thread while the task suspends; and a main thread blocked indefinitely with nothing able to wake it fails `R013` deadlock instead of hanging (disabled once an `extern`/foreign thread exists). |
| `select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)` | Wait on several `Channel[T]` with one element type in one call. Returns `(index, value)` for the channel a value came from (scan order when several are ready), `(-1, none)` on timeout (`0` polls, negative waits forever), and throws `recv on closed channel` when every channel is closed and drained. Wakes on any send/close; never polls. |
| `format_wib(ms: int) -> str` | Epoch milliseconds as `"1970-01-01 07:00:00 WIB"`. `format_utc7(ms)` is an English alias with identical output. |
| `date_parts(ms: int) -> [int]` | Epoch milliseconds in WIB as `[year, month, day, hour, minute, second, weekday]`, weekday `0` = Sunday. |
| `parse_date(text: str) -> int?` | Parse `"2026-12-29 23:00:00"` as WIB, giving epoch **milliseconds**, or `none` when invalid. |
| `epoch_from_parts(year, month, day, hour, minute, second, offset_min: int) -> [int]` | `[epoch seconds]` for a real calendar date at a fixed UTC offset in minutes (WIB = `420`), or `[]` when invalid. |
| `iso8601(epoch_sec: int, offset_min: int) -> [str]` | `["2026-12-29T23:00:00+07:00"]`, or `[]` when the year is outside 1..9999. |
| `duration_str(seconds: int) -> str` | `"1d 01:01:01"`, `"00:01:01"`, `"-00:01:30"`. |

## JSON

Two levels: quick getters on JSON text, and a dynamic `Json` record
for building and walking documents. `Json` kinds: `0` null, `1`
bool, `2` int, `3` float, `4` str, `5` array, `6` object. Parsing
is strict and bounded (input size, depth, node count); duplicate
keys keep the last value.

| Function | Description |
| --- | --- |
| `json_valid(text: str) -> bool` | True when `text` is one well-formed JSON document. |
| `json_get_str(text: str, key: str, fallback: str) -> str` | String field of a JSON object, else `fallback`. |
| `json_get_int(text: str, key: str, fallback: int) -> int` | Integer field, else `fallback`. |
| `json_get_float(text: str, key: str, fallback: float) -> float` | Float field, else `fallback`. |
| `json_get_bool(text: str, key: str, fallback: bool) -> bool` | Bool field, else `fallback`. |
| `json_keys(text: str) -> [str]` | Object keys in insertion order; `[]` for non-objects and invalid text. |
| `json_len(text: str) -> int` | Elements of a JSON array/object; `-1` for invalid text. |
| `json_escape(text: str) -> str` | The text as a quoted, escaped JSON string, e.g. `"a\"b"`. |
| `json_stringify(x) -> str` | JSON text for a `Json` value, map, array, or scalar. A plain record becomes a JSON string of its printed form, so build structured documents with the `json_*` builders below. |
| `json_parse(text: str) -> [Json]` | `[document]` or `[]` when invalid or over the safety limits. |
| `json_null() -> Json`, `json_bool(v: bool) -> Json`, `json_int(v: int) -> Json`, `json_float(v: float) -> Json`, `json_str(v: str) -> Json` | Scalar `Json` builders. |
| `json_array() -> Json` / `json_object() -> Json` | Empty array/object builders. |
| `json_push(arr: Json, value: Json) -> bool` | Append to a JSON array; false when `arr` is not an array. |
| `json_set(obj: Json, key: str, value: Json) -> bool` | Set a field on a JSON object; false when `obj` is not an object. |
| `json_kind(j: Json) -> int` | Kind code `0..6` as listed above. |
| `json_get(obj: Json, key: str) -> [Json]` | `[field]` or `[]` when not an object or the key is absent. |
| `json_at(arr: Json, index: int) -> [Json]` | `[element]` or `[]` when not an array or out of range. |
| `json_as_str_or(j: Json, fallback: str) -> str` | The string value, else `fallback`. |
| `json_as_int_or(j: Json, fallback: int) -> int` | The int value (a float truncates toward zero when it fits), else `fallback`. |
| `json_as_float_or(j: Json, fallback: float) -> float` | The float value (an int widens), else `fallback`. |
| `json_as_bool_or(j: Json, fallback: bool) -> bool` | The bool value, else `fallback`. |

## Encoding, crypto, compression

| Function | Description |
| --- | --- |
| `base64_encode(data: bytes) -> str` | Standard base64 with padding. |
| `base64_decode(text: str) -> [bytes]` | `[decoded]` or `[]` on invalid input. |
| `url_encode(text: str) -> str` | Percent-encode everything except unreserved characters. |
| `url_decode(text: str) -> str` | Decode `%XX`; an invalid `%` sequence is left as-is. |
| `crc32(data: bytes) -> int` | CRC-32 checksum as an unsigned value in an `int`. |
| `sha1(data: bytes) -> str` | SHA-1 digest as hex text. |
| `md5(data: bytes) -> str` | MD5 digest as hex text. |
| `sha256(data: bytes) -> bytes` | SHA-256 digest, 32 bytes. |
| `sha512(data: bytes) -> bytes` | SHA-512 digest, 64 bytes. |
| `hmac_sha256(key: bytes, data: bytes) -> bytes` | HMAC-SHA-256, 32 bytes. |
| `hkdf_sha256(ikm: bytes, salt: bytes, info: bytes, length: int) -> bytes` | HKDF-SHA-256 key derivation of `length` bytes. |
| `aes_gcm_encrypt(key: bytes, nonce: bytes, plain: bytes, aad: bytes) -> bytes` | AES-GCM ciphertext with the 16-byte tag appended. |
| `aes_gcm_decrypt(key: bytes, nonce: bytes, cipher: bytes, aad: bytes) -> bytes` | Plaintext; aborts on authentication failure. |
| `aes_gcm_decrypt_try(key: bytes, nonce: bytes, cipher: bytes, aad: bytes) -> [bytes]` | `[plaintext]` or `[]` on any failure; never aborts on bad data. |
| `aes_cbc_encrypt(key: bytes, iv: bytes, plain: bytes) -> bytes` | AES-CBC with PKCS7 padding. |
| `aes_cbc_decrypt(key: bytes, iv: bytes, cipher: bytes) -> bytes` | Plaintext; aborts on bad padding. |
| `aes_cbc_decrypt_try(key: bytes, iv: bytes, cipher: bytes) -> [bytes]` | `[plaintext]` or `[]` on any failure. |
| `x25519_secret() -> bytes` | New random X25519 secret key, 32 bytes. |
| `x25519_public(secret: bytes) -> bytes` | Public key for a secret, 32 bytes. |
| `x25519_shared(secret: bytes, public: bytes) -> bytes` | Shared secret, 32 bytes. |
| `zlib_compress(data: bytes [, level: int]) -> [bytes]` | `[compressed]` or `[]`; level `0..9`, default `6`. |
| `zlib_decompress(data: bytes [, max_output: int]) -> [bytes]` | `[plain]` or `[]` on corrupt data or when the output would exceed `max_output` (default 64 MiB). State the cap explicitly for untrusted input: it is the anti zip-bomb bound. |
| `gzip_compress(data: bytes [, level: int]) -> [bytes]` | Like `zlib_compress`, gzip container, deterministic header. |
| `gzip_decompress(data: bytes [, max_output: int]) -> [bytes]` | Like `zlib_decompress`, gzip container, multi-member accepted. |

## Files, paths, environment, process

| Function | Description |
| --- | --- |
| `args() -> [str]` | Program arguments after `--`: `gw run file.gw -- a b` gives `["a", "b"]`. |
| `input() -> str` | Read one line from stdin (no prompt argument). |
| `env(name: str) -> str` | Environment variable, `""` when unset. |
| `env_get(name: str, fallback: str) -> str` | Environment variable or `fallback`. |
| `env_has(name: str) -> bool` | True when the variable is set. |
| `env_set(name: str, value: str) -> bool` | Set a variable for this process and its children. |
| `exit(code: int) -> void` | End the program with an exit code. |
| `exists(path: str) -> bool` | True when the path exists. |
| `read_file(path: str) -> str` | Whole file as text; aborts (`R007`) when it cannot be read. Check `exists` first for optional files. |
| `write_file(path: str, text: str) -> bool` | Write/overwrite text; false on failure. |
| `append_file(path: str, text: str) -> bool` | Append text, creating the file if needed. |
| `read_bytes(path: str) -> bytes` | Whole file as bytes; aborts when it cannot be read. |
| `write_bytes(path: str, data: bytes) -> bool` | Write/overwrite bytes; false on failure. |
| `write_file_atomic(path: str, text: str, mode: int) -> bool` | Write via a temp file in the same directory, fsync, chmod to `mode` (e.g. `0o600`), rename over the target. Readers never see a half-written file. |
| `write_bytes_atomic(path: str, data: bytes, mode: int) -> bool` | Atomic write for bytes. |
| `chmod_file(path: str, mode: int) -> bool` | Set permission bits. |
| `file_mode(path: str) -> int` | Permission bits (e.g. `384` for `0o600`), `-1` when missing. |
| `rename_file(from: str, to: str) -> bool` | Rename/move a file. |
| `delete_file(path: str) -> bool` | Delete a file; false when it did not exist or failed. |
| `copy_file(from: str, to: str) -> bool` | Copy a file. |
| `make_dir(path: str) -> bool` | Create a directory including parents. |
| `list_dir(path: str) -> [str]` | Entry names in a directory; `[]` when it cannot be read. |
| `is_dir(path: str) -> bool` / `is_file(path: str) -> bool` | Path type tests. |
| `file_size(path: str) -> int?` | Size in bytes, or `none` when missing. |
| `path_join(a: str, b: str) -> str` | Join path parts lexically; an absolute `b` replaces `a`. |
| `path_basename(path: str) -> str` | Last component: `"/a/b.txt"` gives `"b.txt"`. |
| `path_dirname(path: str) -> str` | Parent part: `"/a/b.txt"` gives `"/a"`, `"b.txt"` gives `"."`. |
| `path_extname(path: str) -> str` | Extension with dot: `"a.tar.gz"` gives `".gz"`. |
| `path_stem(path: str) -> str` | Basename without extension: `"a/b.txt"` gives `"b"`. |
| `path_clean(path: str) -> str` | Lexically normalize `.` and `..`; does not resolve symlinks, so it is not a sandbox by itself. |
| `path_is_absolute(path: str) -> bool` | True for paths starting with `/`. |
| `path_is_within(base: str, path: str) -> bool` | Lexical containment test after cleaning; pair with `path_clean` before serving files. |
| `cwd() -> str` / `home_dir() -> str` / `temp_dir() -> str` | Current directory, home directory, temp directory. |
| `run_cmd(argv: [str], timeout_ms: int, max_output: int) -> (int, str, str)` | Run a program **without a shell**: `(exit code, stdout, stderr)`, output capped at `max_output` bytes, killed after `timeout_ms`. A missing program gives code `127`. |
| `run_cmd_input(argv: [str], stdin: str, timeout_ms: int, max_output: int) -> (int, str, str)` | Same, feeding `stdin` to the program. |

## TCP, event loop, terminal

Handles are file descriptors; `-1` means failure. For many
connections the concurrency model is the cooperative scheduler:
one OS thread runs one green task (a state machine) per
connection on the `tcp_reactor_*` reactor (epoll on Linux, poll
over the same registry elsewhere). A task registers its fd once,
waits for readiness, does one bounded chunk of work, and yields;
idle connections hold buffers, never a thread or a stack.
`std:http` serve and `std:ws` `ws_serve` are built on it, so
thousands of slow clients block nobody. Only the handler call is
cooperative: a handler that runs long delays the other tasks on
that server. Raise the process file-descriptor limit
(`ulimit -n`) past the connection count you expect; the listen
backlog is 4096. `spawn` still gives real OS threads for work
that must run beside a server. Timeouts: `< 0` waits forever,
`0` returns immediately.

| Function | Description |
| --- | --- |
| `tcp_connect(host: str, port: int) -> int` | Connect, returning an fd or `-1`. |
| `tcp_connect_timeout(host: str, port: int, timeout_ms: int) -> int` | Connect with a deadline; fd or `-1`. |
| `tcp_listen(port: int) -> int` | Listening fd or `-1`. |
| `tcp_accept(fd: int) -> int` | Accept one connection; new fd or `-1`. |
| `tcp_send(fd: int, data: bytes) -> int` | Bytes sent, or `-1` on error. |
| `tcp_send_nb(fd: int, data: bytes) -> int` | Nonblocking send: bytes sent (`0` = would block, queue the rest yourself), `-1` on error. |
| `tcp_recv(fd: int, max: int) -> bytes` | Up to `max` bytes; empty on EOF or error. |
| `tcp_recv_timeout(fd: int, max: int, timeout_ms: int) -> bytes` | Like `tcp_recv` with a deadline; empty on timeout, EOF, or error (`tcp_poll` distinguishes). |
| `tcp_poll(fd: int, timeout_ms: int) -> int` | `1` readable/acceptable, `0` timeout, `-1` error or hangup. |
| `fd_poll(fds: [int], timeout_ms: int) -> [int]` | Per-fd readiness flags (`1`/`0`/`-1`) for reading. |
| `fd_poll_write(fds: [int], timeout_ms: int) -> [int]` | Per-fd readiness flags for writing. |
| `tcp_set_nonblocking(fd: int, on: bool) -> bool` | Switch an fd between blocking and nonblocking. |
| `tcp_port(fd: int) -> int` | Local port of a socket fd. |
| `tcp_close(fd: int) -> void` | Close an fd. |
| `tcp_recv_nb(fd: int, max: int) -> [bytes]` | Nonblocking receive: `[data]` arrived, `[empty]` EOF/error, `[]` would block. |
| `tcp_reactor_new() -> int` | New scheduler reactor handle (opaque, not an fd), or `-1`. |
| `tcp_reactor_add(reactor: int, fd: int, want_write: bool) -> bool` | Register an fd for readability, plus writability while `want_write`. False if already registered. |
| `tcp_reactor_mod(reactor: int, fd: int, want_write: bool) -> bool` | Change the writable interest of a registered fd. |
| `tcp_reactor_del(reactor: int, fd: int) -> bool` | Unregister an fd (it stays open). |
| `tcp_reactor_wait(reactor: int, timeout_ms: int) -> [int]` | Flat `[fd, flags, ...]` pairs for ready fds only: `1` readable, `2` writable, `4` error/hangup. `[]` on timeout. At most 512 fds per call; level-triggered, so the rest are re-reported. |
| `tcp_reactor_close(reactor: int) -> void` | Release the reactor; registered fds stay open. One cooperative task owns a reactor at a time. |
| `term_raw(on: bool) -> bool` | Raw terminal keyboard mode on/off, for games and TUIs. |
| `read_key(timeout_ms: int) -> str` | One key press as text, `""` on timeout. |
| `arena_mark() -> int` | Opaque mark of the current arena position. |
| `arena_reset(mark: int) -> bool` | Free every arena allocation made after the mark; false for an unknown or spent mark. **Not a GC:** any value allocated after the mark dangles after reset, including values stored into older records/maps. Reset only at the end of a loop iteration whose long-lived state predates the mark. |
| `arena_used() -> int` | Arena bytes currently in use. |

## Tests

| Function | Description |
| --- | --- |
| `assert(cond: bool [, message: str]) -> void` | Abort with location and message when `cond` is false. For program invariants, not user input. |
| `assert_eq(a, b [, message: str]) -> void` | Abort when `a != b`; both sides must have the same type. |
| `test_new() -> TestCtx` | New soft test context (`passed`/`failed` counters). |
| `test_check(ctx: TestCtx, cond: bool, name: str) -> void` | Record one check, printing `ok - name` or `FAIL - name`. |
| `test_done(ctx: TestCtx) -> int` | Print the summary (`1 passed, 0 failed`) and return the failure count, suitable as an exit code. |

Run a test file with `gw test file.gw`: assertion failures exit
nonzero, success prints `ok file.gw`.

## Built-in modules (`std:`)

### `std:queue` — FIFO queue of strings

```gw
import "std:queue"
let q = queue_new()
q.push("one")
print(q.pop() ?? "-", q.size(), q.empty())
```

| Function | Description |
| --- | --- |
| `queue_new() -> Queue` | New empty queue. |
| `Queue.push(text: str)` | Add to the back. |
| `Queue.pop() -> str?` | Take from the front, `none` when empty. |
| `Queue.size() -> int` | Items waiting. |
| `Queue.empty() -> bool` | True when nothing is waiting. |

### `std:set` — set of strings

```gw
import "std:set"
let seen = set_new()
seen.add("628")
print(seen.has("628"), seen.size(), seen.del("628"))
```

| Function | Description |
| --- | --- |
| `set_new() -> StrSet` | New empty set. |
| `StrSet.add(text: str)` | Insert (duplicates collapse). |
| `StrSet.has(text: str) -> bool` | Membership test. |
| `StrSet.del(text: str) -> bool` | Remove; true when it existed. |
| `StrSet.size() -> int` | Number of members. |

### `std:http` — plain HTTP/1.1 GET

| Function | Description |
| --- | --- |
| `http_get(url: str, timeout_ms: int) -> str!` | GET an `http://` URL, returning the raw response text including headers, capped at 16 MiB. Refuses `https://` with an `err`; use `std:https` or a TLS stack for HTTPS. |

### `std:https` — native HTTPS client

| Function | Description |
| --- | --- |
| `https_get(url: str, timeout_ms: int, max_bytes: int) -> str!` | GET an `https://` URL through the native OpenSSL client; `libssl` is dlopened at the first call, never linked. Certificate and hostname verification are always on; there is deliberately no insecure option. `timeout_ms` must be `1..120000`, `max_bytes` `1..67108864`; failures come back as `err`. A missing `libssl` is `err("https unavailable: libssl not found (install OpenSSL or set GW_LIBSSL to a bundled libssl)")`; `GW_LIBSSL`, when set, names the one library to load. |

### `std:db` — persistent JSON key-value file

One JSON object file, values are strings (encode numbers/JSON
yourself), written atomically with mode `0600`. Single writer at a
time; a missing or corrupt file reads as empty.

| Function | Description |
| --- | --- |
| `db_get(path: str, key: str, fallback: str) -> str` | Value for `key`, or `fallback`. |
| `db_set(path: str, key: str, value: str) -> bool` | Set `key` and rewrite the file atomically. |
| `db_del(path: str, key: str) -> bool` | Clear `key` by writing JSON `null`, so `db_get` returns the fallback afterwards; the key name still appears in `db_keys`. |
| `db_keys(path: str) -> [str]` | All key names in the file. |

### `std:task` — cooperative task queue

Named steps run one at a time in FIFO order. No threads and no data
races; split long work into steps and keep state in a record you own.

| Function | Description |
| --- | --- |
| `task_queue_new() -> TaskQueue` | New empty queue. |
| `TaskQueue.push(name: str)` | Add a step name to the back. |
| `TaskQueue.next() -> str?` | Take the next step name, `none` when done. |
| `TaskQueue.pending() -> int` | Steps still waiting. |

### `std:csv` — CSV parse/format

`csv_parse(text) -> [[str]]` handles quoted fields, embedded commas,
and doubled quotes. `csv_format(rows) -> str` quotes only when needed.

### `std:config` — INI config

`config_parse(text) -> {str: str}` reads `[section]` + `key = value`
lines; keys come back as `section.key`. `config_get(cfg, key, fallback)`.

### `std:log` — leveled logging

`log_info` / `log_warn` / `log_error` / `log_debug(message)` print an
epoch-ms timestamp, level, and message.

### `std:xml` — minimal XML helpers

`xml_escape`, `xml_unescape`, `xml_tag(name, text)`,
`xml_text(xml, name)`. Not a full parser: no namespaces.

### `std:ws` — WebSocket client and server

`ws_connect(host, port, path) -> WsClient!` over plain `ws://`, with
`send_text`, `recv_text(timeout_ms)`, and `close`. No TLS.
`ws_serve(port, handler: fn(str) -> str, max_messages) -> int`
serves the same protocol: one cooperative task per connection on
the reactor, the handler answers each complete message (fragmented
messages are joined, ping gets a pong), and the call returns the
count answered once `max_messages` is reached and every connection
is closed. Caps: message 64 KiB, queued replies 1 MiB per
connection, handshake idle 5 s, frame idle 120 s, 8192 held
connections.

### `std:sql` — SQLite

`sql_open(path) -> SqlDb!` through libsqlite3, dlopened by runtime
soname at the first call and never linked (`GW_LIBSQLITE3`, when
set, names the one library to load, e.g. a bundled copy). A missing
library is `err("sql unavailable: libsqlite3 not found (install
SQLite or set GW_LIBSQLITE3 to a bundled libsqlite3)")`, never a
process exit. `exec(sql) -> bool`, `query(sql) -> [[str]]`,
`close()`.

### `std:ui` — terminal UI

ANSI colors (`ui_red`, `ui_bold`, ...), `ui_clear`,
`ui_progress(done, total, width)`, and `ui_box(title, lines)`.
Terminal only; there is no GUI toolkit yet.

### `std:ai` — AI chat

`ai_chat(base_url, model, key_env, prompt) -> str!` calls any
OpenAI-compatible HTTPS endpoint; the key comes from the named
environment variable and is never logged.

### `std:image` — PPM images

`image_write_ppm(path, width, height, pixels) -> bool` and
`image_solid(width, height, r, g, b) -> bytes`. PPM only; no PNG/JPEG
codec yet.

### `std:audio` — WAV synthesis

`audio_tone(freq, millis, sample_rate) -> [int]` and
`audio_wav_bytes(samples, sample_rate) -> bytes` write standard
16-bit PCM WAV. Playback is left to the OS player.

## Benchmark

fib(32), one run each on the lab VPS, release builds where applicable:
Gwejh Code 165 ms, Python 686 ms, Node.js 326 ms, Go 34 ms. Gwejh
Code beats the interpreters here and loses to Go; treat one fib run
as a smoke signal, not a ranking.

## Packages

`gw pkg init` creates `.gw-packages/` and `gwejh.json`.
`gw pkg add NAME PATH` copies a folder of `.gw` files into
`.gw-packages/NAME`; import it with `import "pkg:NAME/file.gw"`.
`gw pkg list` shows installed packages. There is no public registry
yet; packages are local folders you control.

Local imports work the same way without packaging:
`import "lib.gw"` loads functions, records, enums, and consts from a
sibling file (imported files may not contain top-level statements
or `main`). Each file is included once; import cycles are an error.

## Built-in modules (1.4.4 additions)

Import with `import "std:name"`. Every module below is written in
Gwejh Code and versioned with the compiler.

| Module | Description |
| --- | --- |
| `std:http` | Plain HTTP client and server: `http_get(url, timeout_ms) -> str!`, `http_post(url, body, content_type, timeout_ms) -> str!`, `http_status(response) -> int`, `http_body(response) -> str`, `http_serve(port, handler: fn(str, str) -> str, max_requests) -> int` (handler gets method and path, returns body; run in `spawn`). |
| `std:math` | `math_mean`, `math_mean_int`, `math_median`, `math_variance`, `math_stddev`, `math_lerp`, `math_is_prime`, `math_factorial`. |
| `std:path` | POSIX path text: `path_join`, `path_dir`, `path_base`, `path_ext`, `path_stem`. |
| `std:text` | `text_slug`, `text_title`, `text_truncate`, `text_word_count`, `text_initials`. |
| `std:time` | Epoch-ms calendar helpers: `time_add_days`, `time_days_between`, `time_is_weekend`, `time_ago` (English relative text). |
| `std:csv` / `std:config` / `std:log` / `std:xml` | CSV parse/format, INI config, leveled logging, minimal XML build/extract. |
| `std:ws` / `std:sql` / `std:ui` / `std:ai` | WebSocket client and cooperative-scheduler server (ws://), SQLite via libsqlite3, terminal UI helpers, OpenAI-compatible chat (key from env). |
| `std:image` / `std:audio` | PPM image write, WAV tone synthesis. |
| `std:queue` / `std:set` / `std:db` / `std:task` | String queue, string set, JSON key-value file, cooperative task queue. |
| `std:https` | Native HTTPS client (OpenSSL, verification always on). |
| `std:uuid` / `std:base32` / `std:jsonpath` | UUID v4, RFC 4648 base32, JSONPath subset (1.5.2). |
| `std:validate` | Email/URL/IPv4/slug/hex-color/username shape checks, Indonesian mobile normalization (1.5.8). |
| `std:money` | Rupiah format/parse, minor-unit format, fair split, percent rounding (1.5.8). |
| `std:geo` | Great-circle distance, bearing, midpoint (1.5.8). |

## WebAssembly subset (1.5.6)

`gw wasm FILE` emits WAT for a subset of the language: int,
float, bool, str, `[int]`, records with int/float/bool/str/
`[int]`/record/`{str: int}` fields and methods, and `{str: int}`
maps (literal, index, `len`, entry assignment and growth,
`map_has` / `map_get` / `map_del` / `map_clear` / `map_values` /
`map_merge`, `key in m`, `for k in m`). Float arithmetic,
comparison, `%`, `float(int)` / `int(float)`, `abs` / `min` /
`max` / `sqrt` / `floor` / `ceil` / `trunc`, and `print` through
the host imports `env.print_i64`, `env.print_f64`, and
`env.print_str` are included. Bool prints as 1/0, division by
zero and a missing map key trap, and everything outside the
subset is an error naming the construct. Enums, optionals `T?`,
and results `T!` / `(T, E)!` (`ok`/`err`, `if ok`, `try`,
`is_none`, `unwrap_or`, equality, `ok(x)`/`err(x)` printing) are
included since 1.5.4-1.5.6. See `examples/wasm.gw` through
`examples/wasm4.gw`.

## Built-in modules (1.5.2 additions)

### `std:http` routing

`http_router_new() -> HttpRouter`; `router.add(method, pattern,
handler) -> bool` registers a route (method `"*"` matches any),
`router.dispatch(method, target, body, headers) -> HttpReply` runs
it without a socket, and `router.serve(port, max_requests) -> int`
serves plain HTTP (run it in `spawn`). Both serve entry points run
every connection as a cooperative task on the `tcp_reactor_*`
scheduler (one thread, nonblocking sockets), so slow clients never
block the others. Patterns are `/`-separated:
`:name` captures one segment into `params`, a trailing `*` captures
the rest as `params["wildcard"]`. The handler signature is
`fn(params: {str: str}, query: {str: str}, body: str, headers: str)
-> HttpReply`; build replies with `http_reply(status, body)` or
`http_json_reply(status, body)` (a status outside 100..599 becomes
500). Unknown paths answer 404, a path that only matches another
method answers 405. Caps: target 8 KiB (414), headers 64 KiB (431),
body 1 MiB (413), socket timeout 5 s, at most 256 routes.
`http_query_parse(target) -> {str: str}` decodes `+` and `%XX`
(at most 128 pairs), `http_path_only(target) -> str` drops the
query, `http_header(raw, name) -> str` reads one header
case-insensitively from a request or response head, and
`http_route_match(pattern, path) -> [{str: str}]` returns `[params]`
or `[]`. See `examples/stdlib3.gw`.

### `std:sql` bound parameters and transactions

`db.exec_params(sql, params: [str]) -> bool` and
`db.query_params(sql, params) -> [[str]]` bind `?` placeholders
through `sqlite3_bind_text`: values are data, never SQL text, so a
quote in the data cannot change the statement. The placeholder
count must equal `len(params)`; at most 500 parameters, each at most
1 MiB, SQL text at most 64 KiB, `query_params` returns at most
100000 rows. `db.begin()` / `db.commit()` / `db.rollback() -> bool`
wrap `BEGIN IMMEDIATE` / `COMMIT` / `ROLLBACK`, and
`db.tx(handler: fn(SqlDb) -> bool) -> bool` commits when the handler
returns true and rolls back otherwise. `db.last_insert_id() -> int`
is `sqlite3_last_insert_rowid`. Prefer the `_params` forms for any
value that comes from a user; plain `exec` / `query` remain for
fixed SQL you wrote yourself. See `examples/sqlite.gw`.

### `std:ui` tables and menus

Terminal only; there is no GUI toolkit. `ui_table(headers, rows)
-> str` renders an aligned table (at most 16 columns, 1000 rows,
cells truncated at 40 characters), `ui_select_render(title, options,
selected) -> str` renders a numbered menu with a `>` marker,
`ui_choose(title, options) -> int` prints the menu and reads one
line from stdin, returning the zero-based choice or `-1` for
invalid input, `ui_confirm(prompt) -> bool` accepts `y`/`yes`/`ya`,
and `ui_spinner(frame) -> str` cycles `|/-\`. `ui_progress` now
clamps `done` and `width` (1..200) instead of printing a broken bar.

### `std:uuid`, `std:base32`, `std:jsonpath`

`uuid_new() -> str` is a version-4 UUID from `rand_bytes`;
`uuid_valid(text) -> bool` checks the 8-4-4-4-12 hex shape;
`uuid_nil() -> str` is the all-zero UUID. `base32_encode(data:
bytes) -> str` is RFC 4648 with padding (input capped at 16 MiB,
oversized input returns `""`); `base32_decode(text) -> [bytes]` is
strict — uppercase alphabet, correct padding, no whitespace — and
returns `[]` on invalid input. `jsonpath_get(text, path) -> [Json]`
walks a small subset: `$`, `$.name`, `$.a[0].b`, `$["key with
spaces"]`; no wildcards, filters, or recursive descent, paths capped
at 512 characters and 64 segments. `jsonpath_str` / `jsonpath_int`
/ `jsonpath_float` / `jsonpath_bool(text, path, fallback)` and
`jsonpath_exists(text, path)` cover the common reads. Regex and
hashing stay core builtins (`regex_match`, `sha256`, ...), so there
is no `std:regex` or `std:hash` module duplicating them.

## Built-in modules (1.5.4 additions)

### `std:retry` — retry with capped exponential backoff

`retry(attempts, base_ms, cap_ms, work: fn() -> T!) -> T!` calls
`work` until it returns `ok`, sleeping `backoff_delay(attempt,
base_ms, cap_ms)` between attempts. Attempts clamp to 1..100 and
delays to 0..60000 ms; when every attempt fails the last error is
returned unchanged. `backoff_delay` doubles from `base_ms` and
never exceeds `cap_ms`. See `examples/stdlib4.gw`.

## Built-in modules (1.5.8 additions)

### `std:validate`

`valid_email(text) -> bool` (one `@`, dotted domain, letter TLD),
`valid_url(text) -> bool` (http/https only, localhost and IPv4
hosts allowed), `valid_ipv4(text) -> bool` (no leading zeros),
`valid_slug(text) -> bool` (lowercase words joined by single
hyphens), `valid_hex_color(text) -> bool` (`#rgb` or `#rrggbb`),
`valid_username(text) -> bool` (3-30 chars, starts with a
letter). `phone_id_normalize(text) -> str!` accepts `08...`,
`62...`, or `+62...` with spaces, dashes, and parentheses, and
returns `+62...`; anything else is an error naming the input.
`valid_phone_id(text) -> bool` is the boolean form. These check
shape only; they do not prove a mailbox, host, or number exists.

### `std:money`

Integer amounts only, so nothing rounds through float.
`format_idr(amount) -> str` gives `Rp1.234.567` (`-Rp50.000`
below zero); `parse_idr(text) -> int!` reads that form back and
errors on anything else. `money_format(cents, symbol) -> str`
formats minor units with two decimals: `$1,234.56`.
`money_split(amount, people) -> [int]` splits fairly, remainder
in the first shares, parts always summing to the total; zero or
fewer people gives `[]`. `money_percent(amount, percent) -> int`
rounds half away from zero.

### `std:geo`

Spherical Earth, radius 6371 km, coordinates in decimal degrees.
`geo_valid(lat, lon) -> bool`, `geo_distance_km(...) -> float`,
`geo_distance_m(...) -> float`, `geo_bearing_deg(...) -> float`
(degrees clockwise from north, 0..360), and
`geo_midpoint(...) -> (float, float)`. Jakarta to Bandung
measures about 117 km. See `examples/stdlib5.gw`.

## Built-in modules (1.6.0 additions)

### `std:semver`

`semver_parse(text) -> Semver!` reads `x.y.z` with an optional
prerelease (`1.5.8-beta.1`); a leading `v` and `+build` metadata
are accepted and dropped from the canonical form. Core numbers
have no leading zeros and at most 9 digits. `semver_valid(text)
-> bool` is the boolean form, `semver_format(version) -> str`
prints the canonical text, and `semver_compare(a, b) -> int!`
returns `-1`, `0`, or `1` following semver.org precedence
(numeric prerelease identifiers compare below alphanumeric ones,
a shorter prerelease list is smaller); invalid input is an
`err` naming the text. There is no range syntax (`^`, `~`).
See `examples/stdlib6.gw`.

### `std:units`

`format_bytes(size) -> str` renders binary units with one
decimal (`512 B`, `1.5 KB`, `1 MB`, up to `TB`), and
`parse_bytes(text) -> int!` reads that form back, including a
plain number as bytes. `format_duration_ms(ms) -> str` renders
composite durations (`500ms`, `1m 30s`, `1h 1m 1s 1ms`), and
`parse_duration_ms(text) -> int!` reads `h`/`m`/`s`/`ms` parts
with or without spaces, or a plain number as milliseconds.
Parsers accept a decimal fraction and round to the nearest
byte/millisecond; negative or malformed input is an `err`, never
a crash. See `examples/stdlib6.gw`.

## Built-in modules (1.6.3 additions)

### `std:cache`

`cache_new(capacity, ttl_ms) -> Cache`; capacity <= 0 is
unbounded, ttl_ms <= 0 never expires. `get(key, now_ms) -> str?`
refreshes recency and drops expired entries; `set(key, value,
now_ms)`, `del(key) -> bool`, `size() -> int`, `clear()`.

### `std:ratelimit`

`ratelimit_new(capacity, refill_per_sec) -> RateLimit`. A new
key starts full. `allow(key, now_ms) -> bool` refills by
elapsed time (capped) and spends one token;
`remaining(key, now_ms) -> float`; `reset(key) -> bool`.

### `std:diff`

`diff_lines(before, after) -> [str]` with `  `/`- `/`+ `
prefixes (LCS, quadratic in line count), `diff_changed` and
`diff_count`. See `examples/stdlib7.gw`.

## Built-in modules (heap, bloom, trie)

### `std:heap`

`heap_new() -> Heap` is a min-heap priority queue of strings:
`push(value, priority)`, `pop() -> str?` and `peek() -> str?`
take the smallest priority first, `peek_priority() -> int?`
reads that priority without removing it, and `size()`,
`empty()`, `clear()` report or reset the queue. Equal
priorities pop in insertion order, so scheduling is stable.
Push and pop are logarithmic. See `examples/stdlib9.gw`.

### `std:bloom`

`bloom_new(size_bits, hashes) -> Bloom` is a Bloom filter for
strings: `add(text)`, `has(text) -> bool`, `count() -> int`
(add calls, duplicates included), `capacity() -> int` (bits),
`load() -> float` (fraction of bits set), and `clear()`.
`has` never returns a false negative for added text, but may
return a false positive, so use it as a cheap "probably seen"
gate before an exact lookup. Positions come from double
hashing over one SHA-256 digest. Roughly 10 bits per expected
item with 7 hashes gives about 1% false positives.
`size_bits` is clamped to 64..1048576 and `hashes` to 1..16
(`hashes <= 0` means 3). See `examples/stdlib9.gw`.

### `std:trie`

`trie_new() -> Trie` is a prefix tree of strings for
autocomplete and command completion: `add(word) -> bool`
(true only for a new word; the empty word is ignored),
`has(word) -> bool`, `has_prefix(prefix) -> bool`,
`complete(prefix, limit) -> [str]` (sorted matches;
`limit <= 0` means all of them), `del(word) -> bool` (unmarks
the word, shared prefix nodes stay), `size() -> int`, and
`clear()`. Matching is exact and case-sensitive, per code
point. See `examples/stdlib9.gw`.

## Built-in modules (hash, color)

### `std:hash`

Non-cryptographic 32-bit hashes over the UTF-8 bytes of a
string, for bucketing, sharding, and cache keys (not passwords
or integrity; use the `sha256`/`crc32` builtins for those).
`hash_fnv1a(text) -> int` and `hash_djb2(text) -> int` return
unsigned 32-bit values held in an `int`, `hash_hex(text) -> str`
is the FNV-1a value as exactly 8 lowercase hex digits, and
`hash_bucket(text, buckets) -> int` is a stable bucket in
`0..buckets` (`buckets <= 0` yields 0). See
`examples/stdlib10.gw`.

### `std:color`

RGB helpers over `"#rrggbb"` text. `color_hex(r, g, b) -> str`
formats clamped 0..255 channels, `color_parse(text) -> [int]`
parses `"#rrggbb"`, `"rrggbb"`, or short `"#rgb"` into
`[r, g, b]` (`[]` on invalid input), `color_mix(a, b, t) -> str`
blends two colors with `t` clamped to 0..1 (`""` on invalid
input), `color_brightness(r, g, b) -> float` is perceived
brightness 0.0..1.0, and `color_text_on(background) -> str`
returns `"#000000"` or `"#ffffff"`, whichever reads better on
that background (`""` when it does not parse). See
`examples/stdlib10.gw`.

## Built-in modules (fuzzy, glob)

### `std:fuzzy`

Approximate string matching by Levenshtein edit distance,
counted per code point, for typo-tolerant lookup, "did you
mean" suggestions, and deduplication. Matching is exact about
case; `lower()` both sides first for case-insensitive use.
`fuzzy_distance(a, b) -> int` counts the insertions,
deletions, and substitutions that turn `a` into `b` (0 when
equal, quadratic in the two lengths),
`fuzzy_similarity(a, b) -> float` is 1.0 for equal strings
and 0.0 when nothing is shared (two empty strings score 1.0),
`fuzzy_closest(word, candidates) -> str?` returns the
candidate with the smallest distance, the first on a tie, or
`none` for no candidates, and
`fuzzy_matches(word, candidates, max_distance) -> [str]`
returns every candidate within `max_distance` edits, closest
first, with equal distances in candidate order (a negative
`max_distance` matches nothing). See `examples/stdlib11.gw`.

### `std:glob`

Shell-style glob matching over code points: `*` matches any
run (including empty), `?` matches exactly one code point,
`[abc]` and `[a-z]` match one code point from a set or range,
`[!abc]` and `[^abc]` negate the set, and a backslash makes
the next character literal. An unterminated `[` is a literal
`[`, and a `]` right after `[` or `[!` is a literal member of
the set. Matching is case-sensitive and has no path separator
rule: `*` crosses `/` like any other character.
`glob_match(pattern, text) -> bool` matches the whole string
(dynamic programming over pattern tokens, so many `*` tokens
stay polynomial), `glob_filter(pattern, texts) -> [str]`
keeps the matching texts in input order,
`glob_any(patterns, text) -> bool` is true when any pattern
matches, and `glob_escape(text) -> str` escapes text so it
matches only itself as a pattern. See
`examples/stdlib11.gw`.

## Built-in modules (stack, graph, unionfind)

### `std:stack`

LIFO stack of strings (`stack_new() -> Stack`,
`stack_from(items) -> Stack` with the last item on top), for
undo lists, backtracking, and expression evaluation.
`push(text)`, `pop() -> str?`, and `peek() -> str?` work at the
top (`none` when empty), `size() -> int`, `empty() -> bool`,
and `clear()` report or reset the stack, `to_list() -> [str]`
copies it bottom-to-top, and `contains(text) -> bool` scans
for a value. See `examples/stdlib12.gw`.

### `std:graph`

Directed weighted graph with string nodes (`graph_new() ->
Graph`), for routes, dependencies, and reachability.
`add_node(name) -> bool` is false when the node already
exists; `add_edge(from_name, to_name, weight) -> bool` creates
missing endpoint nodes, clamps a negative weight to 0, and
returns false while updating the weight when the edge already
exists; `link(from_name, to_name) -> bool` is the weight-1
form. Queries never create nodes: `has_node(name) -> bool`,
`node_count() -> int`, `edge_count() -> int`,
`has_edge(from_name, to_name) -> bool`,
`weight(from_name, to_name) -> int?` (`none` when absent), and
`neighbors(name) -> [str]` in edge insertion order.
`bfs(start) -> [str]` and `dfs(start) -> [str]` visit in
deterministic neighbour order (`[]` for an unknown start),
`reachable(from_name, to_name) -> bool` follows directed
paths (a known node reaches itself),
`shortest_path(from_name, to_name) -> [str]` is the cheapest
route by total weight with endpoints included (`[]` when
unknown or unreachable) and `distance(from_name, to_name) ->
int?` its total (`none` when unreachable).
`topo_sort() -> [str]` is a Kahn topological order with ties
by node insertion order, `[]` when the graph has a cycle, and
`has_cycle() -> bool` tells that apart from an empty graph.
`clear()` removes every node and edge. See
`examples/stdlib12.gw`.

### `std:unionfind`

Disjoint-set union over string elements (`unionfind_new() ->
UnionFind`), for grouping and connectivity. `add(name) ->
bool` is false when the element already exists,
`union(a, b) -> bool` creates missing elements and merges
their sets (false when already together), and queries never
create elements: `has(name) -> bool`, `find(name) -> str?`
(the set representative, `none` when unknown),
`connected(a, b) -> bool`, `components() -> int` (number of
sets), `size() -> int` (number of elements), and
`members(name) -> [str]` in insertion order (`[]` when
unknown). `clear()` forgets every element. Path compression
and union by rank keep operations near-constant amortised
time. See `examples/stdlib12.gw`.

## Built-in modules (deque, bitset)

### `std:deque`

Double-ended queue of strings (`deque_new() -> Deque`,
`deque_from(items) -> Deque` with `items[0]` at the front),
for work-stealing lists, sliding windows, and undo/redo
buffers. `push_front(text)` and `push_back(text)` add at
either end; `pop_front() -> str?` and `pop_back() -> str?`
remove from either end (`none` when empty), as do the
non-removing `peek_front() -> str?` and
`peek_back() -> str?`. `size() -> int`, `empty() -> bool`,
and `clear()` report or reset the deque, `to_list() -> [str]`
copies it front-to-back, and `contains(text) -> bool` scans
for a value. See `examples/stdlib13.gw`.

### `std:bitset`

Fixed-size set of bits addressed by index
(`bitset_new(size) -> BitSet`, size clamped to 0..1048576;
`bitset_from(size, indices) -> BitSet` with the listed
indices set), for flags, permissions, and set operations
over small integer domains. `set(at) -> bool`,
`unset(at) -> bool`, and `flip(at) -> bool` change one bit
and return false when `at` is out of range;
`test(at) -> bool` reads one bit (false out of range).
`count() -> int` is the number of set bits, `size() -> int`
the width, `any() -> bool`, `all() -> bool`, and
`none_set() -> bool` summarise the set, `fill(value)` sets
every bit to `value`, `clear()` unsets every bit, and
`indices() -> [int]` lists the set indices in increasing
order. `and_with(other) -> BitSet`, `or_with(other) ->
BitSet`, and `xor_with(other) -> BitSet` return a new
bitset as wide as the wider operand (missing bits count as
false) without changing either operand, and
`equals(other) -> bool` compares width and bits. See
`examples/stdlib13.gw`.

## Built-in modules (dotenv, roman)

### `std:dotenv`

`.env` text as a `{str: str}` map: `dotenv_parse(text) ->
{str: str}` skips blank lines and `#` comments, allows an
optional `export ` prefix, and lets the last value win on
duplicate keys. Keys must match `[A-Za-z_][A-Za-z0-9_]*` (at
most 128 characters); lines without `=` or with an invalid
key are skipped instead of aborting the parse, and input over
1 MiB parses as `{}`. Single-quoted values are literal;
double-quoted values expand `\n`, `\t`, `\r`, `\\`, `\"`,
and `\$` (any other escape keeps the escaped character), and
text after the closing quote is ignored. In unquoted values
a ` #` starts an inline comment and a leading `#` makes the
value empty. `dotenv_get(env, key, fallback) -> str` reads one
key, `dotenv_valid_key(key) -> bool` checks a key, and
`dotenv_format(env) -> str` writes one `KEY=value` line per
valid key in insertion order (trailing newline, `""` when
empty), quoting only values that need it, so
`dotenv_parse(dotenv_format(env))` returns `env`. See
`examples/stdlib14.gw`.

### `std:roman`

Roman numerals for 1..3999 in canonical subtractive form
(`IV`, `IX`, `XL`, `XC`, `CD`, `CM`), for chapter, volume,
and regnal numbers. `roman_encode(value) -> str` returns `""`
outside 1..3999. `roman_decode(text) -> [int]` is strict:
uppercase canonical text only, so `IIII`, `IC`, `VV`,
lowercase, and padded text return `[]` instead of a guessed
value; valid input returns `[value]`. `roman_valid(text) ->
bool` is the boolean form. See `examples/stdlib14.gw`.
