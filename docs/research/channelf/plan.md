<!-- SPDX-License-Identifier: MPL-2.0 -->
# Fairchild Channel F: implementation plan

- **Date:** 2026-12-23
- **Status:** plan r1, written from [hardware.md](hardware.md). Epic #2836. Tickets 1 to 13, 15 to 19 and 21 are built. Ticket 20 has achievements, RAM cheats, movies and a synthetic `top-bench channelf` row. Retail compatibility runs belong to the hosted workflow. The debugger views (14) are a separate track. For firmware and cartridge coverage see [compatibility](../../compatibility/channelf.md).
- **Slug:** `channelf`. **Unknown range:** U-4060..U-4119 (4060–4079 processor family, 4080–4099 console, 4100–4119 cartridges).
- **Size:** small. Twenty-one tickets, one new processor.

## Decisions

| # | Decision | Rejected alternative, and why |
|---|---|---|
| D1 | **Reference emulator: MAME** (`channelf` and its sets), comparison `ChannelFHawk`, third voice FreeChaF. Where the console schematic gives exact timing (112 CPU clocks per line, 264 lines, one cell write per scanline, tone taps), the schematic wins and the emulators are comparisons. | `ChannelFHawk` as reference: better documented models, but the project already runs a headless MAME oracle and MAME has the longer record of fixes checked on hardware. FreeChaF: no PAL, and a non-hardware screen-clear option. |
| D2 | **Address registers live in the memory devices.** Each device (firmware PSU, cartridge PSU, 3853) owns its copy of PC0, PC1, DC0 and, where the chip has it, DC1, and updates it from the ROMC command each cycle. The CPU core holds no program counter. | One shared program counter inside the CPU core (the usual shortcut): it cannot express the documented divergence between a 3851 (no DC1) and a 3853 after `XDC`, nor which device answers a register read-back. The cost of the faithful model is a loop over two to five devices, about 450,000 times a second. |
| D3 | **A cartridge is a set of devices on the ROMC bus**, with its own address registers and I/O ports, plugged into a slot whose interface is that bus (data, ROMC, the two clocks, INT REQ). | A memory window with a mapper, as in the other families: the connector has no address bus, cartridges contribute I/O ports, and a cartridge 3853 has a DC1 the console lacks. |
| D4 | **Time grid per profile.** NTSC: 315/22 MHz (four times the colour clock), where one CPU clock is 8 ticks, one dot is 7, a line is 896 and a frame is 236,544. PAL profiles get their own grid when their video timing is known. | A grid of CPU clocks only: the dot clock is 8/7 of the CPU clock, so dot positions would not be integers. |
| D5 | **The CPU advances one machine cycle at a time** (4 or 6 CPU clocks); devices see each cycle as one event; the video write sequencer and the tone taps advance on line events. | Stepping every CPU clock: no documented behaviour depends on the inside of a cycle. Revisit only if question Q11 (write phase) shows it matters. |
| D6 | **The video write sequencer is modelled as built**: a requested cell lands at the next horizontal retrace, one per scanline, and a request made too early is lost exactly as on hardware. | Immediate writes: simpler, but delay loops and the PAL console's different CPU speed change what a program manages to draw. |
| D7 | **The tone is derived from the vertical counter**, including the stretched phase caused by the 66-row frame and the two-pulse shape of the low tone, followed by the RC decay as an analogue stage. | Three fixed-frequency square oscillators: wrong waveform for the low tone and no decay, which programs rely on to end a sound. |
| D8 | **Exact profile only.** The machine is tiny; Exact runs far above real time, so Play is the same engine under another name. | A separate fast engine: nothing to gain. |
| D9 | **Models are profiles**: first board NTSC (complete from the schematic) first; System II, PAL first generation and PAL second generation later, each blocked on a named open question. Speaker or television sound is presentation only. | All four at once: three of them lack video timing or chip documentation today. |
| D10 | **Firmware is required and identified by SHA-1**; two sets (SL31253+SL31254, SL90025+SL31254) selected by model. No high-level replacement of firmware routines. | High-level firmware: cartridges call into it and its timing loops are the video timing. An open replacement firmware is a separate, optional study. |
| D11 | **Cartridge images:** raw image at `0800` and the `.chf` container. Board type comes from the container, else from a hash table, else standard. | Heuristics on raw content for the RAM boards: unreliable for 1-bit serial RAM. |
| D12 | **The 3851 and 3853 timers and interrupt logic are implemented**, although the console wires neither PSU's interrupt pins: the INT REQ line reaches the cartridge connector, and the chess board has a 3853. | Leaving them out until a title needs them: homebrew can use them, and the chips are documented completely. |
| D13 | **The hand controller is one device with eight switches** (four directions, twist both ways, pull, push), detachable on the profiles that had a connector. Default mapping: directions on the stick or pad, twist on the shoulder buttons, pull and push on two face buttons; a second layout puts twist and pull/push on the right stick. | Treating twist or plunger as analogue: they are switches. |
| D14 | **Tests are ours.** No F8 test suite exists, so instruction vectors are generated from the manual tables in the processor header, plus the manuals' worked examples; differential traces against the reference are research evidence, not tests. | Waiting for a third-party suite: there is none. |

