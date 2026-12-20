# Game Boy and Game Boy Color debugger

This guide covers the stand-alone cartridge session. The [workspace guide](debug-workspace.md)
describes the shared window and keyboard bindings. Use the same hardware model for each
reproduction. On a Game Boy Color, check whether the cartridge is running in native colour
or compatibility mode before interpreting the PPU or a bank selector.

The panel names below are the labels in the shared **Debug → Open debugger** workspace.
At `160d404e`, the desktop Game Boy wrapper exposes the APU probe outside integrity mode,
but it does not attach the full GB debugger or load symbol sidecars. Use a host that calls
`GbSession::attach_debugger` to use the full probe. The host can then use the shared
workspace or call the session and probe methods directly. See the
[desktop wrapper](../crates/top-runtime/src/launch/gb.rs) and
[session debugger](../crates/top-session/src/gb/debug.rs).

## The panels

| Panel | Use it to |
| --- | --- |
| CPU | Read the SM83 listing, registers, memory and breakpoint rules. |
| Edit & freeze | Write physical bytes, poke registers, undo or redo edits and manage freezes. |
| Search | Find a value in backing storage and freeze a match. |
| PPU (`Panel::GbPpu`) | Inspect tiles, tilemaps, OAM, palettes and LCD registers. |
| GB events (`Panel::GbEvents`) | Find a write, blocked access, interrupt source or DMA span and compare scanline timings. |
| APU (`Panel::GbApu`) | Inspect the four voices and isolate one in host playback or on the scope. |
| Mapper (`Panel::GbMapper`) | Confirm which cartridge and memory banks are mapped and inspect cartridge peripherals. |
| Trace | Read the recent instruction sequence with bank attribution. |
| Code / data | See which physical bytes ran as code or were accessed as data. |
| Profiler | Find hot instructions and functions, with banks attached to addresses. |
| Guest faults (`Panel::Faults`) | Run passive hardware checks and copy a diagnostic prompt. |

The **Graphics** layout selects **PPU**, and **Audio** selects **APU** when offered.
**KDebug console** in the top row opens the Game Boy **Console**. Panel availability
comes from the session's probe. The GB session has no GDB target.
[Panel labels and capabilities](../crates/top-ui/src/debugger/tools.rs)

## Read the listing

The SM83 listing decodes base and CB-prefixed instructions. A location such as
`02:4000` means physical bank `02` at SM83 bus address `$4000`. Banks above `$FF`
use three digits. The same bus address can show different instructions after a mapper
write. Use **Mapper** to check ROM0 as well as ROMX. Some mappers can change the bank
in the lower window.

The listing follows the active bus, including any boot overlay. A host can use
`disassemble_bank` or `peek_banked` to inspect another bank without switching the
cartridge or changing the video or work RAM selectors. A bank qualifier in an address
expression for the **SM83** memory view supplies the bus address only. Use the
physical memory view when you want to inspect a bank independently of the mapping.
[Disassembler](../crates/top-probe/src/gb.rs)

## Stop on a bug

- In **CPU**, click a listing gutter or enter a hexadecimal address such as `$4000`
  in **Break at**. These rules stop at an instruction start in any bank. With names
  loaded, enter `02:UpdateHud` to break on that label in bank 2.
- For a numeric breakpoint tied to a bank, use **Conditional rule**, enter `$4000`
  and use `bank == $02` as the **Condition**. Choose **Stop** or **Mark**, with
  **Every Nth match** or **Once** if needed, then select **Add rule**. In the session
  API, `set_banked_rule` accepts `GbBankedRule::exec_banked(2, 0x4000)`.
- To stop on a data access, a host can pass `GbBankedRule::read_range` or
  `GbBankedRule::write_range` to `set_banked_rule`. These rules take an inclusive
  bus address range and can qualify the region, bank, byte value and expression.
  Reads match data and stack accesses. Read and write stops report the access
  after its strobe. Use the session API for SM83 access rules at this revision.
  [Rule implementation](../crates/top-session/src/debug/gb.rs)

### Expressions

