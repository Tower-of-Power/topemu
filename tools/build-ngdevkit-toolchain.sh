#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned ngdevkit-toolchain for the Neo Geo cartridge fixtures.
#
# Installs m68k-neogeo-elf binutils 2.44 and SDCC 4.4.0 (Z80 port only) under
# $TOPEMU_NGDEVKIT_PREFIX. With --with-gcc it also builds GCC 15.3.0 and
# newlib 4.0.0 for m68k-neogeo-elf. The synthetic cartridge in testroms/neogeo
# is assembly only, so the default install is enough for it.
#
# Usage: tools/build-ngdevkit-toolchain.sh [--with-gcc]
#   cache and install root: ${TOPEMU_NGDEVKIT_CACHE:-$HOME/.cache/topemu/ngdevkit}
#   install prefix:         $cache/ngdevkit-toolchain-<pin>
#
# The pin is the upstream ngdevkit-toolchain commit below plus the SHA-256 of
# every source archive its Makefile downloads. Nothing is built from an
# archive whose digest differs.
set -euo pipefail

pin=5479fbf10bfb214e1476412c62013244447a9f18
pin_sha256=918a80c357c109965f805dc427e64c3696b078614474631b4a12796a801f20ec
declare -A sources=(
    [binutils-2.44.tar.bz2]="https://ftp.gnu.org/gnu/binutils/binutils-2.44.tar.bz2 f66390a661faa117d00fab2e79cf2dc9d097b42cc296bf3f8677d1e7b452dc3a"
    [sdcc-src-4.4.0.tar.bz2]="https://sourceforge.net/projects/sdcc/files/sdcc/4.4.0/sdcc-src-4.4.0.tar.bz2 ae8c12165eb17680dff44b328d8879996306b7241efa3a83b2e3b2d2f7906a75"
    [gcc-15.3.0.tar.xz]="https://ftp.gnu.org/gnu/gcc/gcc-15.3.0/gcc-15.3.0.tar.xz fa59c1beef8995f27c4d71c1df227587189315d3e6faff1bb4306e61b0c530eb"
    [newlib-4.0.0.tar.gz]="https://sourceware.org/pub/newlib/newlib-4.0.0.tar.gz 71ffb00979ce978216debb2b037dc8b1b3d780ebc2e0fa0e2757188704291052"
    # SDCC's configure needs the Boost Graph headers. Used only when the system
    # has none. Headers only, nothing from Boost is linked.
    [boost_1_86_0.tar.bz2]="https://archives.boost.io/release/1.86.0/source/boost_1_86_0.tar.bz2 1bed88e40401b2cb7a1f76d4bab499e352fa4d0c5f31c0dbae64e24d34d7513b"
)

with_gcc=0
case "${1:-}" in
    "") ;;
    --with-gcc) with_gcc=1 ;;
    *) echo "usage: $0 [--with-gcc]" >&2; exit 2 ;;
esac

cache=${TOPEMU_NGDEVKIT_CACHE:-$HOME/.cache/topemu/ngdevkit}
[[ $cache == /* ]] || cache=$PWD/$cache
prefix="$cache/ngdevkit-toolchain-${pin:0:12}"
has() { [[ -x "$prefix/$1" ]]; }
build_binutils=0; build_sdcc=0; build_gcc=0
has bin/m68k-neogeo-elf-ld && has bin/m68k-neogeo-elf-objcopy && has bin/m68k-neogeo-elf-as || build_binutils=1
has bin/z80-neogeo-ihx-sdasz80 && has bin/z80-neogeo-ihx-sdld || build_sdcc=1
if (( with_gcc )) && ! has bin/m68k-neogeo-elf-gcc; then
    # GCC builds against the binutils build tree, so it needs that built too.
    build_gcc=1
    build_binutils=1
fi
if (( ! build_binutils && ! build_sdcc && ! build_gcc )); then
    echo "ngdevkit-toolchain ${pin:0:12} already in $prefix"
    exit 0
fi

fetch() { # name
    local name=$1 url sum
    read -r url sum <<<"${sources[$name]}"
    curl --fail --location --retry 3 "$url" -o "$name"
    printf '%s  %s\n' "$sum" "$name" | sha256sum --check --quiet
}

mkdir -p "$cache"
work=$(mktemp -d "$cache/.build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"

curl --fail --location --retry 3 \
    "https://github.com/dciabrin/ngdevkit-toolchain/archive/$pin.tar.gz" -o pin.tar.gz
printf '%s  pin.tar.gz\n' "$pin_sha256" | sha256sum --check --quiet
tar -xf pin.tar.gz
cd "ngdevkit-toolchain-$pin"

archives=(); targets=()
(( build_binutils )) && { archives+=(binutils-2.44.tar.bz2); targets+=(ngbinutils); }
(( build_sdcc )) && { archives+=(sdcc-src-4.4.0.tar.bz2); targets+=(ngsdcc); }
(( build_gcc )) && { archives+=(gcc-15.3.0.tar.xz newlib-4.0.0.tar.gz); targets+=(nggcc ngnewlib); }
# The upstream Makefile only downloads a missing archive. Put ours in place.
for name in "${archives[@]}"; do
    (cd toolchain && fetch "$name")
done

make_env=()
if (( build_sdcc )) && [[ ! -e /usr/include/boost/graph/adjacency_list.hpp ]]; then
    (cd toolchain && fetch boost_1_86_0.tar.bz2 &&
        tar -xf boost_1_86_0.tar.bz2 boost_1_86_0/boost && rm boost_1_86_0.tar.bz2)
    boost="$PWD/toolchain/boost_1_86_0"
    make_env=(CPPFLAGS="-I$boost" CXXFLAGS="-I$boost")
fi

jobs=${NGDEVKIT_JOBS:-4}
for target in "${targets[@]}"; do
    # Environment, not make variables: configure bakes them into the Makefiles.
    env "${make_env[@]}" make -j "$jobs" prefix="$prefix" "build/$target"
    make prefix="$prefix" "install-$target"
done
if [[ ! -x "$prefix/bin/m68k-neogeo-elf-as" ]]; then
    echo "m68k-neogeo-elf-as missing after install" >&2
    exit 1
fi
echo "ngdevkit-toolchain ${pin:0:12} installed in $prefix"
