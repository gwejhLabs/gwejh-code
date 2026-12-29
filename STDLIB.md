# Gwejh Code standard library reference

Built-in modules are imported with `import "std:name"`. They are
written in Gwejh Code itself and versioned with the compiler.

| Module | Contents |
| --- | --- |
| `std:queue` | `Queue` record: `push`, `pop`, `size`, `empty`; `queue_new()` |
| `std:set` | `StrSet` record: `add`, `has`, `del`, `size`; `set_new()` |
| `std:http` | `http_get(url, timeout_ms) -> str!` plain HTTP/1.1, refuses https |
| `std:https` | `https_get(url, timeout_ms, max_bytes) -> str!` via system curl, certificate verification on, no insecure option |
| `std:db` | `db_get/db_set/db_del/db_keys` persistent JSON key-value file, atomic write mode 0600, single writer |
| `std:task` | `TaskQueue` cooperative FIFO steps, no threads |

Core builtins (no import): text (`contains`, `split`, `join`, `trim`,
`upper`, `lower`, `replace`, `repeat`, `pad_start`, `pad_end`),
regex (`regex_match`, `regex_find`, `regex_find_all`, `regex_replace`,
`regex_split`, `regex_valid`), arrays (`append`, `sort`, `reverse`,
`unique`, `slice`, `map`/`filter` via comprehension), JSON
(`json_parse`, `json_stringify`, `json_get_str`, ...), files
(`read_file`, `write_file_atomic`, `exists`), process
(`run_cmd` without shell, `args`, `env`, `exit`), time (`now_ms`),
crypto (SHA-256/512, HMAC, HKDF, AES-GCM/CBC, X25519), TCP
(`tcp_connect_timeout`, `fd_poll`), math and random, base64/url/crc32.
Run `gw guide` for the full runnable list with examples.

## Packages

`gw pkg init` creates `.gw-packages/` and `gwejh.json`.
`gw pkg add NAME PATH` copies a folder of `.gw` files into
`.gw-packages/NAME`; import it with `import "pkg:NAME/file.gw"`.
`gw pkg list` shows installed packages. There is no public registry
yet; packages are local folders you control.