Conditions use wrapping signed 64-bit arithmetic, comparisons, bitwise operations
and short-circuit `&&` and `||`. Numbers can be decimal, `$hex` or `0xhex`. A
nonzero result matches. The names are case-insensitive.

| Names | Value |
| --- | --- |
| `A F B C D E H L AF BC DE HL SP PC IME` | SM83 registers, pairs and interrupt master enable. Prefix with `sm83.`, `cpu.` or `gb.` if desired. |
| `FZ FN FH FC`, `FLAG_Z FLAG_N FLAG_H FLAG_C` | Z, N, H and C flags. With a CPU prefix, also use `Z`/`ZF`, `N`/`NF`, `HF` and `CF`. Bare `H` and `C` read registers. |
| `line`/`scanline`, `dot`/`clock`, `mode`, `frame`, `tick` | Physical beam position, frame and GB tick. These also accept `ppu.` and `gb.`. |
| `bank rom_bank vram_bank wram_bank sram_bank` | Bank at PC, active ROMX, VRAM, WRAMX and SRAM bank. SRAM falls back to zero when there is no active bank. |
| `addr`/`address`, `val`/`value` | Watchpoint address and byte. Without an access, the address defaults to PC and the byte is unavailable. |
| `LCDC STAT LY LYC IF IE KEY1 VBK SVBK` and other I/O names | Side-effect-free register reads. Use bare names or an `io.` or `gb.` prefix. Aliases include `P1`/`JOYP`, `BCPS`/`BGPI`, `BCPD`/`BGPD`, `OCPS`/`OBPI` and `OCPD`/`OBPD`. |

For a bad HUD update, try `rom_bank == $02 && (STAT & 3) == 3` at the
update routine. For a WRAM write rule use a condition such as
`addr == $D120 && val != 0 && wram_bank == 2`. To inspect live bus bytes,
use `peek8($FF44)` or `peek16le($C120)`. The other widths and byte orders
are `peek16be`, `peek32le` and `peek32be`. The reads take a 16-bit bus
address, with a 32-byte total budget per evaluation. Cast a result with
`u8`, `s8`, `u16`, `s16`, `u32` or `s32`.
[Expression parser and full I/O name table](../crates/top-probe/src/expression/gb.rs)

## Step

