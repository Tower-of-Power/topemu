# Atari 2600 debugger sidecar fixtures

Original programs, one per assembler, with the sidecar files the assemblers
wrote for them. The tests in `crates/top-probe/tests/a2600_symbols.rs` import
the sidecars. Nothing here is a ROM or a dump. The assembled images are not
committed. `SHA256SUMS` holds their hashes, so a rebuild can be checked.

Four of the programs are one stub in four dialects: two 4 KiB banks laid out
like an F8 cartridge (both banks use the bus window at `$F000`), a vector table
in each bank, a local label in each bank, a data table, and an included file
that holds one assignment. `Reset` and `Bank1Entry` therefore share a bus
address and differ only in their image offset. The `cc65` program is a small C
file with an assembly start-up stub. The `bb` program is a few lines of batari
Basic.

| Directory | Tool | Sidecars |
| --- | --- | --- |
| `dasm` | DASM 2.20.18 (release `v2.20.18`, Linux build) | `game.sym`, `game.lst` |
| `bb` | batari Basic 1.9 (GitHub archive of `master`, fetched 2026-12-17) with DASM 2.20.18 | `game.bas.sym`, `game.bas.lst` |
| `ca65` | ca65 / ld65 `V2.18 - Git 5552824` | `game.dbg` |
| `cc65` | cc65 / ca65 / ld65 `V2.18 - Git 5552824` | `game.dbg` |
| `export` | DASM 2.20.18 (as for `dasm`) | `game.sym`, `game.lst`, and `expected.asm`, the source `top_probe::a2600::export_dasm` writes for it |
| `acme` | ACME 0.97 "Zem", 11 Jul 2025 (Arch Linux package `acme-2025.07.11-2`) | `game.sym`, `game.vice`, `game.rep` |
| `tass` | 64tass 1.59.3120 (source archive, SHA-256 `a89a7b79ad234c6ea51a1c9d6c472d0f3827d01b2501b3f30cd0af9541423eef`) | `game.lbl`, `game.vice`, `game.lst` |

Every sidecar was written with the file names relative to its fixture
directory, so the paths inside them carry no machine paths. Trailing blanks
were stripped from each line afterwards. Run the commands from a copy of the
fixture directory:

```sh
dasm game.asm -f3 -ogame.bin -sgame.sym -lgame.lst
acme -f plain -o game.bin -r game.rep -l game.sym --vicelabels game.vice game.asm
64tass -C -a -f -o game.bin -L game.lst -l game.lbl game.asm
64tass -C -a -f -o game.bin --vice-labels -l game.vice game.asm
ca65 -g -o game.o game.s
ld65 -C game.cfg --dbgfile game.dbg -o game.bin game.o
```

`cc65` first compiles `main.c` with `cc65 -g -O -t none -o main.s main.c` and
deletes the `.macpack longbranch` line from the result (otherwise the debug
file records the absolute path of the cc65 installation). Then it runs
`ca65 -g` on `main.s` and on `start.s`, and links with
`ld65 -C game.cfg --dbgfile game.dbg -o game.bin start.o main.o`. No cc65
runtime library is needed: the program calls none.

`bb` is an excerpt. batari Basic's `2600basic.sh` writes `game.bas.asm` with
the kernel and its include files, and DASM lists all of it (150 KB). The
fixture keeps the listing banner, the `ORG $F000` that opens the program, the
generated rows for `game.bas`, and the start of the data that follows them. It
keeps the symbols the program defines plus a few kernel names. The excerpt
also leaves out the include file `vcs.h`, which its author asks people not to
redistribute. The Basic source was built with:

```sh
2600basic.native.sh game.bas
```

`SHA256SUMS` was made from the images of the commands above. Check it from a
directory that holds the rebuilt images under the same relative names.

`export` is the program of the DASM export test (`crates/top-probe/tests/a2600_export.rs`):
two 4 KiB banks with registers named by zero-page operands, forced absolute forms,
an undocumented encoding, an indirect jump, bank-switch hotspots and vectors. The test
rebuilds the image from the hex of its code, so no image is committed. `expected.asm` is
the exporter's output for the logged run the test describes. It was assembled with the
command of the `dasm` fixture and gave the image whose hash is in `SHA256SUMS`. To check
a change of the exporter against DASM, run the test with `TOP_DASM` set to the assembler.

## llvm-mos (`llvm-mos/`)

Two original C programs, linked with the llvm-mos SDK v23.4.0 (`clang version
24.0.0git`, LLD 24.0.0, Linux build) for the SDK's `mos-atari2600-4k` and
`mos-atari2600-3e` targets. The tests import the linked ELF files, which hold the
symbol table and the DWARF 5 line table. The ELF holds the code of the program
and of the SDK's start-up stub, so it is a build output of our own source and no
ROM. The flat images the linker writes beside it (`game.bin`, `banked.bin`) are
not committed; `SHA256SUMS` has their hashes.

- `game.c`: a frame loop with two non-inlined helpers, linked as a 4 KiB image
  (`$F000`, one bank).
- `banked.c`: one function in each of two switchable 2 KiB banks of the 3E
  layout, plus `main` in the fixed part, linked as a 32 KiB image. The DWARF
  addresses of the banked functions are `0x01013000` (bank 1) and `0x01025000`
  (bank 2).

```sh
mos-atari2600-4k-clang -Os -g -fdebug-prefix-map=$PWD=. -o game.bin game.c
mos-atari2600-3e-clang -Os -g -fdebug-prefix-map=$PWD=. -o banked.bin banked.c
```

The linker names its ELF output `game.bin.elf`. The `-fdebug-prefix-map` option
leaves the machine path out of the line table (the compilation directory is
`.`). Neither program includes an SDK header, so no other path is in the files.
The layout rule of `top_probe::a2600` (header, item 15) was checked against the
images: every loadable segment of each ELF equals the image bytes at the offset
the rule gives.
