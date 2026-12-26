<!-- SPDX-License-Identifier: MPL-2.0 -->
This spec is a staging document for #791, cuts J2 to J5. The ROM's part moves to
`firmware/jag-open/README.md` with the ROM, the host part to the headers of the modules that implement it,
and this file is then removed.

# Spec — jag/open-rom: the TopEmu open boot ROM, its test cartridges and its firmware class

- System / chip: `jag` / console ROM and the host code that selects it
- Status: J3 is implemented in [firmware/jag-open](../../../firmware/jag-open/README.md) (version 3). J4 is implemented in
  `crates/top-core/src/jag/firmware.rs`, `crates/top-session/src/jag/options.rs` and `apps/top-app/src/launch/jag.rs`,
  with media-free CI host/session tests in `crates/top-core/src/jag/open_boot/tests.rs` and
  `crates/top-session/tests/jag_open_boot.rs`. J2 is complete in [testroms/jag](../../../testroms/jag/README.md) with
  assembled-cartridge host tests in `crates/top-core/tests/jag_open_boot.rs`. J5 retail demo-cartridge hash checks stay open.
- Provenance: written from [cartridge-handoff.md](cartridge-handoff.md), which lists its sources.

## Kinds of statement

- **Contract** — comes from the [hand-over spec](cartridge-handoff.md), which has the citation and confidence.
- **Hardware** — comes from a TopEmu module header, linked where it is used, with its citation there.
- **Choice** — a TopEmu decision. It describes nothing about retail firmware and must not be documented as
  if it did. Everything not marked otherwise in this file is a choice.

This file replaces the parts of the [design note](../../research/jag-open-firmware.md) that were written before
the contract was known: the note's reading of `$400`, its rule for unknown configuration words, its masked
interrupts at entry and its list of ignored header fields. The note's rules on authentication, identity and claims stand.

## J2 — test cartridges

Project-written cartridges in `testroms/jag/`, 68000 assembly, built with the pinned GNU Binutils 2.44 for
`m68k-elf` that `firmware/md-tmss` uses. Each image is 8 KiB of header area plus code at `$802000`, with `$FF` in the
startup block, the fields of the contract at `$400–$40B`, and a checked-in SHA-256.

**What a cartridge cannot check.** Most video registers are write-only (hardware, the
[video specification](../../../crates/top-tom/src/op.rs)). The register half of the contract is therefore
checked by the host test, which reads the machine's state when the 68000 first fetches from the cartridge window. The cartridges
check what software can see.

| Cartridge | Does | Passes when |
|---|---|---|
| `handoff` | First instruction stores all D and A registers with one `movem` to an absolute address. Then SR, USP, vector `$100`, the long at `$1000` and the next one | values equal the contract; two starts are identical |
| `raster` | Writes only an object list and `OLP` | the picture appears in the contract's window, NTSC and PAL |
| `irq` | Installs a handler at `$100`, writes `$0001` to `INT1`, writes neither `VI` nor SR | the handler counts one interrupt per field |
| `irq-default` | Writes `$0001` to `INT1` and installs nothing | the program keeps running past 60 fields: the ROM's own handler returns |
| `tone` | Writes sample pairs only | the output is not silent. Checks `SCLK`, `SMODE`, `JOYSTICK` |
| `width` | Same program with `$400` = `$00`, `$02`, `$04` in all four bytes, laid out for 8, 16 and 32 bits | each reads its own checksum correctly |
| `flag` | `$408` = 1 | same state as `handoff`, reached earlier |
| `entry` | Entry address other than `$802000` | code at that address runs |
| `refuse-*` | Odd entry; entry below or above the window; entry pointing at `$FFFFFFFF`; an image that is all `$FF` | the refusal screen, and no fetch from the cartridge after the header |

Results go to DRAM from `$100000`, outside everything the contract mentions: a long `$4A544F4B` when finished, then a count of
failed checks, then the raw values.

**Order of work.** J2 may come first, against a stub ROM of a few instructions made with `Firmware::synthetic`. The
stub proves the harness only: it is written by the J2 author, stays in the test, and is not a start for J3.

## J3 — the ROM

### Image

- 131,072 bytes, mapped at `$E00000`. Unused bytes `$FF`. No GPU or DSP program.
- Offset 0: initial SSP `$00004000`. Offset 4: reset PC, an address in the `$E00000` copy, because the overlay
  that shows the ROM at 0 ends with the first `MEMCON1` write (hardware, [system
  specification](../../../crates/top-core/src/jag/mod.rs), note 4).
