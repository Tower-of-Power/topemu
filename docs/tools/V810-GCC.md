<!-- SPDX-License-Identifier: MPL-2.0 -->
# GNU V810 toolchain for PC-FX

[jbrandwood/v810-gcc](https://github.com/jbrandwood/v810-gcc) provides patched
binutils 2.27, GCC 4.9.4 and newlib 2.2.0-1. TopEmu's
[PC-FX mailbox fixture](../../testroms/pcfx/README.md) uses `v810-as`,
`v810-ld` and `v810-objcopy` from binutils. The boot program has no runtime
library dependencies.

## Pin

| Item | Value |
| --- | --- |
| Revision | [`7d37f0ed46d862c81e309136b441994f18a0af25`](https://github.com/jbrandwood/v810-gcc/tree/7d37f0ed46d862c81e309136b441994f18a0af25) |
| Target prefix | `v810-` |
| Licences | GNU binutils and GCC tools are GPL-3.0-or-later. GCC runtime files carry the GCC Runtime Library Exception where stated. Newlib uses per-file licences collected in `COPYING.NEWLIB` and `COPYING.LIBGLOSS`. See the notices in the pinned archives and patches. The wrapper scripts have no separate repository-wide licence declaration at the pin. |
| ELF format | `elf32-v810`, ELF32 little-endian, `EM_PCFX_V810 = 0x9081` (36993) |
| Debug lines | DWARF 2 `.debug_line` from `v810-as --gdwarf-2` |

The [V810 binutils patch](https://github.com/jbrandwood/v810-gcc/blob/7d37f0ed46d862c81e309136b441994f18a0af25/patch/binutils-2.27-v810.patch)
sets BFD's machine ID, selects little-endian ELF and calls
`dwarf2_emit_insn` at each instruction. Upstream binutils 2.27
`gas/dwarf2dbg.c` writes line table version 2. The GCC V810 backend selects
DWARF as its debug format. Use `-gdwarf-2` explicitly when generating C
fixtures that need that version.

## Build on Linux

Use a fresh scratch checkout on x86-64 Linux. The scripts need Bash, Git,
GCC and G++, make, flex, bison, gperf, autoconf, texinfo, patch, tar, gzip
and bzip2. The exact source archives are tracked in the pinned checkout.
Check them before running upstream's prepare scripts.

```sh
git clone https://github.com/jbrandwood/v810-gcc.git v810-source
cd v810-source
git checkout --detach 7d37f0ed46d862c81e309136b441994f18a0af25
sha256sum --check <<'HASHES'
369737ce51587f92466041a97ab7d2358c6d9e1b6490b3940eb09fb0a9a6ac88  archive/binutils-2.27.tar.bz2
48602a72aaec8e1dabc33ec0622739d3ad585b7f0ec480eebdc1d724822b7cfd  archive/cloog-0.18.5.tar.gz
6c11d292cd01b294f9f84c9a59c230d80e9e4a47e5c6355f046bb36d4f358092  archive/gcc-4.9.4.tar.bz2
5275bb04f4863a13516b2f39392ac5e272f5e1bb8057b18aec1c9b79d73d8fb2  archive/gmp-6.1.2.tar.bz2
6b8b0fd7f81d0a957beb3679c81bbb34ccc7568d5682844d8924424a0dadcb1b  archive/isl-0.18.tar.bz2
617decc6ea09889fb08ede330917a00b16809b8db88c29c31bfbb49cbf88ecc3  archive/mpc-1.0.3.tar.gz
cf4f4b2d80abb79e820e78c8077b6725bbbb4e8f41896783c899087be0e94068  archive/mpfr-3.1.6.tar.bz2
c1d53fd1765d955ac513aa6e2f576455ee7507072d400314495c8a8a26ebc8ec  archive/newlib-2.2.0-1.tar.gz
HASHES
```

With the hashes verified, run the two binutils stages. For the full C
toolchain, use a fresh checkout with the same verified archives and run
`bash build_compiler.sh`, which builds binutils, bootstrap GCC, newlib and
final GCC in that order. Each installed tool should report its pinned
version.

```sh
bash step1_prepare_binutils.sh
bash step2_make_binutils.sh
./v810-gcc/bin/v810-as --version
./v810-gcc/bin/v810-ld --version
./v810-gcc/bin/v810-objcopy --version
```

The upstream staging prefix is `./v810-gcc`. The final pass chooses the
install location and points `V810_GCC` at that prefix. Keep the toolchain
along with its applicable notices and remove the scratch checkout and build
tree when finished. TopEmu distributes the recipe and original fixture
sources.

## Verify the fixture output

The qualification above comes from the pinned source. The final pass
builds the ELF and checks its header, symbols and resolved line table:

```sh
export V810_GCC=/path/to/install
testroms/pcfx/build.sh /path/to/output
"$V810_GCC/bin/v810-readelf" -h -Ws /path/to/output/mailbox.elf
"$V810_GCC/bin/v810-readelf" --debug-dump=rawline /path/to/output/mailbox.elf
"$V810_GCC/bin/v810-readelf" --debug-dump=decodedline /path/to/output/mailbox.elf
```

Expect ELF32 little-endian, machine `0x9081` (header bytes `81 90` at
offset `0x12`), entry `0xfffffff0` and DWARF 2. The line table should map
instructions to `mailbox.s` at both `0xfff00000` and `0xfffffff0`. Keep the
ELF with its symbols and debug sections intact for the debugger tests.
