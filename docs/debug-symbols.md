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

## Scoped MD-family imports

In MCP, discover a CPU window with [`symbols.scope`](tools/mcp.md#md-family-windows-and-names).
This works at a stopped cut before starting coverage. Pass its `scope` object
and the same CPU to `symbols.load`, `symbols.export` or `cpu.disassemble`.
Map addresses are logical hexadecimal addresses in the CPU's own units.

| Board | CPU IDs | What distinguishes a binding |
| --- | --- | --- |
| Mega Drive | `m68k`, `z80` | ROM bank and physical offset, SRAM lanes, work RAM, sound RAM and the Z80 bridge |
| SVP cartridge | also `ssp1601` | Program words in IRAM, cartridge or supplied IROM |
| Mega CD | also `mcd-m68k` | BIOS, banked Main PRG or Sub PRG, 2M ownership and 1M packed, cell or dot mapping |
| 32X | adds `sh2-master`, `sh2-slave` to MD | RV and ROM bank selects, vector overlay, private boot ROMs, SDRAM and video storage |
| 32X CD | both expansion CPU sets | Disc or cartridge selection, with separate CD and adapter store identities |

Each import replaces one window, except a [linked SH-2
ELF](tools/mcp.md#sh-2-elf-programs), which fills every window of one CPU that
shows its storage. The same CPU address can have distinct names in different
SSF2 banks. Both SH-2s can name the same SDRAM byte independently, as can
cached and cache-through aliases. An import stays
attached to the physical slot across RAM writes. Timeline resets and state
loads clear session imports. A missing grant, unbacked program word or
unproven mapping can leave an address unavailable.

### Optional hardware names

Set `md_annotations` to `true` for names on assigned vector slots, device
ports and decoded address operands. The Main and Sub 68000 have separate
vector tables. The Z80 uses its sound bus. The CD gate array, Sub PCM and
32X adapter and SH-2 peripherals require the corresponding board and CPU.
A port name identifies the hardware address even if the device is disabled.
It says nothing about whether a particular transfer would succeed.

Exact scoped names take precedence. An unguarded live lookup can also use
an exact MD sidecar name. Built-ins are display metadata and never enter
the imported symbol table, source files, coverage or machine state.

# NES debugger symbols and source

Place sidecars beside the cartridge image. For `game.nes`, the native session
looks for these names through the host reader passed to
`NesSession::nes_load_symbols`.

| Sidecar | What it imports |
| --- | --- |
| `game.mlb` | Mesen and Mesen 2 labels and comments for CPU registers, internal RAM, PRG-ROM, work RAM, and save RAM |
| `game.nes.ram.nl`, `game.nes.N.nl` | FCEUX NameLists with CPU RAM and register addresses, or a hexadecimal 16 KiB PRG page number in place of `N` |
| `game.dbg` | ld65 `--dbgfile` v2 labels, scopes, and assembly and cc65 C lines |
| `game.elf` or `game.nes.elf` | llvm-mos linked ELF32 names and uncompressed DWARF lines |
| `game.lst` | asm6 or NESASM listing labels and locations |

A missing sidecar is normal. The loader reports individual import errors and
continues with the other files. The host resolves recorded source paths within
the image directory. asm6 omits source filenames and line numbers, so its
excerpt uses the listing itself. NESASM uses the source filenames and line
numbers when the listing includes file markers.

The debugger resolves PRG names and lines through the current physical mapping,
so banks can use the same CPU address. Logical CPU names fill in when there is
no applicable physical name. Address ranges and comments are available in
the disassembly and symbol table. The source view can interleave the currently
mapped instructions. Sidecar imports and queries use the session's immutable
debugger view.

Pass the original iNES header so that ld65 output offsets account for a trainer
and Mesen cartridge RAM names use the image's RAM type. For NES 2.0 images with
both kinds of cartridge RAM, the symbol table retains both address spaces for
lookup by name. CPU-address projection of those cartridge RAM names requires
a debugger view that distinguishes the two kinds of RAM.

# Atari 2600 debugger symbols and source

This page is part of the [Atari 2600 debugger guide](debug-atari-2600.md#names-and-source).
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
| llvm-mos | `mos-atari2600-4k-clang -Os -g -o game.bin game.c` (or `mos-atari2600-3e-clang`); the linker also writes `game.bin.elf` | names from the symbol table, banks, and lines of the C source from the DWARF line table |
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
- llvm-mos links a switchable ROM bank at an address whose bits above 16 carry the
  bank number (`0x01013000` is bank 1 of the SDK's 3E layout), so a line of a banked
  function names its bank. The ELF does not say how the linker packed the image, so
  the debugger uses the image length and bank length of the cartridge it started.
- A label file without a listing keeps bus addresses only. It still names
  registers, RAM and any cartridge address that no other bank shares.
- Registers, RIOT RAM and cartridge RAM have no image offset.

## Sidecars beside the cartridge

Place the files next to the image with its base name, as for the Mega Drive. For
`game.bin` the debugger looks for `game.map`, `game.sym`, `game.lbl`, `game.vice`,
`game.lst`, `game.rep` and `game.dbg`, and the ELF file of an llvm-mos program as
`game.bin.elf` (the linker's name for it) or `game.elf`. batari Basic names its files
`game.bas.sym` and `game.bas.lst`, so a `game.bas.bin` image finds them. The text of a
file, not its extension, says which importer reads it, and a listing is read with the
label file of the same assembler. If two listings could go with one label file (a
`.lst` of one assembler beside a `.rep` of another), the one that gives the most of the
label file's cartridge labels a bank is read, and the debugger's symbol messages say
which one was left out. A TopEmu text map is read first, so its names win. A file that is
no symbol file (a `.lst` or `.rep` from another tool is left unread, without a
message), or that fails to import, is reported in the debugger's symbol messages and
the others still load. Source files are read from the directory beside the
image, at the paths the sidecars record, and never from outside it. Only files with a
source extension are read (`.asm`, `.s`, `.inc`, `.c`, `.h` and `.bas` among them).

The sidecars are display data. Loading them changes nothing about a run: the machine
never reads them, and a game with none behaves as before.

## What the debugger shows

A name is the nearest symbol at or before an address, and the distance from it. In the
cartridge window it is looked up by the image offset of the byte, so one `$F000` in
two banks is two names. The debugger knows that offset from the mapping at the stop
(the listing, the location, the source excerpt) or from the bank a trace or profile row
was fetched from.

| Page | Shows |
|---|---|
| CPU location and listing | The name and distance at the program counter, and at the target of a branch, `JSR` or `JMP`. A branch names the target in the bank mapped now. |
| Source | The lines around the current instruction, from the text of the source file, with the file and line. With **Interleave disassembly**, the instructions of each line. The instructions of a line in a bank that is not mapped are left out. A line that produced code can hold a breakpoint, which stops at every address the line produced in the bank that is mapped ([Atari 2600 debugger](debug-atari-2600.md#breakpoints-on-a-source-line)). |
| Instruction trace | The name, qualified by the bank (`1:Bank1Entry+$2`), after each row. |
| Profiler | The name of each function entry and of each hot address. |
| Code and data coverage | The name at the first byte of each row of the ROM table, whose offsets are image offsets. |
| Step source | See [Atari 2600 debugger](debug-atari-2600.md). |

A routine the sidecars have no lines for, such as a kernel assembled without a listing,
is not a line. A source step passes through it to the next line it knows, and a step
that starts there is one instruction.

## What each importer skips

- Values above `$FFFF` (DASM lists constants beside labels) are not addresses and
  are counted in a warning.
- DASM and ACME list a constant such as `COLUBK = $09` with the labels, and the
  importers keep it as a name at `$0009`.
- batari Basic's numbered statement labels (`.L0`, `.L1`, and so on) are not
  names. The listing maps them to lines of the `.bas` file instead.
- ACME's symbol list leaves out cheap local labels. The 64tass VICE list and the
  ld65 file keep them as `global:local` and `global:@local`.
- No importer reads source text: a host loads it from the path the sidecar
  records.

## llvm-mos

The importer reads the linked ELF file (`game.bin.elf`, or `game.elf`) of the SDK's
`mos-atari2600-4k` and `mos-atari2600-3e` targets: the symbol table and the DWARF line
table. The fixtures are built from our own C sources with SDK v23.4.0. Compile with
`-g`, and with `-fdebug-prefix-map=$PWD=.` if you want the source paths relative, so
that the debugger finds `game.c` beside the image.

- Names: functions, objects and local labels in allocated sections. Absolute symbols
  (the linker's constants), `.L` labels and symbols outside sections are skipped.
  Where a function or object shares an address with an untyped marker such as
  `__bss_start`, the function or object is the name shown.
- Lines: a row covers the bytes up to the next statement row, rows of one line that
  touch are one row, and the compiler's non-statement rows belong to the row before
  them. A file under the compilation directory is named relative to it.
- Banks: a bank-qualified byte is bank number times the cartridge's bank length plus
  its place in the bank. The fixed part of a banked program is the last bank of the
  image. Other mappers are assumed to pack the same way; a program laid out by its own
  link script may get wrong bank names.
- If the line table cannot be read (compressed DWARF, for instance) the names still
  load and the symbol messages say why there are no lines.

## Exporting source

The reverse direction, from the code and data logger's coverage to DASM source, is
described in [Atari 2600 debugger](debug-atari-2600.md). The names
the sidecars gave label the export: only names that are plain identifiers and no
mnemonic or directive are written, so a local label such as `.again` or a ca65 scope
(`outer::name`) is left out. When a jump, branch, data operand or vector points at its
byte, a generated `Code<bank>_<address>` or `Data<bank>_<address>` label stands in.

# Neo Geo Pocket debugger symbols

The Pocket debugger names addresses of both of its CPUs: the TLCS-900/H main CPU and
the sound Z80. The importer lives in `top_probe::ngp` (`crates/top-probe/src/ngp.rs`).
Its module header is the specification. The only format is the TopEmu text map:

| Sidecar | Accepted output |
| --- | --- |
| `game.map`, `game.sym` | TopEmu text map: `tlcs900 HEX name` or `z80 HEX name` per line |

```text
# One name per line, the address in hexadecimal. `#` starts a comment.
tlcs900 200040 Start
tlcs900 200100 MainLoop
tlcs900 007000 SoundMailbox   # shared RAM, as the main CPU sees it
z80     0000   SoundInit      # the same bytes, as the Z80 sees them
z80     0010   SoundTick
```

Place the file next to the cartridge with its base name (`game.ngc` is paired with
`game.map` and `game.sym`, the extensions in `SIDECAR_EXTENSIONS`). The text of a file,
not its extension, says it is a text map. A file that is no text map, or that fails to
import, is reported as a symbol message and the others still load
(`NgpSymbols::import`). An error names the file and the line, and a file imports whole
or not at all. The debugger session takes the result with `NgpDebugSession::set_symbols`.
The desktop app does not read the sidecars yet: it has no Pocket launch path, and the
launch that adds one reads the files and calls `import`.

- A `tlcs900` address has 24 bits (`FFFFFF` at most) and a `z80` address 16 (`FFFF`).
  The Z80's map puts the 4 KiB shared RAM at `0000..0FFF`, the same bytes as
  `007000..007FFF` on the main CPU, so a shared RAM byte can have a name under each
  CPU.
- A name is unique within a CPU. The same name may be used once under each tag. Several
  names at one address are allowed: the first in file order is displayed.
- A name is the nearest symbol at or before an address, and the distance from it. It
  never reaches 64 KiB or more past its address, so a work-RAM name does not label
  cartridge code.
- Names are display data. Loading them changes nothing about a run: the machine never
  reads them.

## What the debugger shows

| Page | Shows |
|---|---|
| CPU location and listing | The name and distance at the program counter of either CPU, and the name at the target of a TLCS-900/H jump, branch or call with a fixed target, or of a Z80 relative jump (`JR`, `DJNZ`). A target held in a register or in memory, and the target of an absolute Z80 `JP` or `CALL`, is not named. |
| Instruction trace | The name and distance after each row, from the map of the CPU that ran it. |
| Profiler | The name of each function entry and of each hot address. |
| Code and data logger | The name at the first byte of each row. A row of the cartridge, the BIOS, the work RAM or the shared RAM is named through its main-CPU address, never through the Z80's map. |

## Formats that are not imported

- **Toshiba linker maps, listings and objects.** The toolchain homebrew authors use is
  Toshiba's `cc900` driver with its `asm900` assembler and `tulink` linker. A community
  reference shows the linker's `.map` only as one row (`name`, a hexadecimal address, a
  section) and does not describe the rest of the file. The linked `.abs` and the objects
  are IEEE-695 binaries. No format description and no tool to write a fixture from
  our own source were available, so none of them is read. A `game.map` that is a linker
  map is reported as "not a TopEmu text map". Convert its names to a text map.
- **The open community toolchain** (`t900as`, `t900ld`) documents no symbol output.
- **ELF and DWARF.** No GCC or LLVM backend for the TLCS-900 is in use, so there is no
  ELF flavour to read.
- **Source lines.** No format that carries them is imported for either CPU, so the
  Pocket debugger shows names, not source. Z80 assembler tables (SjASMPlus, z88dk) are
  not read either: their warnings and the SLD trace rules describe the Mega Drive's
  Z80 map. Put their names in the text map.
- **No GDB stub.** GDB has no TLCS-900 architecture, so there is no remote protocol to
  offer. The debugger is the only front end.

The research for this page is dated 2026-12-18 and cites the NgpCraft developer
reference's "Build Toolchain" page. A format becomes importable when a real file from
the tool and a description of its columns are in hand.

# Neo Geo debugger symbols and source

The Neo Geo family debugger names addresses of both CPUs, the 68000 and the sound
Z80, and shows source lines for both. The first board is the Neo Geo CD. The
cartridge board reads the same sidecars through the same code
(`apps/top-app/src/launch/neo_symbols.rs`) once its session exists. The importers
live in `top_probe::symbols` (`crates/top-probe/src/symbols/`); the module header
of `sdcc.rs` is the specification of the two SDCC formats.

| Sidecar | Accepted output |
| --- | --- |
| `game.map`, `game.sym` | TopEmu text map (`m68k HEX name` or `z80 HEX name`) |
| `game.noi` | SDCC linker NoICE file (`sdld -j`): Z80 names |
| `game.cdb` | SDCC linker SDCDB file (`sdld -y`): Z80 source lines, assembly and C |
| `game.lst` | 68000 listing: vasm old format, or SN Systems ASM68K 2.53 fixed columns |
| `game.elf` | Linked 68000 or Z80 ELF, with DWARF source lines for the 68000 (ngdevkit's GCC writes these with `-g`) |

## Where the files go

Place the sidecars next to the image with its base name: `game.cue`, `.chd` or
`.iso` for a Neo Geo CD disc, and `game.neo` or a set archive `game.zip` for a
cartridge. A set directory holds them under its own name, as `set/set.map`.
Source files are read from the directory beside the sidecar, at the paths it records,
and never from outside it; only files with a source extension are read. A text map is
read first, so its names win over a tool's for the same name. A file that cannot be
read or imported is reported in the debugger's symbol messages and the others still
load. The sidecars are display data: the machine never reads them, and a game with
none behaves as before.

## Z80: SDCC output

```sh
sdasz80 -alosjy sound.s              # assembler: -j and -y add the line symbols
sdld -n -i -m -j -y sound.ihx sound.rel   # linker: writes sound.noi and sound.cdb
```

- `.noi` gives names. The linker's own bookkeeping (`s_AREA`, `l_AREA`, `$` and
  `.`-prefixed names, `module.N` line markers) is dropped. **Assembler constants
  stay**: the file does not say which names are addresses, so `PORT_CMD 0x0` is a
  name at address 0 like a label. Put real labels first in a text map if that is
  a problem. Values above `$FFFF` are skipped and counted in a warning.
- `.cdb` gives lines. A line of assembly names its module, and the importer records
  the file as `module.s`; keep the source as `module.s` beside the sidecar. A line
  of C names the source by base name. A row covers the bytes up to the next row
  (at most 32), so a line of C that became several instructions covers all of them.
  When two records share an address the later wins.
- The C record shape rests on the SDCC documentation and a hand-written sample: the
  pinned toolchain could not compile C when this was written (`cc1` missing), so no
  real C `.cdb` was available to check against.
- A name is the address the Z80 sees; a bank number is not part of either file. The
  Neo Geo's Z80 map is not the Mega Drive's, so the Mega Drive's "outside resident
  RAM" notes do not apply.

## 68000: ELF, vasm and ASM68K

The ELF importer is the Mega Drive's: names from the symbol table and DWARF
subprograms, and source lines from `.debug_line` (DWARF 2 to 5, uncompressed). A
68000 address is 24 bits; a name or line above `$FFFFFF` is masked as on the Mega
Drive. The listing importers are the Mega Drive's as well, so the same rules about
flat `-Fbin` assemblies and absolute origins apply. A Neo Geo CD program runs from
program RAM, so link it at the address the BIOS loads it to.

## Banked cartridge and CD overlay names

Use [scoped MCP imports](tools/mcp.md#neo-geo-symbol-windows) when a
logical address can name several programs. Desktop sidecars keep their flat
syntax. In a scoped text map the request supplies the CPU. Both parts of a
qualified address are hexadecimal.

| CPU and board | Map row | Meaning |
| --- | --- | --- |
| 68000, AES or MVS | `0:200000 First` | First byte of the switched window with selector 0 |
| 68000, AES or MVS | `P:200000 Second` | Byte at offset $200000 of the active slot's P ROM |
| Z80, AES or MVS | `6:8000 Driver` | Selector 6 in the $8000 window |
| Z80, AES or MVS | `M1:18000 Driver` | Byte at offset $18000 of M1 |
| 68000, CD | `PRG:400 Intro` | Program DRAM byte $400 of the selected installation |
| Z80, CD | `Z80RAM:0 SoundInit` | Sound RAM byte zero of the selected installation |

For a standard 3 MiB P ROM, selector 0 places offset $100000 at $200000
and selector 1 places offset $200000 there. The debugger checks the actual
board mapping, including protected windows and slot changes. Selectors
apply only to $200000–$2FFFFF and the four switched Z80 windows.

| Z80 select port read | Logical range | Bank size |
| --- | --- | --- |
| $08 | $F000–$F7FF | 2 KiB |
| $09 | $E000–$EFFF | 4 KiB |
| $0A | $C000–$DFFF | 8 KiB |
| $0B | $8000–$BFFF | 16 KiB |

Use the effective selector in `neogeo.banks`. The board applies its ROM
wrap before the debugger checks physical offsets. If several windows show
the same physical byte, select the desired window with `BANK:ADDR` or
a full scope. A CD installation keeps its original identity after an
overwrite. Live lookups use only bytes still active at the current cut.

## What the debugger shows

| Page | Shows |
|---|---|
| CPU location and listing | The name and distance at the program counter of either CPU, on every listing row, and the name at the target of a relative branch or call |
| Stops | The name of the instruction a rule or step stopped at |
| Source | The lines around the current instruction, from the CPU's own table, with the instructions of each line when **Interleave disassembly** is on |
| Break at | `file:line`, or a name. A basename works when it is unique. A line with no code binds to the next line that has some, and the breakpoint says which. It stops at every address the line's code starts at on that CPU, before the instruction runs |
| Symbols | Search each CPU's names by name, hexadecimal address or origin file |
| Trace, profile and logger rows | Where the board offers them, the name after each row. A byte of program RAM, system ROM or Z80 RAM is named through the CPU map that reaches it |

Source rows and breakpoints belong to one CPU: a `file:line` of the Z80 program is
not found in the 68000's table, and the other way round.

# Atari Lynx debugger symbols and source

This section is part of the
[Atari Lynx debugger guide](debug-atari-lynx.md#names-and-source). The 65SC02
importers live in `crates/top-probe/src/symbols/` (`cc65.rs`, `lyxass.rs`,
`newcc65.rs`) and attach to `LynxSession` as host-only metadata without arming
the observer or altering `Play`.

| Format | Importer | Gives |
| --- | --- | --- |
| `cc65` / `ca65` / `ld65 --dbgfile` (v2) | `LynxSession::add_cc65_dbg` | 16-bit 65SC02 symbols (labels before equates, `scope::name`, `parent:@local`, C `csym` aliases) and C/assembly source line spans (`type=1` C lines take precedence over `type=0` assembly; container headers `EXEHDR`/`BLLHDR`/`DIRECTORY` and uninitialized `rw` segments without `ooffs` emit no spans). |
| `lyxass` / BLL `.equ`, `.sym` | `LynxSession::add_lyxass_symbols` | 16-bit symbols from `name equ $addr`, `name = $addr`, `$addr name`, `name: $addr` and `0400 name`. Values above `$FFFF` are skipped with a warning. |
| `newcc65` (`link65`/`ra65`) & `ld65 -m` `.map` | `LynxSession::add_newcc65_map` | Validates segment tables and imports exported/global symbols in `$0000`–`$FFFF`. |

Build the project fixture in `testroms/lynx/` with `tools/build-cc65.sh` and
`OUT_DIR=/tmp/topemu-lynx-mailbox testroms/lynx/build.sh` to emit
`mailbox.lnx.dbg` and `mailbox.o.dbg` (`ca65 -g`, `ld65 --dbgfile`) without
changing the binaries. Call `LynxSession::load_symbol_sources` to load source
text for the **Source** excerpt, **Interleave disassembly**, **Step source**
(`StepUnit::Source`) and `file:line` breakpoints (`RuleSelector::SourceLine`).
See [Atari Lynx debugger guide](debug-atari-lynx.md#names-and-source) and
[ca65 CDL export](debug-atari-lynx.md#export-what-ran-as-ca65-source).

# PC-FX debugger symbols and source

The V810 reader is `top_probe::symbols::v810::V810Symbols`; the module header of
`crates/top-probe/src/symbols/v810.rs` is its specification. The desktop app
loads the sidecars of the opened disc or `HuEXE` program at launch.

| Sidecar | Accepted output |
| --- | --- |
| `game.map`, `game.sym` | TopEmu text map: `v810 HEX name` per line, `#` starts a comment |
| `game.elf` | Linked ELF of the [pinned GNU V810 tools](tools/V810-GCC.md): names, and DWARF source lines |

Files take the base name of the image (`game.cue` or `game.chd` for a disc,
`mailbox.bin` for a boot ROM). Text maps are read before the ELF file and their
names win; a conflicting ELF binding is reported. A linker map is reported as
not being a text map.

```sh
v810-as -mv810 --gdwarf-2 -o game.o game.s   # C: v810-gcc -gdwarf-2
v810-ld -T game.ld -o game.elf game.o
```

- The ELF file is 32-bit little-endian with machine `0x9081`. The registry's
  V800-series value, 36 (`EM_V800`), is accepted too.
- Addresses are the full 32-bit CPU addresses. The 1 MiB boot ROM repeats over
  `$F0000000..$FFFFFFFF`, and every address there is folded onto
  `$FFF00000..$FFFFFFFF`, where programs normally link. Main RAM is not mirrored.
- Lines resolve both ways: an address to `file:line`, and `file:line` to
  addresses. A file can be named by a unique base name, and a line with no code
  binds to the next line that has some.
- Names come from allocated sections and DWARF. `.L` labels and absolute symbols
  (a linker script's `mailbox = 0x1000`) are skipped; put those in a text map.
- A name is the nearest symbol at or before an address, less than 64 KiB away.
- Compressed DWARF and an unreadable line table keep the names and report why
  there are no lines.

# PC Engine debugger symbols and source

Place sidecars beside a HuCard image. The desktop checks `game.map`,
`game.sym` and `game.dbg` as well as `game.pce.map`, `game.pce.sym` and
`game.pce.dbg`. Missing files are normal. The debugger reports import
errors and continues with the remaining files.

| Format | What it imports |
| --- | --- |
| TopEmu text map | `huc6280 BANK:ADDR name`, in hexadecimal, with optional `#` comments |
| cc65 / ca65 / ld65 v2 | Use `-g` and `ld65 --dbgfile game.dbg`. Imports banked symbols and C and assembly line spans. Original C takes precedence over its generated assembly. |
| HuC / PCEAS | `Bank Addr Label` tables and sectioned `-gA`, `-gC` or `-gL` debug symbols, including source rows when present |
| WLA-DX | `wlalink -S` labels and, with assembler `-i` and linker `-A`, source rows |

Text maps take precedence over cc65, then plain PCEAS, sectioned PCEAS and
WLA-DX. Within a format, the base-name sidecar wins over the corresponding
appended extension. Definitions of the same name in one file can be browsed
individually by address. An ambiguous name cannot be used as a breakpoint.

`huc6280 F8:2200 mailbox` names offset `0200` of physical bank `F8`.
In the debugger, enter `F8:0200` for that bus coordinate, `2200` for a logical
CPU address or `ROM:2000` for a byte offset in the headerless HuCard image.
The live listing and source step resolve the MPR and mapper at each
instruction start. For cc65 and WLA-DX image offsets, this lets two banks
share a CPU address without sharing a breakpoint. The default 16 and 32 KiB
cc65 link layout gets the same last-page-to-front rotation as the
[cc65 PC Engine guide](https://cc65.github.io/doc/pce.html) describes.
Custom link layouts use their recorded offsets directly. WLA-DX label and
legacy line tables use 8 KiB image banks where the file has no explicit
offset. Sectioned WLA-DX line tables use the recorded ROM offset.

Use **Symbols** to search the imported names, addresses and origin files,
or enter a label or `file:line` in **Break at**. A unique basename works.
When a line has no code, the breakpoint binds to the next line with code in
that file. All starts of that line can stop execution. Source files are
read with the shared source resolver beside the image. Keep the project's
source paths there. **Step source** enters calls, passes through instructions
without source until it finds a different file or line, and stops after 60
fields if it cannot find one. Starting outside mapped source steps once.

A native CD session can bind linked offsets to a known physical payload
range with `ImageLayout::CdPayload` and `PceSession::set_pce_symbols`.
For the synthetic `testroms/pce` cooked image, the payload at offset `4096`
is 2048 bytes long and loads at `80:0000`.

Desktop CD launch loads the sidecars beside the disc image when the boot
information block places the program in MPR2 to MPR6. Linked offsets count
from the start of the first data track, and only the part of the program in
consecutive banks is bound. Overlays the program loads later are not placed.

## Guest console

The [HuC/PCEAS tool documentation](https://github.com/pce-devel/huc/blob/0230c17291c1e68508843949581afdec3d825912/doc/pce/usage-3.25.txt)
and [cc65 PC Engine runtime guide](https://cc65.github.io/doc/pce.html) do
not document a guest-to-debugger print port. To see output, open **PC Engine
debug console**, enter a logical address or a physical `BANK:OFFSET`, then
enable the print rule. Your program can write ASCII bytes to that address.
LF ends a line, CR is ignored and other control or non-ASCII bytes appear
as a replacement character. The write still reaches its usual bus target.
The console starts disabled and retains only writes that survive a
debugger stop or replay.
# PC-FX debugger symbols and source

Place sidecars next to the disc image with the same base name. For
`game.cue` (or `game.chd` or `game.m3u`), the debugger looks for:

| Sidecar | Accepted output |
| --- | --- |
| `game.map`, `game.sym` | TopEmu text map, one `v810 ADDRESS name` per line, the address in hexadecimal; `#` starts a comment |
| `game.elf` | Linked little-endian ELF32 V810 executable of the [GNU V810 toolchain](tools/V810-GCC.md), with DWARF source lines when present |

Build with `-g` to get source lines. A text map's name wins over the ELF's.
Import failures are reported in the debugger and the other files still load. A
file named explicitly replaces the search beside the image: the headless `open`
command takes a PC-FX disc or a `HuEXE` program (`game.ex`, `game.huexe`, whose
sidecars are `game.map`, `game.sym` and `game.elf`) and its `symbols` field. A
file is a text map or an ELF by its content, whatever its extension.

Source files are read from the ELF's directory and the compilation directory it
records, as for the other systems.

Names appear in the listing, beside branch targets, and in **Symbols**, which
searches by name, address or origin file. Set a breakpoint there, enter a name
(or `v810:name`) in **Break at**, or enter `file:line`. A basename works when
unique, and a line without code binds to the next line that has some. Loading
new symbols removes the line breakpoints of the earlier ones.

Addresses are full 32-bit CPU addresses. The boot ROM mirrors in
`$F0000000`–`$FFFFFFFF` are folded onto `$FFF00000`–`$FFFFFFFF`, so a program
running from another mirror shows the same names and source, while a line
breakpoint names the folded address only. The format rules are in the module
header of `crates/top-probe/src/symbols/v810.rs`.

# Game Boy Advance debugger symbols and source

The desktop loads sidecars for loose GBA images. Native hosts can use
`GbaSession::gba_load_symbols` with their bounded file reader and source
resolver. For `game.gba`, the loader looks for `game.elf`, `game.map` and `game.sym`, with appended names
such as `game.gba.elf` as fallbacks. Hosts can also import the files
explicitly with `GbaSymbols::import` and install the table with
`GbaSession::set_symbols`.

| Sidecar | What it imports |
| --- | --- |
| `game.elf` | Linked little-endian ARM ELF32 symbols and uncompressed DWARF line tables. Use an unstripped devkitARM, Butano or Rust agb executable with debug info. |
| `game.map` | GNU ld link-map symbol rows beneath the memory map header, or `arm HEX name` text. |
| `game.sym` | agbcc projects' objdump-derived `address binding size name` rows, GNU nm rows and plain `address name` labels. |

The linked address identifies the running copy of an instruction. Code
placed in IWRAM or EWRAM uses its RAM address. The importer clears the Thumb
state bit on ELF function bindings and preserves odd data addresses.
Compressed debug sections retain the ELF names and return a warning. The
first imported label at an address is displayed. A name with multiple
addresses cannot be a breakpoint. CPU addresses keep their linked Game Pak
wait-state window, so a label in one ROM mirror does not cover the others.
Source breakpoints bind to
all known starts for the requested line or the next executable line.

The shared profiler reports elapsed ARM cycles from dispatch to retirement.
Its GBA wait-cost view reports extra demand-bus cycles by IWRAM, EWRAM and ROM
and counts buffered fetches. The dispatch interval can include pipeline
refills. DMA and background prefetch fills are separate from ARM demand.
The debugger console can evaluate stopped-cut expressions such as
`eval peek16le(arm, r0 + 4)`. Native hosts can configure byte-write console
capture with `GbaSession::set_guest_console`.

## Atari 5200

See [Names and source](debug-atari-5200.md#names-and-source) for supported sidecars, banked breakpoints and the symbol browser, and [assembler export](debug-atari-5200.md#export-what-ran-as-assembler-source) for using the loaded labels in a CDL listing.

## Atari XEGS

Put assembler sidecars beside a loose cartridge image, using the same stem.
The desktop and headless launchers look for `game.lab`, `game.sym`, `game.lst`
and `game.dbg`. The loader identifies files by content and limits each file
to 8 MiB, and 32 MiB for all of them. A malformed record refuses its whole
file and leaves the other sidecars available. Native hosts can
pass bytes to `A8Symbols::import` and install the result with
`A8Session::set_symbols`.

| Assembler | Supported output |
| --- | --- |
| MADS | `-t` label table and `-l` listing |
| ca65 | v2 debug info from `ld65 --dbgfile` |
| xasm | `-t` label table, either by itself or at the end of a listing |
| ATasm | `-l` symbol export and `-g` MADS-compatible listing |
| DASM | `-s` symbol file with an optional matching `-l` listing |

The CPU listing names instruction starts and branch destinations. It also
annotates operands with names for GTIA, POKEY, PIA, ANTIC and documented OS
variables in RAM. A name from a sidecar takes precedence at the same address.
**Break at** accepts an unambiguous imported code name.

For banked ROM, link or assemble a single flat cartridge payload before
wrapping it in a CART header. ld65's output offsets and those paired from DASM's listing
refer to bytes of that payload. DASM's assembly origins place bytes in the
flat output, and relocated origins give their CPU addresses. The debugger checks both the address and the mapped payload byte.
Labels without physical placement, MADS labels among them, are visible in
fixed ROM and at ordinary CPU locations where they cannot be mistaken for a
different cartridge bank. A MADS virtual bank other than 0 also has to be the
only one with a label at that address. The Atrax boards with rewired address
and data lines (`AtraxRaw` and the Atrax SDX boards) store the payload in
another byte order, so names placed by an output offset do not match there.
These symbols live in the host session and are independent of savestates and movies.

The [Atari XEGS debugger guide](debug-atari-xegs.md) covers bank-qualified addresses and CDL export on XEGS.
