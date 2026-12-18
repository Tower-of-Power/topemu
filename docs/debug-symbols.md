# Mega Drive debugger symbols and source

Place sidecars next to the cartridge with the same base name. For
`game.md`, the debugger searches for these files:

| Sidecar | Accepted output |
| --- | --- |
| `game.sym`, `game.map` | TopEmu text map (`m68k HEX name` or `z80 HEX name`), SjASMPlus `--sym`, or z88dk z80asm `-m` / `-s` |
| `game.lst` | vasm old listing, or SN Systems ASM68K 2.53 fixed-column listing (explicit global labels) |
| `game.sld`, `game.sld.txt` | SjASMPlus version 1 `--sld` (Z80 instruction starts) |
| `game.elf` | Linked 68000 or Z80 ELF, with 68000 DWARF source lines when present |

For z88dk, prefer a linked `-b -m` map. If both z88dk outputs are present,
the linked map takes precedence because the `-s` table holds section offsets.
A TopEmu text map takes precedence over assembler/ELF bindings for the same
CPU and name. Import failures are reported in the debugger.

For SjASMPlus, assemble inside a virtual device to emit SLD traces. Keep the
source files beside the sidecar or in its subdirectories. Select **Z80** to
see the current source, or enter `file:line` in **Break at**. A basename works
when unique. SLD tracks instruction starts in the Z80 RAM aperture
(`$0000–$3FFF`), including explicitly assembled mirror addresses. Traces with
ambiguous pages or locations are omitted.

Open **Symbols** to search the selected CPU by name, hexadecimal address, or
origin file. Select a row with the mouse or keyboard to jump to its listing,
set an instruction breakpoint, or open a memory window at the address. Z80
symbols beyond physical RAM (`$0000–$1FFF`) carry a note. Bank-window actions
use the currently mapped bank. Values above `$FFFF` are visible in the list
with their full value.

# Atari 2600 debugger symbols and source

The importers live in `top_probe::a2600` (`crates/top-probe/src/a2600/`). Its
module header is the specification; this page lists what each file gives you.
The sidecars are files the assembler already writes next to the image, so a
program needs no extra step beyond asking for them.

| Assembler | Command-line options | Gives |
| --- | --- | --- |
| DASM | `-s game.sym -l game.lst` | labels (`.sym`), with banks and source lines when the listing comes along |
| batari Basic | the symbol and listing files `2600basic.sh` writes, `game.bas.sym` and `game.bas.lst` | the same, with lines of the `.bas` source |
| ca65/ld65 (cc65) | `ca65 -g`, `ld65 --dbgfile game.dbg` | labels, banks and source lines, C lines included |
| ACME | `--symbollist game.sym` or `--vicelabels game.vice`, and `--report game.rep` | labels; with the report, banks and source lines |
| 64tass | `--labels game.lbl` (add `--vice-labels` to list locals), and `--list game.lst` | labels; with the listing, banks |
| TopEmu text map | `a2600 [BANK:]ADDRESS name` per line, in hexadecimal | names, with an optional bank |

## Banks

The 6507 sees 13 address lines, so `$F000`, `$D000` and `$1000` are one bus
address, and a bank-switched cartridge puts several banks behind it. A symbol or
source row in the cartridge window therefore carries an **image offset**, the
position of its byte in the assembled file. The bank-qualified spelling is
`BANK:ADDRESS`, with `BANK` the image offset divided by 4096 (`1:F000` is
`Bank1Entry` in the fixtures). Mappers with other bank sizes still use the
image offset.

- DASM, ACME and 64tass print the program counter before relocation (`ORG`,
  `* =`) in their listings. The image offset is that address minus the lowest
  cartridge address the listing emits or starts at, so list the banks in image
  order, as `-f3` and `-f plain` write them.
- ld65 records where each segment lands in the output file, so a `.dbg` file
  needs nothing else.
- A label file without a listing keeps bus addresses only. It still names
  registers, RAM and any cartridge address that no other bank shares.
- Registers, RIOT RAM and cartridge RAM have no image offset.

## What each importer skips

- Values above `$FFFF` (DASM lists constants beside labels) are not addresses and
  are counted in a warning.
- DASM and ACME list a constant such as `COLUBK = $09` with the labels, and the
  importers keep it as a name at `$0009`.
- batari Basic's numbered statement labels (`.L0`, `.L1`, and so on) are not
  names. The listing maps them to lines of the `.bas` file instead.
- ACME's symbol list leaves out cheap local labels. The 64tass VICE list and the
  ld65 file keep them as `global:local` and `global:@local`.
- llvm-mos writes its debug information as DWARF in an ELF file. It is not
  imported yet.
- No importer reads source text: a host loads it from the path the sidecar
  records.
