# TopEmu open boot ROM for the Atari Jaguar

An original 128 KiB console ROM that starts cartridges. TopEmu carries it and uses it only when the player selects it. The wave ROM of the DSP is still needed as a file. It cannot start discs ([#2338](https://github.com/Tower-of-Power/topemu/issues/2338)).

## What it does

1. Sets the bus, the clocks and the raster for the region of the console, and stops the GPU, the DSP, the timers and all interrupt sources.
2. Clears DRAM, GPU RAM and DSP RAM, so that every start is the same.
3. Reads the cartridge header at the width the cartridge asks for.
4. Shows the TopEmu tower for 1.5 seconds, unless bit 0 of the header's flags asks for a short start.
5. Leaves the state below and jumps to the address in the header.

If the entry address is odd, outside the cartridge, or points at a long of `$FFFFFFFF`, the ROM stays on a screen that says why. No message claims that a security check failed, because the ROM runs none.

## State at the jump

The values and the evidence for them are in the [hand-over specification](../../docs/specs/jag/cartridge-handoff.md). The ROM adds these choices, which describe TopEmu and not a stock ROM:

- A0 holds the entry address. All other data and address registers and USP are 0. SR is `$2000`, SSP `$4000`.
- `$400–$7FF` holds the resident handlers, `$1000` the STOP object. All other DRAM above the vectors is 0.
- `VI` is `$0207`, `VDE` is `$FFFF`, and `HEQ` for PAL is `$0313`.
- The default interrupt handler clears the pending sources and enables those same sources again, because `INT1` does not say which are enabled. A second enabled source that is not pending at that moment is turned off. A program that uses two sources needs its own handler.
- A CPU exception that the cartridge does not handle stops the machine on a blue background.

## Differences from a stock ROM

| Difference | Consequence |
|---|---|
| No startup animation or sound | shorter start |
| Startup block not evaluated | altered or unsigned cartridges start |
| GPU and DSP never ran, and their RAM is 0 | a cartridge that uses the stock sound program may be silent or faulty (U-3809) |
| Memory has fixed contents | a cartridge that reads memory it never wrote sees other values (U-3807) |
| The short start leaves the full state, with interrupt mask 0 | the stock short path leaves less |
| Cartridges that hold only a GPU block do not start | they need a stock ROM |

## Provenance

Written for TopEmu. The author learned the hardware and the hand-over state from Atari's manuals and startup source, from stock ROMs running in emulators, and from Virtual Jaguar and the replacement ROM it carries. The hand-over specification lists them. No code, table, picture or sound comes from any of them. The lettering is the one of [a5200-open](../a5200-open/README.md), and the tower was drawn for this ROM.

## Build

```sh
firmware/jag-open/build.sh OUTPUT.bin
```

This needs the m68k-elf Binutils 2.44 from `tools/build-x32-binutils.sh`. The script compares the image with [sha256](sha256). After a deliberate change, update that file and `crates/top-core/src/jag/open_boot.rs`, which holds the image without its padding.

## Checked

In MAME 0.289, NTSC, with small project-written cartridges: 32-bit and 8-bit headers, the short start, the three refusal screens, the registers and memory at the jump, and the default handler over 60 fields (60 services). The PAL path ran on the same NTSC machine with the region bit forced: its register values and picture were checked, its real timing was not. It has not run on TopEmu's own core or on a console.

## License

[MPL-2.0](../../LICENSE).
