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
