<!-- SPDX-License-Identifier: MPL-2.0 -->
# Open Jaguar boot ROM: design note

- **Date:** 2026-12-23
- **Tracking:** [#791](https://github.com/Tower-of-Power/topemu/issues/791), epic [#523](https://github.com/Tower-of-Power/topemu/issues/523). Implementation stays blocked by [#785](https://github.com/Tower-of-Power/topemu/issues/785).
- **Status:** design note. No firmware code.
- **Superseded in part:** the state at the jump is now specified in [cartridge-handoff.md](../specs/jag/cartridge-handoff.md), the ROM in [its README](../../firmware/jag-open/README.md), the test cartridges in [theirs](../../testroms/jag/README.md), and the firmware class in the header of [firmware.rs](../../crates/top-core/src/jag/firmware.rs). Where they differ from this note, they win.
- **Scope:** the 128 KiB console ROM for cartridges. Jaguar CD has [its own section](#jaguar-cd).

**Recommendation: go for cartridges, wait for CD.** A small 68000-only ROM can do the documented cartridge handoff. The missing part is the exact state of Tom and Jerry at that moment, so the ROM must establish a documented state of its own and test it. For CD, our specifications do not say which services a game expects the CD BIOS to leave behind.

**Provenance.** This note uses only specifications, ADRs, unknowns and code on main. Its author did not open a console ROM, a CD BIOS, vendor source or another emulator's replacement ROM. An implementer needs this note and the linked specifications. The usual [clean-room](../process/CLEAN-ROOM.md) rule applies: any source may be read to learn, whoever wrote a component's specification may implement it, and no code or firmware is copied.

Each item below is marked:

- **Specified:** a specification on main says it.
- **Inferred:** it follows from specified facts, with the reasoning given.
- **Unknown:** our specifications do not say.

"System note N" means the numbered note in the [Jaguar system specification](../../crates/top-core/src/jag/mod.rs). The same style is used for the [bus](../../crates/top-core/src/jag/bus.rs), [cartridge](../../crates/top-cart/src/microwire.rs), [video](../../crates/top-tom/src/op.rs), [RISC](../../crates/top-jrisc/src/lib.rs), [Jerry](../../crates/top-jerry/src/lib.rs), [ports](../../crates/top-core/src/jag/ports.rs) and [Butch](../../crates/top-butch/src/lib.rs) specifications.

## State at cartridge handoff

| Item | State | Mark | Source |
| --- | --- | --- | --- |
| CPU mode | Supervisor | specified | System note 6 |
| SSP | `$4000` | specified | System note 6 |
| USP | Uninitialized on both retail revisions | specified | System note 6 |
| PC | The long at cartridge offset `$404`, typically `$802000` | specified | Cartridge note 9, system note 6 |
| Interrupt mask in SR | Masked at reset. The value at handoff is not recorded | unknown | U-3807 |
| D0–D7, A0–A6 | Not recorded | unknown | U-2803 |
| Address map | ROMHI=1: DRAM at `$000000`, cartridge at `$800000`, console ROM at `$E00000`, Tom at `$F00000`, Jerry at `$F10000` | specified | System notes 1 and 4 |
| Reset overlay | Ended by the first accepted `MEMCON1` write | specified | System note 4 |
| `MEMCON1` ROM width and speed | Related to the long at cartridge offset `$400` | unknown | U-3805 |
| `MEMCON1` I/O speed | External reads of DSP space need the six-clock setting | value at handoff unknown | Jerry note 2, U-3805 |
| `MEMCON2` | DRAM columns, width, refresh rate. Fields specified, handoff value not | unknown | Bus register map, U-3805 |
| `$000000–$0003FF` | Series K does not build a complete vector table | contents unknown | System note 6, U-3807 |
| Other low DRAM | Series K leaves a RAM workspace and a small 68000 continuation. Model M uses a different layout | contents unknown | System note 6, U-2803 |
| Tom interrupts (`INT1`, `INT2`) | One level-2 source, vector `$40` at `$000100` | routing specified, enables at handoff unknown | System note 7, U-3808 |
| Raster registers | Reference startup `HP`=844, `VP`=523 for NTSC and `HP`=850, `VP`=623 for PAL | specified as reference values | Video note 9 |
| Other raster registers, `VMODE`, `OLP` | Fields specified, handoff values not | unknown | U-3808 |
| GPU | Stopped after reset with `G_PC`=`$F03000`. The retail check then uses it, and its final state is not recorded | unknown | System notes 5 and 6, U-3809 |
| DSP, sound registers, Jerry timers | Stopped after reset. The retail ROM initializes sound and plays a startup sound | final state unknown | System note 6, RISC note 17, Jerry note 6, U-2851, U-3809 |
| Blitter | Not recorded. Idle is the only safe state to hand over | inferred | No command may write DRAM the cartridge now owns |
| Region | `$F14002` bit 4: 1 for NTSC, 0 for PAL | specified | Ports register map |
| Joystick outputs | Disabled by reset through `JOYSTICK` bit 15 | specified for reset, handoff unknown | Jerry note 30, U-3809 |

### The `$400` long

The cartridge specification calls it the ROM configuration word used by the boot ROM, and describes the marker `$04040404` ([cartridge](../../crates/top-cart/src/microwire.rs), notes 9 and 10). It does not define the fields.

There is a plausible reading. `MEMCON1` bits 2:1 are the ROM width, and `$04` in that position means 32 bits with the slowest ROM speed. Repeating the byte four times would make it readable at any strapped width. This is **inferred** from the bus register map alone and is filed as U-3805. The ROM may use it only after that question is settled. Until then it accepts the known marker and uses 32 bits and the slowest speed.

## What software can observe

| Retail behaviour | Open ROM | Reason |
| --- | --- | --- |
| Memory and clock setup | Reproduce | Cartridge code runs from ROM and DRAM immediately |
| Display setup for the strapped region | Reproduce the reference raster | Software may enable video without writing every register |
| Region check | None specified. Read the strap to choose the raster, never to refuse a cartridge | The console region is independent of the ROM image |
| Atari mark, letters, cube and startup sound | Replace with a short original TopEmu screen, silent | Presentation, and the originals are not ours |
| Startup duration | Do not match. Record it | U-2803 tracks retail timing |
| Encrypted startup block, processed on the GPU | Skip | See [Authentication](#authentication) |
| Red screen after a failed check | Do not imitate | See [Authentication](#authentication) |
| Cartridge checksum | Nothing to reproduce so far | No specification mentions a header checksum. U-3806 |
| Header fields other than `$400` and `$404` | Ignore | No specification defines any. U-3806 |
| RAM workspace and 68000 continuation | Do not imitate | A cartridge that needs it is a finding for U-2803 |
| Resident services | None known for cartridges | No specification describes a call into the console ROM after handoff |
| Alpine host debugger endpoint | Skip | It belongs to the Stubulator ROMs, not to retail |

### Proposed sequence

1. Fetch SP and PC from the overlay, and jump to the `$E00000` copy of the ROM.
2. Write `MEMCON1` with ROMHI=1, which ends the overlay, and then `MEMCON2`.
3. Mask interrupts and clear Tom's enables and pending bits. Leave the GPU, the DSP and Jerry's timers stopped.
4. Read the region strap and program the matching raster.
5. Build an Object Processor list in DRAM. Draw the TopEmu screen for a fixed number of fields.
6. Read `$400` and `$404`. Apply the acceptance rules below.
7. Point `OLP` at a list that contains only a STOP object, placed where the implementation contract says.
8. Fill the low vectors with a handler that shows a fault screen, clear the workspace, and set the documented register values.
9. Set SSP to `$4000` and jump to the entry address in supervisor mode.

No step needs a GPU or DSP program. That matters because the repository has no JRISC assembler. It also means the open ROM differs from retail by never having run the GPU, which U-3809 records as a risk.

Every value chosen in steps 2 to 8 goes into the ROM's README as a TopEmu choice. It must not be described as retail behaviour.

## Authentication

The retail ROM processes an encrypted block from the cartridge on the GPU and refuses the cartridge if the check fails (system note 6). The open ROM does **not** evaluate that block and does not report a result for it.

- **Accept** a cartridge when the entry long is even, lies inside the cartridge window and points at bytes other than all ones.
- **Refuse** an absent cartridge or an implausible entry with an original message screen. It stays there until reset.
- **Unknown configuration word:** start with the conservative bus settings instead of refusing. Development images are a reason to use an open ROM.
- **No automatic switch.** A cartridge that fails under retail firmware is never retried under the open ROM, nor the reverse. [ADR-0035](../adr/0035-atari-jaguar-family.md) already says never to substitute one firmware selection for another.

### Identity and claims

The model is the [open Atari 5200 monitor](../../firmware/a5200-open/README.md), an embedded image with its own catalogue hash. The [Game Boy Advance](../../firmware/gba-openbios/README.md) and [SNES](../../firmware/snes-ipl) replacements also keep an open image distinct from stock.

- **Content identity does not change.** The cartridge hash is the same under either firmware. The difference belongs to the machine identity, through the ROM's SHA-256 and firmware class.
- **States, movies and netplay** made with one ROM do not load with the other.
- **Hardcore, Ranked and Verify are refused.** Today every Jaguar claim is refused because the qualification list is empty ([options](../../crates/top-session/src/jag/options.rs)). The open ROM needs an explicit refusal of its own, so qualifying a stock row later cannot admit it by accident.
- **The interface names it** as the TopEmu open boot ROM, and says that the vendor check did not run.

### A new firmware class is required

`Console::Open` means "any 128 KiB image that is not one of the four stock ROMs" ([firmware.rs](../../crates/top-core/src/jag/firmware.rs)). It also labels the images built by `Firmware::synthetic` for tests. The project ROM needs a separate class with a fixed SHA-256. Otherwise an arbitrary user file could be shown as the TopEmu ROM. The checks for `Console::Open` in [sideload.rs](../../crates/top-core/src/jag/sideload.rs) and [options.rs](../../crates/top-core/src/jag/options.rs) need the same review.

The wave ROM remains a separate required file. ADR-0035 blocks power-on without it, so an open boot ROM alone does not remove every user-supplied file from a cartridge launch.

## Build and tests

| Topic | Decision |
| --- | --- |
| Directory | `firmware/jag-open` |
| Language | 68000 assembly |
| Tools | GNU Binutils 2.44 for `m68k-elf`, from [build-x32-binutils.sh](../../tools/build-x32-binutils.sh). [firmware/md-tmss](../../firmware/md-tmss/README.md) already uses it |
| Output | 131,072 bytes, reproducible, with a checked-in `sha256` |
| Product build | Embed the image, as the 5200 monitor does, so Cargo needs no assembler |
| Role | `jag-console-boot`, board `cart`, new open class, never chosen automatically |
| Art and text | Original |

Tests use only cartridges written for this repository:

- **Handoff probe:** stores CPU and readable device state in DRAM before touching anything. Compare it with the README contract for NTSC and PAL.
- **Minimal cartridge:** enables video while relying on the documented raster only.
- **Interrupt cartridge:** installs the vector at `$000100` and counts fields.
- **Refusal set:** no cartridge, odd entry, entry outside the window, blank entry.
- **Bus set:** each accepted configuration word, once U-3805 is settled.
- **Identity:** state and movie mismatch against another ROM, and refusal of all three claims.
- **Exact and Play** reach the same handoff state, and a savestate taken on the TopEmu screen restores.

The acceptance line in #791 also asks for the demo cartridges. Those come from #785 and are named there by hash. They are not repository fixtures. That check is still open: its results go in the "Checked" section of the [ROM's README](../../firmware/jag-open/README.md#checked).

## Jaguar CD

CD boot uses two ROMs. The console ROM supplies the reset vectors and initializes Tom and Jerry. A separate 256 KiB expansion ROM at `$800000` runs the disc (Butch note 9). An open CD boot therefore needs an **open expansion ROM**, not a larger console ROM.

Known today:

| Item | Mark | Source |
| --- | --- | --- |
| The CD BIOS authenticates the disc, then builds the TOC at `$2C00` | specified | Butch note 9 |
| The boot track is the first track of the second session. It carries `ATRI` framing, a big-endian load address and a byte count | specified | Butch note 7 |
| Up to 64 KiB of startup code is loaded and receives 68000 control | specified | Butch note 7 |
| `SMODE` is left at `$15` | specified | Jerry note 15 |
| `CD_switch` rebuilds the TOC at `$2C00` and returns without a reset | specified | Butch note 8 |
| The Memory Track cartridge installs its code, with `_NVM` at `$2400` and entry at `$2404`, then returns to the CD BIOS | specified | Butch note 11 |
| How the console ROM recognizes and enters the expansion ROM | unknown | U-3810 |
| CD library entry points and whether games call the expansion ROM after handoff | unknown | U-3811 |
| CPU and device state at boot-track entry | unknown | U-3811 |
| Unmodified console and CD ROM pairings | unknown | U-2864 |

An open expansion ROM would skip disc authentication under the same rules as the cartridge ROM. It must still reject a disc without a second session, or one whose boot header has an impossible address or length. The audio player and visualizer are separate features and are not needed to start a game.

`Firmware::resolve` rejects a CD board with an open console ROM, and `Expansion` has no open class. Both change only in the CD cut, together with an amendment to ADR-0035, which today limits the open replacement to `cart`.

## Cut list

Sizes are estimates of changed lines, excluding generated image bytes.

| PR | Content | Size | Blocked by |
| --- | --- | --- | --- |
| J1 | Specification: configuration word, remaining header, handoff state that public documents settle. Updates U-3805 to U-3809 | 150–300 lines of text | Nothing |
| J2 | Handoff probe and refusal cartridges, run against a tiny authored ROM | 400–700 | #785 |
| J3 | `firmware/jag-open`: setup, screen, acceptance rules, handoff, README contract, embedded image | 900–1,500, mostly assembly | J1, J2 |
| J4 | Open firmware class, catalogue row, explicit selection, identity, claim refusal, interface text | 400–800 | J3. ADR-0035 amendment in the same PR |
| J5 | Demo cartridges and the list of documented differences. Closes #791 for cartridges | 100–300 | J4 |
| J6 | CD specification: expansion entry, resident services, boot-track entry state | 300–600 lines of text | Nothing technical |
| J7 | Open expansion ROM | 2,000–4,000. Low confidence until J6 | J6, J5, U-3810, U-3811 |
| J8 | Open class on the expansion role and the CD pairing rule | 300–600 | J7. ADR-0035 amendment |

J1 to J5 are a useful product without J6 to J8. The CD work should have its own issue.

## Where the specifications are too thin

- The meaning of the long at `$400`, and the `MEMCON1` and `MEMCON2` values left by retail firmware (U-3805).
- The cartridge header past `$404`, including the size and position of the encrypted block (U-3806).
- SR, low vectors and low DRAM at handoff (U-3807).
- Interrupt enables, display registers and object list at handoff (U-3808).
- GPU, DSP, sound and joystick state at handoff, and whether cartridges rely on it (U-3809).
- The console ROM's entry into the CD expansion ROM (U-3810).
- CD services and state after boot-track entry (U-3811).