## Crate map

| Crate | Layer | Contents |
|---|---|---|
| `top-f8` (new) | chip | 3850 CPU (decode table, cycle sequences, arithmetic, state), the ROMC states, per-device address registers; then the 3851 (ROM, two I/O ports, polynomial timer, interrupt control, priority chain) and the 3853 (programmable vector, timer, DC1). |
| `top-channelf` (new) | family | Model profiles and timing constants; console ports 0, 1, 4, 5 and the controller buffers; the video counters, write sequencer, frame buffer and row palette; the tone circuit; the cartridge slot contract and the boards (PSU set, 3853 with ROM, the two 1-bit RAM boards, the chess board, the multi-cartridge); the hand controller. |
| `top-machine-channelf` (new) | machine | Assembly of CPU, firmware PSUs, video, tone and slot; run loop; firmware loading; state; the kernel traits. Modelled on `top-machine-a8`. |
| `top-cart` | chip | New `channelf` module: `.chf` parsing and identification. |
| `top-audio` | — | New `channelf` wiring: the RC stage and the output path. |
| `top-host-api` | — | `debug/family/channelf.rs`: family debugger extension. |

`top-f8` depends only on `top-state`. `top-channelf` names `top-f8`, `top-cart` and `top-state`.

## Work breakdown

Milestones: **1** chips, console parts and cartridge boards, no kernel change (tickets 1–5, 7–10, 15, 16, 19, 21); **2** the machine boots (6, 11, 12); **3** product and debugger (13, 14); **4** the other models and the close (17, 18, 20).

Dependency order. Sizes: S up to half a day of an agent, M a day, L more.

| # | Ticket | Size | Depends on | Notes |
|---|---|---|---|---|
| 1 | REF0: reference row in `CLEAN-ROOM.md` | S | — | The unknown range is reserved. The family ADR and its numbers belong to the integration ADR |
| 2 | F8-CPU1: `top-f8` CPU, ROMC states, address registers (skeleton exists from this run): first compile, lint, fix | M | — | Never compiled when written |
| 3 | F8-TEST1: vector tests generated from the header's instruction table (cycles, ROMC, status), decimal-add table, manual examples | M | 2 | Project-authored |
| 4 | F8-PSU1: 3851 device: ROM and address select, ports with the wired logic, timer, interrupt control, priority chain | M | 2 | Timer taps and time-out from the User's Guide |
| 5 | F8-SMI1: 3853 device | S | 4 | |
| 6 | TIME0: time domain, lock rows, standalone ids | S | 1 | KERNEL-GAP 1 |
| 7 | CHF-BOARD1: `top-channelf` profiles, timing constants, console ports, controller buffers and the port-0 gating quirk | M | 4 | |
| 8 | CHF-VID1: counters, write sequencer, frame buffer, row palette, frame output | M | 7 | Palette values provisional (Q4) |
| 9 | CHF-SND1: tone taps, RC decay, audio wiring | S | 7 | |
| 10 | CHF-CART1: slot contract, PSU-set board, 3853+ROM board, image identification | M | 4, 5 | KERNEL-GAP 2 |
| 11 | CHF-MACH1: `top-machine-channelf`: assembly, run loop, firmware by SHA-1, reset, state | M | 6–10 | KERNEL-GAP 3 |
| 12 | CHF-SYS1: workspace membership, facade, session, schema locks, lint registration | S | 11 | |
| 13 | CHF-DESK1: sidebar entry, firmware prompt, controller mapping and defaults, locale file | M | 12 | KERNEL-GAP 4, 5 |
| 14 | CHF-DBG1: disassembler, register and scratchpad views, per-device address registers, ROMC trace, frame-buffer and port views | M | 12 | KERNEL-GAP 6 |
| 15 | CHF-CART2: the two 1-bit RAM boards | S | 10 | Blocked on Q7 or adopts the reference |
| 16 | CHF-CART3: chess board (RAM, light) and multi-cartridge | S | 10 | |
| 17 | CHF-MODEL2: System II profile and the SL90025 set | M | 11 | Q2, Q5 |
| 18 | CHF-PAL1: PAL first and second generation profiles | M | 11 | Q1, Q2, Q8 |
| 19 | CHF-ORACLE: reference recipe and differential traces | S | 1 | |
| 20 | CHF-FIN: library check by hash, throughput figure, achievements/cheats/movie hooks, epic close | S | 13–18 | |
| 21 | CHF-REF1: reference read that settles the open questions (PAL and System II timing, palette, tone, RAM board wiring, processor gaps) | M | 1 | First milestone |
| — | Optional: open firmware feasibility note | L | 20 | Not in the count |