- A version string and the build's name in ASCII near the start, so that a dump identifies itself.
- Reproducible build in `firmware/jag-open/`: `build.sh OUTPUT.bin`, `sha256`, `README.md`, source files.

### Two address spaces to keep apart

`ROMWIDTH` applies to the console ROM and to the cartridge (hardware, [bus
specification](../../../crates/top-core/src/jag/bus.rs)). The console ROM needs 8 bits. So the ROM runs in two phases:

1. **ROM phase**, `MEMCON1` = `$1861`. Setup, screen, reading the header, decisions.
2. **DRAM phase**, from the moment `MEMCON1` gets the cartridge's value. Only code already copied to DRAM may run:
   the last few instructions before the jump, and every handler a cartridge can reach.

The header and the entry word need the cartridge's width too. A routine in DRAM sets that width, reads them, puts
`MEMCON1` back to `$1861` and returns to the ROM with the result.

### DRAM layout at entry

| Range | Content |
|---|---|
| `$000000–$0003FF` | vectors, all pointing into the resident block |
| `$000400–$0007FF` | resident block: handlers and the final jump. Limit 1 KiB |
| `$000800–$000FFF` | zero |
| `$001000–$00100F` | the STOP object, then zero |
| `$001010–$003FFF` | zero; the stack starts at `$4000` and is empty |
| `$004000–$1FFFFF` | zero, including the memory the screen used |

The list address `$1000`, the stack and the empty `$000804` equal the stock state (contract). The rest is a choice: a fixed fill makes every start the
same. GPU RAM and DSP RAM are zero too. Clear with the 68000 or the blitter; if the blitter is used it must
be idle before entry.

### Handlers in the resident block

- **Vector `$100` and the autovectors:** clear the pending `INT1` bits, enable those same sources again, write
  `INT2`, return. The enables cannot be read back, so an enabled source that is not pending is turned off. A
  program with two sources needs its own handler.
- **Bus error, address error, illegal instruction and the other faults:** set the background to a solid colour and stop in a loop. A picture is
  not possible from 1 KiB without the ROM. Do not use red, which players know as the stock ROM's refusal (note 6 of the system
  specification).
- **Traps:** return.

### Required behaviour

Effects, in the only order that matters:

1. The first `MEMCON1` write ends the overlay. `MEMCON2`, clocks and the raster registers of the strapped region follow
   (contract tables). The region is bit 4 of `$F14002`: 1 is NTSC.
2. GPU, DSP, interrupt enables and Jerry's timers are off before anything else runs.
3. Video is on, first with the STOP list, then with the screen.
4. The header is read: byte `$800400` with the bus at `$1861`, the rest at the width that byte asks for.
5. With flags bit 0 clear, the screen stays for 90 fields in NTSC and 75 in PAL, 1.5 seconds. With it set
   there is no screen. The end state is the same.
6. The state of "Required end state for an open ROM" in the hand-over spec, then the jump.

Fields are counted by polling the vertical counter. The ROM enables no interrupt for itself. The bitmap object is
rebuilt at the top of each field, not in the vertical blank before it: with `VDE` at `$FFFF` the Object Processor
still runs there and takes lines from the fresh object.

### Acceptance

| Case | Action |
|---|---|
| Entry even, in `$800000–$DFFFFC`, and the long there is not `$FFFFFFFF` | start |
| First byte and the longs at `$400`, `$404` and `$408` all ones | blank header: `MEMCON1` `$1865`, entry `$802000`, flags 0; then the row above decides |
| Anything else | refusal screen, until reset |

- The startup block is not evaluated and no result is reported for it. A blank or wrong block is no reason to refuse.
- Every value of `$800400` is accepted and applied as the contract says.
- A first byte of `$F7` to `$FE` marks a cartridge whose program is the GPU block itself (contract, "Limit"). It is not refused
  for that byte alone. If its entry fails the check, the refusal screen says that this kind of cartridge needs a stock ROM.
- With the stock retail CD ROM at `$800000` the same rules apply without a special case (see
  [cd-boot.md](cd-boot.md)). J4 decides whether the host allows that pairing.

### Screens

- **Start:** the TopEmu tower and the words "TopEmu open boot ROM", with the version. Original art and font, 68000-drawn into one bitmap object. Silent.
- **Refusal:** one sentence for each cause: no cartridge, no program at the start address, or a cartridge that needs a stock ROM. No
  sentence may say that a check of the cartridge's authenticity failed, because none ran.
- Both fit the 200-line area that is safe in both regions (official, *Technical Reference Manual* V10, p. 9).
- Nothing from Atari: no mark, letters, cube, sound or colour scheme.

