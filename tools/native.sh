#!/bin/sh
# Build the two vendored libraries offline. Only needed to rebuild gw itself.
set -eu
out=$1
env=$2
root=$PWD
jobs=${NUM_JOBS:-2}
if [ "$jobs" -gt 4 ]; then jobs=4; fi

(cd vendor && sha256sum -c SHA256SUMS)
mkdir -p "$out"
stamp=$(cat vendor/SHA256SUMS tools/native.sh | sha256sum)
cd "$out"
if [ ! -f native.stamp ] || [ "$(cat native.stamp)" != "$stamp" ]; then
    rm -rf musl tcc sysroot
    mkdir musl tcc
    tar xzf "$root/vendor/musl.tar.gz" --strip-components=1 -C musl
    tar xjf "$root/vendor/tcc.tar.bz2" -C tcc
    (
        cd musl
        ./configure --prefix="$out/sysroot" --disable-shared CC=gcc \
            CFLAGS='-Os -ffunction-sections -fdata-sections -fno-asynchronous-unwind-tables'
        make -s -j"$jobs" install
    )
    (
        cd tcc
        if [ "$env" = musl ]; then
            set -- "--cc=$out/sysroot/bin/musl-gcc -static" --config-musl
        else
            set -- --cc=gcc
        fi
        ./configure --prefix=/gw "$@" --extra-cflags='-Os -fPIC' \
            --config-bcheck=no --config-backtrace=no
        make -s -j"$jobs" libtcc.a
    )
    printf '%s\n' "$stamp" > native.stamp
fi

# Partial link: package just the objects required by our ABI and by TCC's
# struct copies. The end user needs neither a libc SDK nor a system linker.
sysroot/bin/musl-gcc -std=c99 -Os -Wall -Wextra -Werror -fno-pie -fno-pic \
    -ffunction-sections -fdata-sections -fno-asynchronous-unwind-tables \
    -c "$root/runtime/gw.c" -o gw.o
lib=sysroot/lib
ld -r -z noexecstack -o runtime.o "$lib/crt1.o" "$lib/crti.o" gw.o \
    -u memcpy -u memmove -u memset "$lib/libc.a" "$lib/crtn.o"
