# Jaguar boot test cartridges

Small cartridges that check what a console boot ROM leaves behind when it starts them. The contract is in the [hand-over specification](../../docs/specs/jag/cartridge-handoff.md). They carry no startup block, so a stock boot ROM refuses them. Use them with the [TopEmu open boot ROM](../../firmware/jag-open/README.md) or another ROM that runs no check.

```sh
testroms/jag/build.sh OUTPUT_DIRECTORY
```

This needs the m68k-elf Binutils 2.44 from `tools/build-x32-binutils.sh`. Keep the output outside the repository. The script compares the files with [sha256](sha256).

| Cartridge | Checks |
|---|---|
| `handoff` | A0, SSP, SR, the vector at `$100` and the STOP object |
| `flag` | The same state with header flag bit 0 set |
| `entry` | A start address other than `$802000` |
| `width8`, `width16` | The same program at another bus width. An emulator that ignores the width passes them too |
| `irq` | 60 video interrupts in 60 fields, without writing `VI` or SR |
| `irq-default` | The handler that the boot ROM left keeps the program running for 60 fields |
| `raster` | Writes only an object list and `OLP`; a 16-bit CRY rectangle appears in NTSC and PAL |
| `tone` | Writes only `LTXD`/`RTXD` sample pairs; checks `SCLK`, `SMODE` and `JOYSTICK` |
| `refuse-*` | The boot ROM shows its message and never runs the cartridge |

## Result

| Address | Content |
|---|---|
| `$100000` | `$4A544F4B` when the program has finished |
| `$100004` | Number of failed checks. 0 is a pass |
| `$100008` | D0 to D7, A0 to A7 at the first instruction |
| `$100048` | SR (word) |
| `$10004C`, `$100050` | USP, vector `$100` |
| `$100054`, `$100058` | The two longs at `$1000` |
| `$10005C`, `$100060` | Checksums of the test pattern (word, long) |
| `$100064` | Interrupts counted by `irq` |

After a refusal all of these stay 0. The video registers cannot be read by a program; a host test has to check them.

Last run: MAME 0.289 with the TopEmu open boot ROM, all pass in NTSC (`handoff`, `irq` and `irq-default` also pass with the region bit forced to PAL). On TopEmu's own core, all 14 cartridges (`handoff`, `flag`, `entry`, `width8`, `width16`, `irq`, `irq-default`, `raster`, `tone`, and the five `refuse-*`) pass in Exact and Play, NTSC and PAL, including start-screen savestate restore (`crates/top-core/tests/jag_open_boot.rs`). They have not run on a console.
