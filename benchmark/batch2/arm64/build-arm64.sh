#!/bin/sh
# Bukti ELF aarch64 statis untuk Gwejh Code, hanya memakai toolchain yang
# sudah ada di VPS (tanpa unduhan/install):
#   - clang/lld/llvm-ar dari Android NDK 29 di /root/lab/android-sdk
#     (clang WASI SDK tidak bisa: targetnya wasm saja)
#   - musl 1.2.6 + TinyCC 0.9.27 dari vendor/ repo ini (sha256 diverifikasi)
#   - gw x86-64 yang sudah ada untuk menangkap C hasil generate
#
# Hasil di out/: stok-aarch64 (link ld.lld, pola --release),
# stok-aarch64-tcc + contoh-aarch64-tcc (link arm64-tcc, pola backend
# default), runtime-aarch64.o, generated-*.c, SHA256SUMS, verify.txt.
# Pohon build musl/tcc di work/ dihapus di akhir kecuali KEEP_WORK=1.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo=$(CDPATH= cd -- "$here/../../.." && pwd)
work="$here/work"
out="$here/out"
ndk_bin=${NDK_BIN:-/root/lab/android-sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/linux-x86_64/bin}
clang="$ndk_bin/clang"
builtins=$(ls /root/lab/android-sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/linux-x86_64/lib/clang/*/lib/linux/libclang_rt.builtins-aarch64-android.a)

[ -x "$clang" ] || { echo "clang NDK tidak ketemu: $clang" >&2; exit 1; }
[ -x "$repo/gw" ] || { echo "gw tidak ketemu: $repo/gw" >&2; exit 1; }

rm -rf "$work"
mkdir -p "$work" "$out"
cleanup() { [ "${KEEP_WORK:-0}" = 1 ] || rm -rf "$work"; }
trap cleanup EXIT

(cd "$repo/vendor" && sha256sum -c SHA256SUMS)

# 1. musl aarch64 statis. -fno-pic wajib: objek PIC membawa relokasi GOT
#    yang tidak dikenal linker TinyCC arm64. long double aarch64 itu
#    quad-precision, jadi helper __extenddftf2 dkk diambil dari
#    libclang_rt.builtins bawaan NDK saat link akhir.
mkdir -p "$work/musl"
tar xzf "$repo/vendor/musl.tar.gz" --strip-components=1 -C "$work/musl"
(cd "$work/musl" && ./configure --prefix="$work/sysroot" --disable-shared \
    --target=aarch64-unknown-linux-musl \
    CC="$clang --target=aarch64-unknown-linux-musl" \
    AR="$ndk_bin/llvm-ar" RANLIB="$ndk_bin/llvm-ranlib" \
    CFLAGS='-Os -fno-pic -fno-pie -ffunction-sections -fdata-sections -fno-asynchronous-unwind-tables' \
    >/dev/null && make -s -j4 && make -s install)
lib="$work/sysroot/lib"

# 2. Tangkap C hasil generate gw persis seperti backend --release
#    (wrapper CC menyalin program.c sebelum meneruskan ke cc asli).
cat > "$work/ccwrap.sh" <<EOF
#!/bin/sh
for a in "\$@"; do case "\$a" in *.c) cp "\$a" "\$GW_CAPTURE_C";; esac; done
exec cc "\$@"
EOF
chmod +x "$work/ccwrap.sh"
GW_CAPTURE_C="$out/generated-stok.c" CC="$work/ccwrap.sh" \
    "$repo/gw" build --release "$repo/examples/stok.gw" -o "$work/stok-x86" 2>/dev/null
GW_CAPTURE_C="$out/generated-contoh.c" CC="$work/ccwrap.sh" \
    "$repo/gw" build --release "$here/contoh.gw" -o "$work/contoh-x86" 2>/dev/null
"$work/stok-x86"
"$work/contoh-x86"

# 3. Runtime Gwejh untuk aarch64 (flag sama seperti tools/native.sh).
"$clang" --target=aarch64-unknown-linux-musl --sysroot="$work/sysroot" \
    -std=c99 -Os -Wall -Wextra -fno-pie -fno-pic \
    -ffunction-sections -fdata-sections -fno-asynchronous-unwind-tables \
    -I"$repo/runtime" -c "$repo/runtime/gw.c" -o "$work/gw-aarch64.o"

# 4a. Link statis pola --release (ld.lld menggantikan cc/ld host).
for name in stok contoh; do
    "$clang" --target=aarch64-unknown-linux-musl --sysroot="$work/sysroot" \
        -std=c99 -O2 -fno-pie -fno-pic -ffunction-sections -fdata-sections \
        -c "$out/generated-$name.c" -o "$work/generated-$name.o"
    "$ndk_bin/ld.lld" -static --gc-sections -s -o "$out/$name-aarch64" \
        "$lib/crt1.o" "$lib/crti.o" "$work/generated-$name.o" \
        "$work/gw-aarch64.o" -u memcpy -u memmove -u memset \
        "$lib/libc.a" "$builtins" "$lib/crtn.o"
done

# 4b. Partial link runtime.o aarch64, persis pola tools/native.sh,
#     lalu link pola backend default: arm64-tcc cross dari vendor
#     (+ patch relokasi LDST, lihat tcc-arm64-ldst.patch).
"$ndk_bin/ld.lld" -r -o "$out/runtime-aarch64.o" \
    "$lib/crt1.o" "$lib/crti.o" "$work/gw-aarch64.o" \
    -u memcpy -u memmove -u memset "$lib/libc.a" "$builtins" "$lib/crtn.o"

mkdir -p "$work/tcc"
tar xjf "$repo/vendor/tcc.tar.bz2" -C "$work/tcc"
(cd "$work/tcc" && patch -p1 < "$here/tcc-arm64-ldst.patch" >/dev/null \
    && ./configure --prefix="$work/tcc-install" --enable-cross \
        --config-bcheck=no --config-backtrace=no >/dev/null \
    && make -s -j4 arm64-tcc)
"$work/tcc/arm64-tcc" -version
for name in stok contoh; do
    "$work/tcc/arm64-tcc" -nostdinc -nostdlib -static \
        "$out/generated-$name.c" "$out/runtime-aarch64.o" \
        -o "$out/$name-aarch64-tcc"
done

# 5. Verifikasi bentuk ELF (menjalankannya butuh qemu-aarch64 / mesin
#    ARM64, keduanya tidak ada di VPS ini).
{
    for f in "$out/stok-aarch64" "$out/contoh-aarch64" \
             "$out/stok-aarch64-tcc" "$out/contoh-aarch64-tcc" \
             "$out/runtime-aarch64.o"; do
        file "$f"
        readelf -h "$f" | grep -E 'Class:|Data:|Type:|Machine:'
        if readelf -l "$f" 2>/dev/null | grep -qi interp; then
            echo "INTERP: ADA (dinamis!)"
        else
            echo "INTERP: tidak ada (statis)"
        fi
        ls -la "$f"
        echo
    done
} | tee "$out/verify.txt"
(cd "$out" && sha256sum stok-aarch64 contoh-aarch64 stok-aarch64-tcc \
    contoh-aarch64-tcc runtime-aarch64.o > SHA256SUMS && cat SHA256SUMS)
echo "ARM64_OK"
