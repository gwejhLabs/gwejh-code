#!/bin/sh
# https/sql dlopen fallback parity: libssl and libsqlite3 are
# dlopened at the first call, never linked, on both native
# routes (the Rust gw runtime and the self-hosted emitter).
# With GW_LIBSSL / GW_LIBSQLITE3 naming a library that does
# not exist, both routes must print the same clear err forms
# and exit 0 -- no link failure, no startup failure, no
# exit(1) from the sqlite shim. With the variables naming
# the real runtime sonames (the bundled-copy route), sql
# works and https gets past the loader to a connect failure.
# The Wasm stub forms are pinned in check-wasm.sh.
set -eu
cd "$(dirname "$0")/.."

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

cat > "$tmp/fallback.gw" <<'EOF'
import "std:https"
import "std:sql"
print(https_get("https://example.com/", 1000, 1000))
print(sql_open(":memory:"))
print("alive")
EOF

cat > "$tmp/want" <<'EOF'
err(https unavailable: libssl not found (install OpenSSL or set GW_LIBSSL to a bundled libssl))
err(sql unavailable: libsqlite3 not found (install SQLite or set GW_LIBSQLITE3 to a bundled libsqlite3))
alive
EOF

missing_ssl="$tmp/no-such-libssl.so"
missing_sql="$tmp/no-such-libsqlite3.so"

GW_LIBSSL="$missing_ssl" GW_LIBSQLITE3="$missing_sql" \
    timeout 60 ./gw run "$tmp/fallback.gw" > "$tmp/native.out"
cmp "$tmp/want" "$tmp/native.out"
echo "ok native gw missing-library fallback"

timeout 120 ./gw run selfhost/emit.gw -- "$tmp/fallback.gw" \
    > "$tmp/fallback.c"
cc -std=c99 -w -O2 -o "$tmp/fallback.bin" "$tmp/fallback.c" -lm -ldl
GW_LIBSSL="$missing_ssl" GW_LIBSQLITE3="$missing_sql" \
    timeout 60 "$tmp/fallback.bin" > "$tmp/emit.out"
cmp "$tmp/want" "$tmp/emit.out"
echo "ok emitted-C missing-library fallback"

# Neither route may record libssl/libsqlite3 as a needed
# library: that is the build/startup dependency this removes.
if command -v readelf > /dev/null 2>&1; then
    timeout 60 ./gw build "$tmp/fallback.gw" -o "$tmp/native.bin"
    for bin in "$tmp/native.bin" "$tmp/fallback.bin"; do
        if readelf -d "$bin" | grep -E 'NEEDED.*(libssl|libcrypto|libsqlite3)'; then
            echo "FAIL: $bin still needs libssl/libsqlite3" >&2
            exit 1
        fi
    done
    echo "ok no libssl/libcrypto/libsqlite3 DT_NEEDED"
fi

# The bundled-copy route: the env vars name the library to
# load, here the system runtime sonames themselves.
cat > "$tmp/bundled.gw" <<'EOF'
import "std:https"
import "std:sql"
let opened = sql_open(":memory:")
if ok db = opened {
    print(db.exec("create table t (x text)"))
    print(db.exec_params("insert into t values (?)", ["halo"]))
    print(db.query("select x from t"))
    db.close()
} else { print(opened) }
print(https_get("https://127.0.0.1:1/", 1000, 1000))
EOF
cat > "$tmp/bundled.want" <<'EOF'
true
true
[[halo]]
err(connect failed)
EOF
GW_LIBSSL=libssl.so.3 GW_LIBSQLITE3=libsqlite3.so.0 \
    timeout 60 ./gw run "$tmp/bundled.gw" > "$tmp/bundled.out"
cmp "$tmp/bundled.want" "$tmp/bundled.out"
echo "ok GW_LIBSSL/GW_LIBSQLITE3 bundled-copy load"