## J4 — firmware class and selection

### Class

- Add `Console::TopEmu` **after** `Open` in `crates/top-core/src/jag/firmware.rs`. The enum's number is part of the machine
  identity (`geometry[2]` in `state.rs`), so existing values must not move. The new value adds an identity and changes no existing one, so
  no epoch changes.
- `Open` keeps its meaning: an arbitrary user file, or a synthetic fixture.
- The image is embedded, so a normal build needs no assembler. Store the used part and pad with `$FF` to
  131,072 bytes. A test compares the SHA-256 of the padded image with `firmware/jag-open/sha256`.

### Resolution

| Selected | Console bytes given | Result |
|---|---|---|
| `TopEmu` | none | the embedded image |
| `TopEmu` | equal to the embedded image | the embedded image |
| `TopEmu` | anything else | `BootError::Image` with the expected hash |
| `Open` | the embedded image | `BootError::Pairing`, as for a stock image today: one image has one class |
| `TopEmu` on `cd` | — | `BootError::Pairing` in this cut |

The wave ROM stays required (ADR-0035).

**CD pairing.** The hand-over found by J6 means that a conforming open console ROM should start the stock retail CD ROM. That pairing is a separate small
change after J3, admitted once test 1 of [cd-boot.md](cd-boot.md) passes on a user's image. The
developer CD ROM stays refused: its header is blank.

### Places that ask for the class

| Place | Rule for `TopEmu` |
|---|---|
| `sideload.rs`, `development` | false. An upload needs a development ROM's ready point, which this ROM does not have |
| `options.rs`, `cd_override_available` | false. That row is for fixtures |
| `cart.rs`, red-screen diagnostic | not shown. The ROM has its own refusal screen |
| `state.rs`, identity | new class number and the image's SHA-256, like every other row |
| Claims in `crates/top-session/src/jag/options.rs` | its own refusal text, returned before the "not qualified" one, so that qualifying a stock row later cannot admit it |

### Selection

- One new value beside the four in `BOOT_ROMS` of the launch module. The command line takes the same value.
- **Never automatic**, except for a cartridge image without its boot header (ADR-0035, amended 2026-12-25). "Automatic" still means the chosen file, then Series K, then Model M. A missing stock ROM is
  reported as today. That message may offer the open ROM as something the player can choose.
- A cartridge that fails under one ROM is never retried under another (ADR-0035).
- The option's text says that this is TopEmu's own boot ROM, that the vendor check does not run, that some cartridges
  may behave differently, and that states and movies do not move between boot ROMs. Strings go in the family's file
  under `locales/`.

### ADR-0035 amendment, same pull request

Add the row: TopEmu open boot ROM, embedded, 131,072 bytes, fixed SHA-1 and SHA-256, explicit selection on
`cart`, never automatic, claims refused. Keep the row for a user's own open image.

### Tests

1. Each row of the resolution table.
2. The identity of a stock and of an `Open` machine is the same as before the change.
3. A state and a movie made with one ROM are refused under the other.
4. The three integrity claims are refused with the open ROM's own text.
5. "Automatic" with no stock file does not pick the open ROM.
6. Every J2 cartridge, in Exact and in Play, NTSC and PAL. Both profiles reach the same hand-over state.
7. A state saved on the start screen restores and reaches the cartridge.

## J5 — acceptance

- The demo cartridges of #785 start under the open ROM. Name them by hash. They are not fixtures and are not committed.
- `firmware/jag-open/README.md` lists what differs from a stock ROM:

| Difference | Consequence |
|---|---|
| No startup animation or sound; shorter start | none expected |
| Startup block not evaluated | altered or unsigned cartridges start |
| GPU and DSP never ran; their RAM is zero | a cartridge that uses the stock sound program may be silent or faulty (U-3809) |
| Memory is filled with fixed values | a cartridge that reads memory it never wrote sees other values (U-3807) |
| Flags bit 0 leaves the full state and mask 0 | the stock short path leaves less |
| GPU-block cartridges do not start | need a stock ROM |
| `VI`, `VDE` and `HEQ` follow one stock ROM | the two stock ROMs differ (U-3808) |

- A cartridge that starts under a stock ROM and not under this one is a finding. File it by hash against the unknown it belongs to.
- When this is done, #791 is complete for cartridges. The CD ROM is #2338.

## Order

J2 and J3 can be written in parallel from this file. J4 needs the image's hash from J3. J5 needs J4.

## Open questions

None new. The ROM meets U-3805 to U-3809 and U-3875 with the choices above, so none of them blocks it.