Tickets 2 to 5 and 7 to 10 can run in parallel pairs once ticket 2 compiles.

## Foundations needed from the shared architecture

- **KERNEL-GAP 1: time domain.** A domain id for this family with profile-local rates (NTSC 315/22 MHz now, PAL rates later), as NES and Atari 7800 have.
- **KERNEL-GAP 2: a cartridge slot that is a bus, not a memory window.** The slot must let a cartridge own state (address registers), answer or stay silent per cycle, contribute I/O ports and pull an interrupt line. If the kernel's cartridge and media traits assume an address and a read/write pair, this family needs the pluggable-connection contract (ADR-0041 style) with a ROMC-bus interface.
- **KERNEL-GAP 3: firmware sets with alternatives.** "Two files, where the first is one of two dumps depending on model" must be expressible in the firmware catalogue and in the missing-firmware prompt.
- **KERNEL-GAP 4: controller actions outside the usual pad.** Twist clockwise, twist counter-clockwise, pull and push need names in the input description and in the mapping page; the four console buttons are machine controls, not controller buttons.
- **KERNEL-GAP 5: presentation.** A 128×64 cell frame where each row covers four scanlines, a visible window that differs from the stored frame, a per-profile pixel aspect and a 60.53 Hz frame rate.
- **KERNEL-GAP 6: debugger assumption that the CPU owns the program counter.** The shared CPU capability (current address, breakpoints, step, trace) must take the address from the machine (the PC0 of the device that answered the fetch) and should show the copies when they differ.

## Execution profiles

Exact only (D8). The run loop asks the CPU for its pending cycle, lets every device act on it, and advances time by 32 or 48 ticks. Video and tone are driven by line events on the same grid. Expected cost is negligible next to any other family.

## Debugger and desktop

- Debugger: F8 disassembler; registers A, W (decoded), ISAR, the 64-byte scratchpad with J, H, K, Q named; PC0, PC1, DC0 and DC1 per device; breakpoints on fetch address, on scratchpad bytes, on port writes and on ROMC states; a cycle trace with ROMC state and length; frame-buffer viewer with the palette columns; port latches and the pending cell write; cartridge RAM.
- Desktop: one sidebar entry; firmware prompt naming the set by part number and SHA-1; controller mapping page with the two layouts of D13; the four console buttons as machine actions; option for the visible window (documented crop or all cells).

## Risks

1. **PAL and System II are not documented in what we read** (video timing, clocks, the custom chips). Those profiles wait for documents or adopt the reference emulator's behaviour as the contract.
2. **No test suite and no free firmware.** Correctness rests on our own vectors and on differential runs; the processor crate was written without a compiler and has five open processor questions (undefined codes, decimal status, the interrupt freeze cycle, DC0 divergence, power-on contents).
3. **What programs draw depends on exact timing**: CPU clocks per line, the write sequencer's latency and lost writes, and a palette whose encoding and colours are not yet sourced. Wrong values show as missing cells or wrong colours, not as crashes.

Smaller: the bit wiring of the two 1-bit RAM boards has no documentation-class source; the frame may have 65 rather than 66 rows.
