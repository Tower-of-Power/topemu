# TopEmu open boot ROM for the Atari Jaguar

An original 128 KiB console ROM that starts cartridges. TopEmu carries it and uses it when the player selects it, when a library launch on Automatic finds no console boot ROM and Hardcore mode is off, and for a cartridge image without its boot header when no development boot ROM is at hand ([ADR-0035](../../docs/adr/0035-atari-jaguar-family.md)). The wave ROM of the DSP is still needed as a file. It cannot start discs ([#2338](https://github.com/Tower-of-Power/topemu/issues/2338)).

## What it does

1. Sets the bus, the clocks and the raster for the region of the console, and stops the GPU, the DSP, the timers and all interrupt sources.
2. Clears DRAM with Tom's blitter (waiting until idle before continuing), then clears GPU RAM and DSP RAM, so that every start is the same.
3. Reads the width byte at `$800400` on the 8-bit bus, checks for a blank header on a 32-bit bus, and reads the rest of the header at the width the cartridge asks for. A blank header has a rule of its own, below.
4. Shows the TopEmu tower for 1.5 seconds, unless bit 0 of the header's flags asks for a short start.
5. Leaves the state below and jumps to the address in the header.

If the entry address is odd, outside the cartridge, or points at a long of `$FFFFFFFF`, the ROM stays on a screen that says why. No message claims that a security check failed, because the ROM runs none.

## Two phases

The width in `MEMCON1` applies to the console ROM and to the cartridge ([bus specification](../../crates/top-core/src/jag/bus.rs)), and the console ROM needs 8 bits. The program therefore runs in two phases:

1. **ROM phase**, `MEMCON1` = `$1861`: setup, screen and decisions. The first `MEMCON1` write ends the overlay that shows the ROM at address 0, so the reset vector points into the copy at `$E00000`.
2. **DRAM phase**, from the moment `MEMCON1` gets the cartridge's value: only code already copied to DRAM runs. That is the final jump and every handler that a cartridge can reach. A routine in DRAM also reads the header and the entry word at the cartridge's width, then puts `$1861` back and returns to the ROM.

The ROM enables no interrupt for itself. It counts fields by polling the vertical counter, 90 in NTSC and 75 in PAL for the start screen. It rebuilds the bitmap object at the top of each field, not in the vertical blank before it: the Object Processor still runs there, because `VDE` is `$FFFF`, and would take lines from the fresh object.

## What it accepts

| Case | Action |
|---|---|
| Entry even, in `$800000–$DFFFFC`, and the long there is not `$FFFFFFFF` | start |
| First byte and the longs at `$800400`, `$800404` and `$800408` all ones | the blank header below; then the row above decides |
| Anything else | refusal screen, until reset |

Every value of the width byte is applied as the hand-over specification says. The startup block is never evaluated. Its first byte is read only to recognise a blank header and to choose the text of a refusal. A cartridge whose program is the GPU block itself is refused only when its entry fails the check, and the screen then says that it needs a stock ROM.

The screens use the 200 lines that are safe in both regions (official, *Technical Reference Manual* V10, p. 9). They contain no Atari mark, lettering, picture, sound or colour scheme.

## A cartridge with a blank header

Atari asks for `$FF` throughout `$800000–$801FFF` in an unencrypted test cartridge, and requires every program to start at `$802000` (official, *Technical Reference Manual* V10, p. 32). A cartridge image without its first 8 KiB, fitted at its own addresses, is the same thing: the area was never supplied and reads as erased ROM.

When the first byte and the longs at `$800400`, `$800404` and `$800408` are all ones, read on a 32-bit bus, the ROM uses

- `MEMCON1` = `$1865`: 32 bits, slowest speed;
- entry `$802000`;
- flags 0.

Both Stubulator ROMs do the same for a program in their cartridge window when a controller button is held at power-on: they write `$1865` and jump to `$802000` without reading a header (read in both images). An image of a cartridge with a narrower ROM cannot say so here: the first instruction, and every read after it, would be wrong, and the cartridge would not start. The way out is the whole image, whose header says the width (U-2833). If the long at `$802000` is `$FFFFFFFF` too, the ROM reports that there is no cartridge.

Without this rule the byte `$FF` would mean a 64-bit bus and the entry would be `$FFFFFFFF`.

## State at the jump

The values and the evidence for them are in the [hand-over specification](../../docs/specs/jag/cartridge-handoff.md). The ROM adds these choices, which describe TopEmu and not a stock ROM:

- A0 holds the entry address. All other data and address registers and USP are 0. SR is `$2000`, SSP `$4000`.
- `$0–$3FF` holds the vectors, `$400–$7FF` the resident handlers, `$1000` the STOP object. All other DRAM is 0, including the memory that the screen used.
- `VI` is `$0207`, `VDE` is `$FFFF`, and `HEQ` for PAL is `$0313`.
- The default interrupt handler clears the pending sources and enables those same sources again, because `INT1` does not say which are enabled. A second enabled source that is not pending at that moment is turned off. A program that uses two sources needs its own handler.
- A CPU exception that the cartridge does not handle stops the machine on a blue background. Red would look like the refusal of a stock ROM. A `TRAP` returns.

## Differences from a stock ROM

| Difference | Consequence |
|---|---|
| No startup animation or sound | shorter start |
| Startup block not evaluated | altered or unsigned cartridges start |
| GPU and DSP never ran, and their RAM is 0 | a cartridge that uses the stock sound program may be silent or faulty (U-3809) |
| Memory has fixed contents | a cartridge that reads memory it never wrote sees other values (U-3807) |
| The short start leaves the full state, with interrupt mask 0 | the stock short path leaves less |
| Cartridges that hold only a GPU block do not start | they need a stock ROM |
| `VI`, `VDE` and `HEQ` follow one stock ROM (`$0207`, `$FFFF`, PAL `$0313`) | the two stock ROMs differ (U-3808) |

## Provenance

Written for TopEmu. The author learned the hardware and the hand-over state from Atari's manuals and startup source, from stock ROMs running in emulators, and from Virtual Jaguar and the replacement ROM it carries. The hand-over specification lists them. No code, table, picture or sound comes from any of them. The lettering is the one of [a5200-open](../a5200-open/README.md), and the tower was drawn for this ROM.

## Build

```sh
firmware/jag-open/build.sh OUTPUT.bin
```

This needs the m68k-elf Binutils 2.44 from `tools/build-x32-binutils.sh`. The script compares the image with [sha256](sha256). After a deliberate change, update that file and `crates/top-core/src/jag/open_boot.rs`, which holds the image without its padding.

## Versions

| Version | Change |
|---|---|
| 1 | first release |
| 2 | starts a cartridge with a blank header (#4457) |
| 3 | clears DRAM with Tom's blitter and clears `INT1` pending bits before cartridge entry (#791) |

The image hash is part of the machine identity, so a savestate or movie made with one version is refused under another. Cartridge saves are not affected.

## Checked

In MAME 0.289, NTSC, with small project-written cartridges: 32-bit and 8-bit headers, the short start, the three refusal screens, the registers and memory at the jump, and the default handler over 60 fields (60 services). The PAL path ran on the same NTSC machine with the region bit forced: its register values and picture were checked, its real timing was not. That was version 1. Version 3 ran all 14 cartridges of `testroms/jag` in MAME 0.289, NTSC, without a real wave ROM: the nine that start report no failed check, and the five refusals never run the cartridge. On TopEmu's own core, deterministic media-free unit and session tests (`crates/top-core/src/jag/open_boot/tests.rs` and `crates/top-session/tests/jag_open_boot.rs`) verify the full NTSC/PAL hardware register and memory hand-over contract, all six `MEMCON1` width/speed configurations, alternate entry addresses, blank headers, interrupts (custom and default `$100` handlers), raster/audio setup, the fault handler, all three refusal screens, Exact/Play parity, savestate/movie/peer separation, and integrity-claim refusal. The external J2 test-cartridge suite (`crates/top-core/tests/jag_open_boot.rs`) covers all 14 assembled cartridges from `testroms/jag`. It has not run on a console. A cartridge that starts under a stock ROM and not under this one is a finding: file it by hash against the unknown it belongs to.

### Demo cartridges

The cartridges of [#785](https://github.com/Tower-of-Power/topemu/issues/785), run on TopEmu at 07caba27f without a window, under version 3 of this ROM and under the stock Series K ROM (SHA-1 `f8991b0c385f4e5002fa2a7e2f5e61e8c5213356`). The picture was captured every 360 frames, and Start, A and B were pressed from frame 1,800. The sound was not checked. The cartridges are not fixtures and are not committed.

| Cartridge | SHA-1 | This ROM, version 3 | Stock Series K |
|---|---|---|---|
| Alien vs Predator | `fd8c89250ebc1e403838b2e589d1f69e3fe2fe02` | Starts: title, main menu, character select | Starts: title. The run ended before any input |
| Doom | `20ddf412e42a50d526cbbb6411bf0ec4516db283` | Starts: title, attract demo, menu, a level | Starts: title. The run ended before any input |
| Rayman | `d22912992fd966365a1221886e0fc5303ef04a59` | Not finished: publisher logo at frame 360, then the run was stopped | Starts: title, introduction, player select |
| Tempest 2000 | `3828d2f953224d06b5fe7ab3644d6a75fdfe79e3` | Not run | Not run |

**Still open for [#791](https://github.com/Tower-of-Power/topemu/issues/791):** Rayman to its menu, and Tempest 2000, under this ROM.

## License

[MPL-2.0](../../LICENSE).
