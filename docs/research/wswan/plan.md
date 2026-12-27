# WonderSwan family — implementation plan

Status: plan r1, 2026-12-23. Slug `wswan`. Unknown range `U-4360..U-4419`.
Research: [README.md](README.md). Scope: WonderSwan, WonderSwan Color and
SwanCrystal consoles with their cartridges; the Pocket Challenge V2 as an
optional last step.

Epic: #2951. Issues exist for milestone 1 (processor and chip base: REF,
SPEC-CPU, INT0, CPU1 to CPU6, CPU-DIS, CPU-T, SOC1, IRQ1, TMR1). The epic
lists the later milestones; their tickets become issues when they open. INT0 is
split into one issue per crate; its numbers come with the integration ADR.

## 1. Decisions

| # | Decision | Alternative rejected |
|---|---|---|
| D1 | Reference emulator: Mesen2 at the revision pinned in `CLEAN-ROOM.md` (the one the NES uses); compare with ares and the MiSTer core. Published counts of the WSdev wiki stay ahead of it. | Mednafen `wswan`: its own documentation says it has no prefetch model and patches one title for it. |
| D2 | The V30MZ is its own chip crate, `top-v30mz`, with Intel mnemonics and register names. | A shared 8086 / 386 decoder with the FM Towns Marty work: the timing models, prefetch and protected mode have nothing in common, and neither core exists yet. What can be shared later is listed in the research (section 13). |
| D3 | The processor is stepped per instruction and reports every bus access with its clock offset inside the instruction; the board advances video, sound, timers and DMA to that offset before the access takes effect. Clock counts come from the documented table plus the measured penalties. | A per-clock micro-operation model: no document describes the internal sequencing, so it would be invented. It can replace the engine later behind the same bus interface if a test program requires it. |
| D4 | The system chip (video, sound, interrupt controller, timers, DMA, key matrix, serial port, EEPROM port) lives as modules of the family crate `top-wswan`. | One chip crate per block: the blocks are one piece of silicon, share one register file and are used by no other system. A block is split out the day a second system needs it. |
| D5 | One machine with a `Model` (ASWAN, SPHINX, SPHINX2) that answers capability questions (RAM size, colour, Hyper Voice, DMA, EEPROM size, boot ROM size, per-chip flag table). | Three machine types: the differences are a handful of gates. |
| D6 | The boot ROM is used when the user supplies it (identified by SHA-1). Without it the machine starts the cartridge from the documented state the boot ROM leaves (registers, ports, RAM stub, lock-out set) and a factory-fresh internal EEPROM. This is a stand-in for the boot ROM, which `HACKS.md` does not count as a hack. | Requiring the boot ROM: no free replacement exists and its only lasting effects are documented. |
| D7 | Cartridge media (footer, 2001 / 2003 / KARNAK banking, EEPROM, clock, flash) goes to `top-cart::wswan` at integration, reusing `top_cart::microwire` and `top_cart::flash`. During the no-build run it is staged in `top-wswan::cart`. Narrowed by [ADR-0051](../../adr/0051-wonderswan-family.md) §1: the mapper registers stay in `top-wswan`, and the clock chip becomes a shared crate (#3992). | A separate cartridge crate: every other family keeps its media in `top-cart`. |
| D8 | Video is drawn dot by dot with catch-up at every register or RAM write, from the start. The picture is 224 × 144 and the dot clock equals the processor clock, so the exact path is cheap. | A per-line renderer first: it would need to be rewritten for raster effects. |
| D9 | The core always outputs the 224 × 144 scan. Orientation is presentation: the start value comes from the cartridge footer, the live value follows the icon port, the user can override it; the control map switches with it. | Rotating inside the core: it would put a presentation choice into state and hashes. |
| D10 | The picture leaves the core as panel-neutral values (4-bit shade or 12-bit colour). Panel tint, STN persistence and the icon segments are presentation: the icons are reported as status, never drawn into the picture. | Baking a panel look into the frame. |
| D11 | Sound is produced at the native 24 000 Hz from the exact divider chain. Both outputs are modelled: speaker (mono, 8-bit, shifted) and headphones (stereo, 16-bit, with Hyper Voice). The headphone output is the default; the speaker is a machine option. | Speaker only: stereo and Hyper Voice would never be heard. |
| D12 | Keep Exact as the only profile. Both [PERF1 workloads](../../tools/top-bench.md#wonderswan) ran above 15× real time on an Intel N100. | Adding a Play profile without a measured need. |
| D13 | The serial port is a connection: link cable between two machines on the bench (ADR-0040); the infrared, network, sonar and robot accessories are documented in [accessories.md](accessories.md) (`ACC1`). | A private link implementation. |
| D14 | The internal EEPROM (owner data, settings, counters) is console storage shared by all games of one model; the cartridge EEPROM, save RAM and clock are cartridge storage. | Per-game internal EEPROM: games read the owner's name and exchange data through it. |
| D15 | Real-time clock reads the session's deterministic clock source, like the other clock cartridges. | Host wall clock inside the core (forbidden). |
| D16 | Unknowns never block: where the documentation is silent the code follows the reference emulator's behaviour as contract, records the unknown and names the test that would settle it. | Waiting for hardware measurements. |

## 2. Crate map

| Crate | Layer | Content |
|---|---|---|
| `top-v30mz` | chip | registers, flags, decode table, effective address, arithmetic, instruction execution, interrupts, clock counts, disassembler, state |
| `top-wswan` | family | models, clock constants, memory and port decode, system control, interrupt controller, timers, video, sound, Hyper Voice, DMA, keys, serial, internal EEPROM port, boot state; `cart` staged here until integration |
| `top-machine-wswan` | machine | assembly of processor, system chip and cartridge; scheduler; frame and sample output; state file; session glue |
| `top-cart` (existing) | chip | `wswan` module at integration (D7) |

Dependencies: `top-v30mz` → `top-state`. `top-wswan` → `top-state`, `top-cart`.
`top-machine-wswan` → both, plus `top-core`, `top-time`, `top-audio`, `top-bus`.

## 3. Foundations asked from the shared architecture

| # | Need | Status |
|---|---|---|
| KERNEL-GAP 1 | A time domain for 12 288 000 Hz (four ticks per processor clock) and a machine tag. | Decided in [ADR-0051](../../adr/0051-wonderswan-family.md): `DomainId::Ngp` has this rate, one tick per crystal period, and the tag is `WSWN`. |
| KERNEL-GAP 2 | Debugger addresses for a segmented processor: a program counter shown as `CS:IP`, breakpoints by physical address, a disassembler that needs no mode. | To be checked against the debugger contract; first 8086-family core. |
| KERNEL-GAP 3 | Presentation orientation that can change while running (quarter turn) with a control map bound to it. | Check what the Atari Lynx work provides; the WonderSwan also changes it mid-session. |
| KERNEL-GAP 4 | Console-scoped persistent storage (internal EEPROM per model), separate from cartridge saves. | Check the Neo Geo Pocket console storage; reuse if it fits. |
| KERNEL-GAP 5 | A status channel from machine to interface for panel icons (orientation, sleep, volume, headphones, cartridge, three circles). | New. |
| KERNEL-GAP 6 | A serial link connection for two machines on the bench at 9 600 / 38 400 baud. | Depends on the bench connection contract (ADR-0040 / ADR-0041). |
| KERNEL-GAP 7 | Frame pacing at 4000 / 53 Hz (75.47 Hz). | Same need as the Atari Lynx; expected to exist. |

## 4. Work breakdown

Sizes: S (under a day of agent work), M, L. Order is dependency order; items in
one group can run in parallel once the group above is merged.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| 1 | REF: reference row and oracle settings in `CLEAN-ROOM.md` | S | |
| 2 | SPEC-CPU: complete V30MZ header spec from the NEC user manual and the test documentation | M | |
| 3 | INT0: workspace membership, time domain, machine tag, lock file, lint rows | S | guardian numbers |
| 4 | CPU1: registers, flags, ModRM and effective address, bus interface, decode table | M | 2 |
| 5 | CPU2: moves, arithmetic and logic group, stack, control flow | L | 4 |
| 6 | CPU3: string instructions and repeat, multiply, divide, BCD, shifts and rotates | M | 4 |
| 7 | CPU4: interrupts, exceptions, halt, delayed recognition, NMI | M | 5 |
| 8 | CPU5: clock counts, penalties, wait states | M | 5, 6 |
| 9 | CPU6: per-chip undefined flags and undefined opcodes | S | 5, 6 |
| 10 | CPU-DIS: disassembler | M | 4 |
| 11 | CPU-T: instruction test harness (public CPU test program, vector files if a V20-class set applies) | M | 5..9 |
| 12 | SOC1: memory map, port decode, open bus, system control, model gates | M | 4 |
| 13 | IRQ1: interrupt controller | S | 12 |
| 14 | TMR1: horizontal and vertical timers | S | 13 |
| 15 | VID1: beam, line counter, blank and line-match events | M | 13 |
| 16 | VID2: screens, scroll, 2-bit tiles, mono palettes and shade table | M | 15 |
| 17 | VID3: sprites, table latch, 32 per line | M | 16 |
| 18 | VID4: windows and priorities | S | 17 |
| 19 | VID5: colour palette RAM, 4-bit planar and packed tiles | M | 16 |
| 20 | VID6: panel control, icons, SwanCrystal registers | S | 15 |
| 21 | SND1: wave channels, mixer, speaker and headphone outputs | M | 12 |
| 22 | SND2: voice, sweep and noise modes | S | 21 |
| 23 | SND3: Hyper Voice | S | 21 |
| 24 | DMA1: general DMA | S | 12 |
| 25 | DMA2: sound DMA | S | 22, 23 |
| 26 | KEY1: key matrix and key interrupt | S | 13 |
| 27 | SER1: serial port registers and interrupts | S | 13 |
| 28 | EEP1: internal EEPROM port on the Microwire model, factory image, protection | M | 12 |
| 29 | BOOT1: boot ROM mapping and lock-out, firmware-free start | M | 12, 28 |
| 30 | CART1: footer, identification, 2001 banking, save RAM | M | 12 |
| 31 | CART2: cartridge EEPROM | S | 30, 28 |
| 32 | CART3: 2003 extended banks and output pins | S | 30 |
| 33 | CART4: S-3511A clock and its interrupt | M | 32 |
| 34 | CART5: flash development cartridge | M | 32 |
| 35 | MACH1: machine assembly, scheduler, picture and sound out | L | 5..8, 13..18, 21, 30 |
| 36 | MACH2: state file, snapshots, identity tests | M | 35 |
| 37 | MACH3: persistence of saves, clock and console EEPROM | M | 35, 28, 31, 33 |
| 38 | SESS1: session, library identification of the two file kinds, facade row | M | 35 |
| 39 | DESK1: desktop entry, both control layouts, orientation, sound output option, icons | M | 38, gaps 3 and 5 |
| 40 | DBG1: debugger extension: registers, ports, tile, map, sprite and palette views | M | 38, gap 2 |
| 41 | LINK1: link cable on the bench | M | 27, 38, gap 6 |
| 42 | TEST1: run of the public test programs and general check | M | 35 |
| 43 | PERF1: [Exact session costs and the Play decision](../../tools/top-bench.md#wonderswan) | S | 35 |
| 44 | CART6: KARNAK and the Pocket Challenge V2 variant (optional) | M | 35 |
| 45 | ACC1: [research of the infrared, network, sonar and robot accessories](accessories.md) (optional) | S | |

## 5. Execution profiles

Keep the instruction-stepped processor with per-access catch-up and the
dot renderer (D3, D8) in Exact. The slowest [PERF1 run](../../tools/top-bench.md#wonderswan)
took 0.858 ms per field against a 13.25 ms budget. Reconsider Play if a
representative workload exceeds the budget on a target host.

## 6. Debugger and desktop

- Debugger: `CS:IP` stepping, physical and segmented breakpoints, port
  watchpoints, interrupt controller and timer view, tile / map / sprite /
  palette viewers for the three video modes, wave table and noise view,
  mapper and EEPROM state. Family commands go in
  `crates/top-host-api/src/debug/family/wswan.rs`.
- Desktop: one sidebar entry with three models chosen from the file kind and a
  setting; horizontal and vertical control layouts (two direction clusters,
  A, B, Start); orientation follows the game with an override; sound output
  choice; owner profile editor for the console EEPROM (later).
- Strings: `locales/<lang>/wswan.ftl`.

## 7. Risks

1. Processor timing has no official per-clock source for this core. The clock
   table is community-measured, the repeat-prefix and interrupt-entry costs are
   blank (U-4360, U-4374), and at least one title is known to depend on
   prefetch. Mitigation: the bus interface already reports per-access offsets,
   the test programs measure every opcode, and the engine can be replaced
   behind the interface.
2. Mid-line video timing is only partly documented (U-4363, U-4364).
   Mitigation: dot renderer with a single documented place for the fetch
   schedule, reference behaviour as contract.
3. Firmware: no hash from a citable catalogue yet and no free replacement
   (U-4370); the firmware-free start depends on a table the wiki marks as
   partly unverified, mostly for the mono model. Mitigation: boot ROM path
   first-class, start state per model in one table with its evidence.
4. First 8086-family core in the debugger (KERNEL-GAP 2).
5. The skeleton crates of this run were written without a compiler.