| Control | Where it stops |
| --- | --- |
| **Step** | At the next SM83 instruction start. |
| **Step over** | After a taken CALL or RST, at the fall-through PC with the caller's stack restored and the return bank matched for ROM. For other instructions, it takes one step. |
| **Step out** | After a return that moves SP above the starting stack level. |
| **Run to cursor** | At the selected bus PC. For a bank-qualified stop use `run_to_banked` in the session API. |
| **Step source** | At a different mapped C source line, entering calls. See [Names and source](#names-and-source). |
| **Step line**, **Step field** | At the next line start or at a logical frame boundary. |
| **To beam** | Before the requested line and dot run. The GB session accepts lines 0–153 and dots 0–455 through `run_to_beam`. The shared beam widget limits its clock field to 227. |
| `step_next_interrupt` | At interrupt dispatch into the handler. This is a session API call. |

A breakpoint can interrupt a step. If a target is never reached, the step has a
60-field budget. The shared **To WSYNC** button is for the Atari 2600. The SM83
probe refuses it. [Step implementation](../crates/top-session/src/debug/gb.rs)

## Read the chips

### PPU

- **Tiles** shows 384 tiles from a selected VRAM bank with a preview palette. Hover
  over a tile for its bank, index and address. Colour hardware exposes both banks.
- **Tilemap** shows the `$9800` or `$9C00` map as a 32 × 32 tile grid. It uses
  LCDC's signed or unsigned tile addressing and, in native CGB mode, the attributes
  for bank, palette, flips and priority. The scroll outline wraps with SCX/SCY.
  The window outline shows the nominal visible area from WX/WY.
- **OAM** lists all 40 entries and highlights the PPU's latched selection of up to
  ten for the displayed line. Compare **Scan Y/X (raw)** with the current OAM row
  if DMA or a write changed the coordinates. The preview follows the configured
  8 × 8 or 8 × 16 sprite size.
- **Palettes** shows DMG BGP, OBP0 and OBP1, and on colour hardware eight BG and
  eight OBJ palettes, with raw RGB555 values on hover.
- **LCD registers** shows physical line, dot and mode alongside the reported LY
  and STAT mode. It also shows scroll and window coordinates, the internal window
  row and, on colour hardware, VBK. Use the physical position when the register
  readback is what you are investigating.

[PPU panel](../crates/top-ui/src/debugger/tools/gb_ppu.rs)

### APU

**APU** shows power and the next frame sequencer step, plus DAC and channel
enable state, length counters and generator state for the two pulses, wave and
noise. Check CH1 sweep and the envelopes on the pulse and noise channels if a
voice cuts out. CH3 shows all 16 bytes of wave RAM, the current sample position
and the wave output level.

Use **M** to mute and **S** to solo. While any solo is set, the solo selection
determines what you hear. Clearing solo restores the prior mutes. **Reset
mute/solo** restores all four channels. These controls affect host playback and
preserve the guest APU and canonical audio.

Select **Start scope** and let the game run, then pause on the sound you want.
The scope retains the latest 1,536 samples per channel at 48 kHz, a 32 ms window,
and shows each channel's digital output independently of mute or solo.
**Stop scope** discards the scope history.
[APU panel](../crates/top-ui/src/debugger/tools/gb_apu.rs) and
[monitor](../crates/top-session/src/debug/gb_apu.rs)

### Mapper

Open **Mapper** to read the mapper type, ROM bank count, ROM0 and ROMX mappings,
VRAM and WRAMX selectors, active cartridge RAM bank and RAM enable state.
Hardware-specific rows appear only when the cartridge exposes them. These cover
MBC6 split banks and NOR flash, live and latched RTC state where supported,
serial EEPROM, rumble, and accelerometer, camera or infrared state. The panel
is read-only. [Mapper panel](../crates/top-ui/src/debugger/tools/gb_mapper.rs)

## Find a timing problem

Open **GB events**, choose **Start capture**, run or step through the problem and
pause. Pick the latest finished frame, an older retained frame or the open
partial frame. Capture keeps two finished frames plus the open one and caps
events at 32,768 per frame. Check for capture gaps, event drops and older frame
evictions before relying on an empty part of the grid. **Clear history** starts
a fresh capture, and **Stop capture** discards the history.

- **Frame grid (456 × 154)** places events at a physical dot and line, with dots
  across and lines down. Lines 0–143 are visible and 144–153 are VBlank.
- **Event list** gives the same records as rows. Filter by I/O writes, blocked
  VRAM/OAM accesses, STAT/VBlank sources, OAM DMA or HDMA/GDMA. Select a mark or
  a row for its details. For STAT, check whether an enabled source rose while
  the combined interrupt line was already high. For DMA, inspect the source,
  duration and whether it completed or was restarted where applicable.
- **Mode 3 timeline** shows the per-line Mode 2 (OAM search), Mode 3 (pixel
  transfer), Mode 0 (HBlank) and Mode 1 (VBlank) bands. An ordinary visible line
  has an 80-dot Mode 2 and a 172-dot Mode 3 baseline. The first line after LCD
  enable is shorter and has no Mode 2. The detail attributes growth above 172
  to fine SCX discard, window restart, sprite fetch stalls and other dots.
  Compare sprites selected with sprites fetched, and
  use **Show only lines where Mode 3 grew (> 172 dots)** when looking for a
  shortened HBlank.

To diagnose a missing tile update, select a blocked write in the grid and
compare its dot to the mode bands on that line. The selected event carries
the recorded bank and PC where available. **Show in listing** jumps to the
bus PC. The symbol lookup uses the recorded bank, while the disassembly and
source excerpt use the current mapping. Check **Mapper** if the two disagree.
[Event panel](../crates/top-ui/src/debugger/tools/gb_events.rs) and
[event records](../crates/top-host-api/src/debug/gb_events.rs)

## Change a value

The **SM83** memory view follows the live 16-bit bus. Select **Cartridge ROM**,
**VRAM**, **Cartridge SRAM** or **WRAM** for a physical view and use its **Bank**
selector. Offsets in those views start at the beginning of the backing storage.
For example, WRAM bank 2 starts at offset `$2000`, even though the CPU sees it
at `$D000` when selected. The bank widths are 16 KiB for ROM, 8 KiB for VRAM
and SRAM, and 4 KiB for WRAM. OAM, I/O registers, HRAM and IE have separate views.
[Memory viewer](../crates/top-ui/src/debugger/memory.rs)

Use [Find and hold a value](debug-workspace.md#find-and-hold-a-value) to search
physical WRAM, VRAM, OAM, HRAM, IE or flat cartridge SRAM. Pause, choose the
space, start the search, then run and refine it after the value changes. Use
**Freeze** on a current result, or **Freeze current bytes** in **Edit & freeze**.
The host must enable `set_freeze_allowed` for freezes. A freeze reasserts the
stored bytes at logical frame boundaries and stays with the physical bank.

With `set_mutation_allowed` enabled, **Write bytes** edits backing storage in
the same physical spaces. ROM, the boot overlay, I/O ports and the logical bus
are read-only for edits. Writes to flat SRAM are allowed where available,
including MBC2 with the value masked to its low nibble. EEPROM and TAMA5 storage
are excluded. The IE backing byte has its own writable space.

SM83 register edits are atomic and require a canonical cut before a base opcode
fetch has strobed. The supported names are `A F B C D E H L AF BC DE HL SP PC IME`.
Writes mask off the low nibble of F, including writes through AF. IME accepts
zero or one. Changing IME clears a pending EI delay, while other register
changes preserve it. Undo and redo require a matching cut, debug epoch and
values. [SM83 storage and register contract](../crates/top-core/src/gb/debug.rs)

## Record a run

| Tool | What to look for |
| --- | --- |
| **Track last writer** | Turn it on before reproducing the write and select the byte in the memory viewer. Attribution is per physical byte. It records observed SM83 stores and admitted debugger edits. For an SM83 bus selection the current mapping determines which physical byte is queried, and a writer PC is a bus address. Missing coverage can leave the writer unknown. |
| **Trace** | Choose **Start trace** before the bug. The bounded SM83 log gives instruction bytes, tick, PC and bank where applicable. **Registers** captures AF and SP only. Other fields in the shared register display are placeholders. **Clear trace** starts over, and **Stop and discard** releases the log. |
| **Code / data** | Choose **Start logging**, then run the path of interest. ROM, WRAM, VRAM, OAM, HRAM and flat SRAM are tracked by physical offset. Flags distinguish code starts, operands (including the CB sub-opcode), data or stack reads and writes, and code later overwritten in RAM. A byte can have several flags. Use `cdl_read_bank` and `cdl_bank_summary` for a specific ROM, VRAM, SRAM or WRAM bank. |
| **Profiler** | Choose **Start capture** and look under **Functions** or **Hot PCs**. Rows carry a bank where applicable. The session API offers aggregate `profiler_bank_totals`. The profiler charges elapsed GB ticks at 16,777,216 Hz from one instruction start to the next, including waits. Taken CALLs and RSTs and interrupt dispatches open call frames, and returns close them. Self time excludes callees and inclusive time counts each active frame. A tilde marks inferred costs. Check the gaps and losses before interpreting a partial capture. |

Capture starts when armed, and switching tabs keeps it running. Coverage describes
the run you recorded. An unexplored byte can still be code.
[Trace and writer tracking](../crates/top-session/src/debug/gb_tools.rs),
[coverage](../crates/top-session/src/debug/gb_cdl.rs) and
[profiler](../crates/top-session/src/debug/gb_profiler.rs)

## Names and source

Keep the sidecars from the exact cartridge build you are debugging. Arrange them
next to `game.gb` (or `game.gbc`) under the common stem `game` for the host to
read. The importer takes the filename and text via `add_symbol_sidecar`. Import
in precedence order, normally `.sym`, `.noi`, `.map` and `.cdb`. The first
name imported at an address is the display name. Later names at the same address
are aliases. A malformed sidecar is rejected as a unit.

| Toolchain | Accepted output |
| --- | --- |
| RGBDS | `.sym` labels use hexadecimal `bank:address name`. `.map` labels use hexadecimal addresses under decimal bank headings. Numeric constants in `.sym` are skipped. |
| GBDK-2020 | NoICE `.noi` definitions and ASxxxx `.map` symbols use linked addresses, with packed banks above the low 16-bit address. SDCC `.cdb` supplies C source lines from `L:C$` records whose bus addresses are below `$8000`. Assembly line records are skipped. |
| WLA-DX | `.sym` imports the `[labels]` and `[symbols]` address tables. Definitions, breakpoint directives and assembly line metadata are skipped. |

A match stays within its bank and bus window. Use a unique label or qualify it
as `BB:label` when the same name is in several banks. The listing resolves
the current instruction and branch targets, and trace and profile rows can
resolve captured addresses. The **Source** excerpt follows the PC. Use
**Interleave disassembly** to see instructions for the source lines in the
current mapping.

For C source text, the host calls `load_symbol_sources` with a
`SourceResolver` rooted at the source directory. The importer accepts relative
C and header paths under that root. C line ranges extend to the
next record within the same bank and window, up to 32 bytes. A trailing row
covers one byte. **Step source** passes through unmapped code until it reaches
a different mapped line. If you start on an unmapped instruction, it takes one
instruction step. Break on a label or address for GB. The C source rows offer
an excerpt and stepping.
[Importers](../crates/top-probe/src/gb_symbols/mod.rs) and
[source projection](../crates/top-session/src/debug/gb_symbols.rs)

## Use the homebrew console

Open **KDebug console** and select **Capture GB debug console**. This enables
both hooks, which start off. A host can use `Probe::set_gb_console` to enable
the breakpoint and message hooks separately.

- `ld b,b` (`$40`) stops before the instruction. Continue to let it execute.
- `ld d,d` (`$52`) starts a message when followed by a forward `jr` over a
  block beginning with the little-endian word `$6464`. An untagged self-load
  executes normally. CB-prefixed instructions do not trigger either hook.

| Message type after `$6464` | Payload skipped by the jump |
| --- | --- |
| `$0000` | Inline text, ending at NUL or at the end of the jump span. The forward jump leaves room for at most 123 text bytes. |
| `$0001` | Little-endian 16-bit address followed by little-endian 16-bit bank. The debugger reads the NUL-terminated text from that bank without switching it. The read stops at the window boundary, except a bank-zero WRAM0 pointer can continue into active WRAMX. |

Format tokens are case-insensitive and expand at the instruction start.

| Tokens | Output |
| --- | --- |
| `%A% %F% %B% %C% %D% %E% %H% %L%`, `%AF% %BC% %DE% %HL% %SP% %PC%`, `%ALLREGS%` | Hex registers, or the combined register summary. |
| `%Z%`/`%ZF%`/`%ZERO%`, `%N%`/`%NF%`, `%HF%`, `%CY%`/`%CF%`/`%CARRY%`, `%IME%` | A flag as zero or one. |
| `%ROMBANK% %SRAMBANK% %XRAMBANK% %WRAMBANK% %VRAMBANK%` | Active banks in hex. |
| `%SCANLINE%`/`%LY%` | Physical scanline in decimal. |
| `%TOTALCLKS% %LASTCLKS% %ZEROCLKS%` | Total base T-cycles, cycles since the last reset marker, or a marker to reset that reference without printing anything. |
| `%%` | Literal percent. |

The console timestamps lines in GB ticks. The clock tokens use four ticks per
base T-cycle (4,194,304 per emulated second), including in CGB double speed.
For an elapsed time, emit `%ZEROCLKS%` before the work and `%LASTCLKS%` after.
Unknown tokens are kept as text. Pointer strings and expanded text are capped
at 4,096 bytes, and the log retains up to 4,096 lines. **Copy all** includes the
timestamps and any dropped-line count. **Clear** empties the log.
[Homebrew protocol](../crates/top-session/src/debug/gb_console.rs)

## Find guest faults

Open **Guest faults**, choose **Start detectors**, then run or step. The 16
detectors observe retained execution and do not write to the guest. Each rule
reports once. **Report again** clears the findings and lets the rules report
again. **Stop detectors** drops the capture. To track uninitialised RAM, arm the
detectors at a fresh power-on cut, before execution advances. A reset, state
load, rewind or debugger edit can invalidate that history. Restarting the
detectors midway through a run cannot recover it.

| Rule ID | Reports |
| --- | --- |
| `GbVramWriteInMode3` | CPU write to VRAM while Mode 3 blocks it. |
| `GbOamWriteInLockedMode` | CPU write to OAM while Mode 2 or Mode 3 locks it. |
| `GbLcdOffOutsideVblank` | LCDC bit 7 cleared outside VBlank. |
| `GbDmaBusConflict` | CPU access conflicts with an active DMA transfer's bus ownership. |
| `GbOamCorruption` | An observed monochrome OAM corruption event from a 16-bit increment/decrement unit drive during Mode 2. |
| `GbHaltBug` | HALT with IME clear and an enabled interrupt pending suppresses the next opcode-fetch increment. |
| `GbSramDisabledAccess` | Guest access to cartridge SRAM with the mapper's RAM gate closed. |
| `GbSramLeftEnabled` | A guest-opened battery-backed SRAM write gate stays open across a logical frame boundary. A save spanning that boundary can trigger it. |
| `GbInvalidSpeedSwitch` | Native CGB STOP with KEY1 unarmed, an IE source enabled or a P1 joypad group selected. |
| `GbStopOnDmg` | STOP on monochrome hardware. |
| `GbCgbPaletteInMode3` | Native CGB access to BGPD or OBPD while Mode 3 blocks palette data. |
| `GbOpenBusRst38` | The SM83 fetches `$FF` from undriven cartridge bus and executes `RST $38`. |
| `GbIllegalOpcode` | The SM83 fetches an illegal opcode that locks the CPU. |
| `GbUninitialisedRam` | Opcode, operand, data or stack read of physical WRAM or HRAM before the program wrote that byte. WRAM echo aliases share the same history. |
| `GbBankOutOfRange` | The guest selects an access beyond header-declared cartridge ROM or RAM capacity before mapper mirroring. |
| `GbBadHeaderChecksum` | The checksum stored at `$014D` disagrees with the one calculated from `$0134–$014C`. |

Read the finding and its suggested fix. **Copy prompt** copies an English
description with the observed addresses and a request to check the relevant
game code. The panel's copy uses raw addresses. The shared player notice can
include context such as the cartridge SHA-1 when the host supplies it. Paste
the prompt where you want to investigate, with the relevant source if needed.
[Detector witnesses](../crates/top-core/src/gb/fault_probe.rs) and
[notice and prompt text](../crates/top-host-api/src/guest.rs)

## Export what ran as RGBDS source

[Wave 10A, DBG-9 (#844)](https://github.com/Tower-of-Power/topemu/issues/844)
is the companion change for GB export. At `160d404e` the GB probe returns
`Unsupported` for `Probe::cdl_export_source`. The **Code / data** logger is
available on an attached session, and the existing **Copy DASM source** action
is for the Atari 2600.

With DBG-9, the intended input is the cartridge's bank-aware CDL coverage and
imported symbols. Start logging before playing the code paths you want
identified as instructions. Keep the capture while exporting. The exporter
uses coverage to distinguish SM83 instructions from data and targets
RGBDS-compatible source. The round-trip criterion is that assembling and
linking the exported text recreates the input image byte for byte. See #844
for the exporter and its round-trip verification.
[Probe interface](../crates/top-host-api/src/debug.rs)

## RGBDS workflow

1. Build your own project with symbols and a map. For a single-object project
   with its cartridge entry and header area already laid out, run the commands
   below. Keep the mapper and CGB flags from your project's normal header recipe.
   [RGBASM manual](https://rgbds.gbdev.io/assets/files/rgbasm.1-790edd4033cf6b83d5beca8e6fe5adb7.pdf#page=1),
   [RGBLINK manual](https://rgbds.gbdev.io/assets/files/rgblink.1-947dbeabc477830b9fca233cca03f3d1.pdf#page=1)
   and [RGBFIX manual](https://rgbds.gbdev.io/assets/files/rgbfix.1-fffd9df682ff2256b05074b5505d8e71.pdf#page=2)

   ```sh
   rgbasm -o game.o game.asm
   rgblink -o game.gb -n game.sym -m game.map game.o
   rgbfix -v -p 0xff game.gb
   ```

2. Have the host open `game.gb`, attach to the new `GbSession` and feed the text
   of `game.sym` followed by `game.map` to `add_symbol_sidecar`. In your symbol
   file, look up the routine that updates the HUD. If `UpdateHud` is in bank 2,
   use **Break at** with `02:UpdateHud`, or call `Probe::break_at_label` with
   that string. Run to the stop and check the bank in **Mapper**.
3. Start **GB events** and **Code / data**, then step over the update or run
   through the next affected frame. Select any blocked VRAM write and compare
   its dot against the Mode 3 band. Check the code flags for the routine's
   physical ROM bank. If the update only fails on certain lines, use a
   conditional breakpoint at the update's entry with `bank == $02 && line < 144`.
4. Move the write to a safe period in your source, rebuild and reload the
   matching sidecars. Repeat the same path and check that the write no longer
   appears under **Blocked VRAM/OAM**. Keep the capture if you want to take it
   through the [RGBDS export](#export-what-ran-as-rgbds-source) after DBG-9.

## GBDK-2020 workflow

1. In a project with `main.c`, build with GBDK's `lcc` on your path. `-debug`
   enables compiler debug information and the linked `.noi` and `.cdb`
   outputs. `-Wl-m` requests the map.
   [GBDK toolchain settings](https://gbdk.org/docs/api/docs_toolchain_settings.html)

   ```sh
   lcc -debug -Wl-m -o game.gb main.c
   ```

2. Have the host open `game.gb` and attach the debugger. Feed `game.noi`,
   `game.map` and `game.cdb` to `add_symbol_sidecar` and pass a resolver for
   your build's source tree to `load_symbol_sources`. Check the returned list
   for files that could not be loaded. Stop at `_main` with **Break at** or
   `Probe::break_at_label`, using the actual name in the linked symbol output.
3. Use **Step source** and **Interleave disassembly** to follow the C line
   that changes a variable. Set a write watchpoint on its linked bus address
   with `GbBankedRule::write_range`, qualifying the bank if the address is in
   banked WRAM. Arm **Track last writer** and **Start trace**, continue and
   inspect the byte when the rule stops. Compare the writer PC with the trace
   if another routine changed it before your code ran.
4. To log the active bank around the change, add
   `EMU_MESSAGE("WRAM bank %WRAMBANK% at %PC%")` in your C source with
   `<gbdk/emu_debug.h>` included, then rebuild and reload the sidecars. Enable
   **Capture GB debug console** before running the affected path. Use the
   explicit `%ZEROCLKS%` and `%LASTCLKS%` tokens for timing.
   [GBDK debug macros](https://gbdk.org/docs/api/gbdk_2emu__debug_8h.html)

## Integrity effects

- A session with integrity mode or an active claim refuses debugger attachment
  and APU monitoring. The host must explicitly leave the claim or mode before
  attaching. Attaching invalidates the cold-boot timeline.
- Edits and freezes have separate opt-in gates. A changing edit or freeze is
  recorded as an outside write. It invalidates rewind and the run-ahead
  prediction and ends movie recording.
- PPU, event, fault, trace, CDL and profiler data are observations. Capture and
  the APU monitor are host-side metadata. They are outside savestate identity
  and canonical A/V. Reset, load and rewind break capture continuity.
- Disconnecting the debugger clears rules, steps, collectors and freezes.

[Session admission and effects](../crates/top-session/src/gb/debug.rs)
