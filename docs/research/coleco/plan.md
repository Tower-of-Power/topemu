<!-- SPDX-License-Identifier: MPL-2.0 -->
# ColecoVision: plan

Builds on the [hardware inventory](README.md). Slug `coleco`, unknown range
U-4000..U-4059 (U-4000..U-4014 are planned there). Sizes: S is
up to a day of a thread, M two to three days, L a week.

**Status.** Epic #2814 tracks every ticket. Milestone 1 (R0 #2818, M0 #2824,
B2 #2830, C1 #2838, C2 #2846, CART1 #2856, CART2 #2867) is done. Milestone 2 has
started: M1 (#3364) assembles the machine on the kernel, runs a program, and
saves and restores at any cut. It is checked with synthetic programs; the
firmware title screen waits for an image. M2 (#3512) delivers the picture as
canonical fields and the console's sound as 48 kHz frames. M4 (#3522) queues
controller changes with their tick and adds the host session. DESK1 (#3713)
starts a cartridge from the library, with the firmware row, and plays it with
the declared controls and keypad (ADR-0065, ADR-0067). The debugger is DBG1.

## 1. Summary

The ColecoVision is the cheapest new family on the list: its three chips
(Z80A, TMS9928A / TMS9929A, SN76489AN) are already complete chip crates, the
Super Game Module's AY-3-8910 is too, and the console fits the tick grid the
SG-1000 already runs on. The new work is the board (decode, controllers,
interrupt wiring, wait states), three cartridge boards, the Super Game Module
and the desktop pieces around a controller with a keypad. Twenty-five tickets,
two of them optional.

## 2. Decisions

| # | Decision | Alternative rejected |
|---|---|---|
| D1 | **Reference emulator: Gearcoleco**, then JollyCV, openMSX and MAME `coleco`. Pins are chosen by ticket R0, which also adds the row to CLEAN-ROOM.md. | MAME as the reference: broadest, but the accuracy-oriented single-system emulators document their Super Game Module and controller behaviour better. openMSX as the reference: its strength is the video chip, which TopEmu already specifies from hardware measurements. |
| D2 | **Time base: the SG-1000 grid**, 161,079,525 ticks per second (15 per video input period, 30 per dot, 45 per Z80 clock, 90 per AY clock), for both field rates. The console has one crystal and the video clock is the third harmonic of the CPU clock, so every ratio is exact. | A grid at the crystal rate: no edge of this machine falls between ticks of the existing grid, and reusing it keeps `TiVdp` and `Psg` configured exactly as on the SG-1000. |
| D3 | **Two new crates and no new chip crate**: `top-coleco` (board units) and `top-machine-coleco` (assembly). | A ColecoVision profile inside the Sega 8-bit family: the two consoles share chips, not a board, and a family enum that mixes makers is the coupling ADR-0041 removes. |
| D4 | **The firmware is required**, supplied by the user and identified by hash; regional and patched variants are selectable images. No high-level emulation of firmware calls. | High-level firmware: the library calls into it at many entry points, and the exact interpreter is the reference by owner decision. |
| D5 | **Exact profile first; Play only if the census asks for it.** One Z80 at 3.58 MHz and one TI video chip are well inside the budget the SG-1000 shows. If Play is added it is the same span paths the Sega 8-bit family uses in `top-vdp` and `top-psg`, with Exact as the oracle. | Designing a Play engine now: no measurement says it is needed. |
| D6 | **The cartridge board is chosen by a catalogue row (hash → board, EEPROM part, required controller, Super Game Module), with a size rule as fallback**: up to 32 KiB standard, 64 KiB Activision, 128 KiB to 1 MiB in power-of-two bank counts MegaCart. | Guessing from the image contents: nothing in an image names its board, and mislabelled dumps are reported. |
| D7 | **Cartridge boards start in `top-coleco::cart`** so the skeleton stays out of the workspace. At integration the Activision board joins the shared 24C engine of `top-cart` through a neutral two-line entry point. | A second EEPROM engine in the family crate. |
| D8 | **Controllers are units in a closed enum per port** (ADR-0041 passive units): empty, hand controller, Super Action Controller, driving module. The Roller Controller is one unit that occupies both ports and owns two downstream hand controllers by value. | Modelling the roller as two unrelated port devices: its mode switch and its pass-through belong to one object. |
| D9 | **Expansion connector units**: empty, Super Game Module, Expansion Module #1. The Super Game Module is a clocked passive unit (RAM, two latches, an AY). Expansion Module #1 is the existing 2600 machine plugged in as a unit: it brings its own processor, cartridge slot and controller jacks, and the console contributes the audio/video switch. While the switch selects the module only the 2600 side is scheduled. | Launching those cartridges as plain 2600 content and calling it done: it works today and stays available, but it is not the physical composition the owner asked for. It is the interim until the kernel can host a unit with its own bus master. |
| D10 | **Keypad overlays are user content.** The desktop draws a generic 12-key pad and can show a per-game overlay image supplied through the content overlay mechanism (ADR-0043). No artwork is bundled. | Shipping scanned overlays. |
| D11 | **Models in the first cut**: the 60 Hz console and the 50 Hz console (same grid, 313 lines, European firmware). The Dina / Personal Arcade clone and the ADAM are out. | — |
| D12 | **Wait states follow the reference emulator until hardware settles them** (one wait per opcode fetch, the sound-chip READY stall), recorded as U-4001. | Ignoring them: they change the number of CPU clocks per frame that software gets. |
| D13 | **Own firmware is a later, separate project.** No free replacement exists that can run the library. A clean-room firmware would be written from Coleco's published programmers' documentation without copying or transliterating any listing; it is not part of this plan. | Blocking the family on it. |

*Note of 2026-12-24 on D10:* [ADR-0067](../../adr/0067-keypads-and-keyboards.md)
§6 replaces the route through ADR-0043. The picture of a keypad card is a setting
of the player for that game. It is still user content, and none is bundled.

## 3. Crate map

| Crate | Layer | Contents | Depends on |
|---|---|---|---|
| `top-coleco` (new) | family | `timing` (clock tree), `profile` (model, field rate, firmware sockets, launch errors), `memory` (decode, RAM mirrors, firmware socket), `io` (port decode, mode latch), `controller` (port units, keypad codes, spinner), `cart` (standard, MegaCart, Activision), `sgm` (Super Game Module latches and RAM) | `top-state`; later `top-cart` for the EEPROM engine |
| `top-machine-coleco` (new) | machine | assembly: `Z80` + `TiVdp` + `Psg` + optional `AyChip`, bus and interrupt wiring, wait states, state chunks, session extension | `top-core`, `top-coleco`, `top-z80`, `top-vdp`, `top-psg`, `top-ay`, `top-audio`, `top-bus`, `top-state`, `top-time` |
| `top-z80`, `top-vdp`, `top-psg`, `top-ay` | chip | reused unchanged | — |
| `top-a2600` and its chips | family | reused whole for Expansion Module #1 | — |
| `top-audio` | — | a board entry for PSG plus AY | — |
| `top-host-api` | — | `debug/family/coleco.rs` | — |

Pattern followed: `crates/top-a8` and `crates/top-machine-a8` (newest family),
ADR-0041 for units and connectors, and the kernel public API plan (consumers
reach the machine through `top-systems`).

## 4. Foundations needed from the shared architecture

| # | KERNEL-GAP | Needed by |
|---|---|---|
| 1 | **Identity for the family on the shared 161,079,525 Hz grid.** The SG-1000 and the Atari XEGS assemblies both name `DomainId::Md` for this rate, so the ColecoVision does the same and needs no new domain id (found while writing the skeleton; an earlier revision of this plan asked for one). **Settled by [ADR-0045](../../adr/0045-colecovision-family.md):** machine tag `CLCO`, `schemas/coleco.lock` and the instance paths. | M1, M3 |
| 2 | **Z80 wait states from the board**: a per-opcode-fetch wait and an external stall of N clocks (sound-chip READY). **Not a gap:** the board already sets the length of every bus cycle, so the assembly charges both waits itself (ADR-0045 §4). | M1, D12 |
| 3 | **Neutral 24C EEPROM entry point in `top-cart`**: the protocol engine is crate-private and its wirings are Mega Drive boards. Two lines in, one line out, part chosen by the caller. | CART3 |
| 4 | **A pluggable unit that is a whole machine of another family.** Expansion Module #1 supplies its own bus master, picture and sound. [ADR-0082](../../adr/0082-coleco-expansion-module-1.md) places the switch in `top-machine-coleco`, which uses the existing 2600 assembly in `top-core`. This keeps the two family crates independent. | EM1 |
| 5 | **A controller unit that spans two ports and owns downstream units** (Roller Controller). ADR-0041 describes external connectors of a unit for the Mega Drive; this needs the same rule stated for any family. | C3 |
| 6 | **Keypad and overlay in the desktop**: a clickable 12-key pad per player and a per-game overlay image as user content. | DESK1 |
| 7 | **Relative-motion input bound to a spinner** (speed roller, steering wheel, trackball axes) in the input profiles. The Atari XEGS trackball suggests the path exists; to be confirmed. | C2, C3 |
| 8 | **Two sound chips of one board in `top-audio`** with a board-defined mix (PSG plus AY). | SGM2 |

## 5. Work breakdown (dependency order)

| Ticket | Size | Depends on | Content |
|---|---|---|---|
| R0 | S | — | Pin the reference emulators, add the CLEAN-ROOM row, answer U-4001, U-4008, U-4009 from the references (read as evidence, never copied). **Done in pull request #2538.** |
| K1 | S | — | Family decision record: machine tag, schema lock file, time domain, instance paths. ADR-0045. |
| K2 | — | — | Z80 wait-state entry. Not needed: M1 charges the waits through the bus cycle length (ADR-0045 §4). |
| B1 | S | — | `top-coleco` skeleton: timing, profile, memory decode, port decode, cartridge boards, controllers, Super Game Module structures. **Done: written in pull requests #2514 and #2569; a workspace member whose check, clippy and 23 unit tests pass.** |
| M0 | S | B1 | Bus half of `top-machine-coleco` in the workspace with bus-level tests; no kernel side. **Done in pull request #2538.** |
| B2 | S | M0, R0 | Board behaviour and its tests: RAM mirrors, undriven reads, mode latch, firmware socket. **Done in pull request #2538.** |
| C1 | S | B1 | Hand controller and keypad: port read in both modes, two-key AND, tests from the code table. **Done in pull request #2538.** |
| C2 | M | C1 | Spinner pulse and INT: Super Action Controller, driving module (U-4009). **Done in pull request #2538.** |
| C3 | S | C2, gap 5 | Roller Controller (U-4011). **#4707** connects the desktop choice to both ports and tests both axes and the second hand controller. |
| CART1 | S | B1 | Standard board, header classification, loader and identification. **Done in pull request #2538.** |
| CART2 | S | CART1 | MegaCart (U-4004). **Done in pull request #2538.** |
| CART3 | M | CART1, gap 3 | Activision board with the shared EEPROM engine and its save file (U-4006). **#4707** adds the four part overrides, serial state and persistence. |
| M1 | L | M0, B2, C1, CART1, K1, K2 | `top-machine-coleco`: assembly, NMI from the video chip, wait states, runs the firmware to its title screen. **Kernel side in #3364**, with the state of M3; the title screen waits for a firmware image. |
| M2 | S | M1 | Picture and sound path: fields of the `DiscreteTiVdp` source, PSG into `top-audio`. **Done in #3512**. See SGM2 for the module's AY. |
| M3 | M | M1 | State. Chunks, schema lock rows and restore at any cut are done in #3364; the pinned identity and rewind over several fields in #3516. |
| M4 | M | M1 | Session and input: family session, controller selection, keypad and spinner events (gap 7). **Done in #3522** with the host events that exist. The reset button followed in #3651. |
| SGM1 | S | M1 | Super Game Module RAM and firmware switch (U-4005). **#4707** adds the launch option and tests both mappings from a cartridge. |
| SGM2 | S | SGM1, gap 8 | AY wiring and mix (U-4002). **#4707** integrates the AY and console PSG on the same 48 kHz grid. |
| PAL1 | S | M1 | 50 Hz console profile and European firmware (U-4000). |
| DESK1 | M | M4, gap 6 | Desktop: system entry, firmware prompt, keypad, overlays, controller and expansion pickers, strings in `locales/<lang>/coleco.ftl`. **Done in #3713**: the sticks, buttons, keys, mapping page and keypad panel come from the declarations (ADR-0065, ADR-0067). The page of the keys and the overlays come with later steps of those ADRs. See SGM1 for the expansion picker. |
| DBG1 | S | M1 | `debug/family/coleco.rs`: board latches, cartridge bank, Super Game Module state, controller lines. |
| T1 | M | M1 | Project-authored test cartridges (decode, mirrors, latch, spinner pulse, bank latches, module detection) and their expectations. **Done in #3525**: `testroms/coleco`. |
| CAT1 | S | CART3, SGM1 | Catalogue rows: board, EEPROM part, required controller and module per hash. |
| EM1 (optional) | L | gap 4 | Expansion Module #1 as a hosted 2600 unit (U-4013). |
| PERF1 (optional) | S | M3 | [Exact session census](../../tools/top-bench.md#colecovision) for both field rates with and without the Super Game Module. Play paths only if measurements show a need. |

Parallel after M1: {M2, M3, M4, SGM1, PAL1, DBG1, T1}. Before M1: {R0, K1,
K2, B2, C1, CART1, CART2} are independent of each other.

## 6. Execution profiles

- **Exact**: instruction-stepped Z80 with the board's wait states, `TiVdp`
  advanced to each port access and to each interrupt sample, `Psg` and
  `AyChip` advanced to each write. This is the only profile of the first cut.
- **Play**: not planned. If PERF1 shows a need it reuses the Sega 8-bit
  family's span paths and is compared field by field against Exact.

## 7. Debugger and desktop needs

Debugger: the shared Z80 views work unchanged. Family extension: memory map
with the active overlays (firmware or module RAM, console RAM or module RAM),
cartridge bank and EEPROM lines, mode latch, raw controller port bytes with
the decoded key, spinner phases and pending interrupt, AY registers. The TI
video views exist for the SG-1000 and are shared.

Desktop: one sidebar entry; a firmware prompt that names the image by hash;
controller picker per port (hand, Super Action, driving module, roller);
expansion picker (none, Super Game Module, and later Expansion Module #1); a
keypad that can be clicked and bound to keys, with an optional overlay image;
bindings for the spinner on a mouse axis, an analog stick or two keys.

## 8. Risks

1. **Timing that only the references know.** The wait states, the spinner
   pulse and several latch details have one community source each. The
   machine is small enough that a wrong guess shows up as a game running a
   few percent fast or a spinner game not steering. Mitigation: R0 before M1,
   unknowns filed, and a recorded-input comparison against the reference
   emulator on project test cartridges.
2. **No free firmware.** Nothing runs without the user's image, and the
   automated checks cannot use it in the repository. Mitigation: project test
   cartridges with the direct-start header exercise the board without calling
   the firmware; firmware-dependent checks run where the owner's image is.
3. **The physical composition of Expansion Module #1** needs a kernel
   capability (a hosted machine as a unit) that no family has used yet. It is
   optional and last, and the 2600 core already runs those cartridges on its
   own.

## 9. Out of scope

ADAM and anything that only exists to become one; the Dina clone; the F18A;
flash-cart loaders and multicart boards; the Super Game Cartridge and the
battery SRAM prototype until documentation turns up (U-4012); libretro export.
