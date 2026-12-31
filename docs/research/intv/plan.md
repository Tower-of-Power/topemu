<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mattel Intellivision: plan

- **Date:** 2026-12-23
- **Slug:** `intv`. Unknown range U-4300..U-4359 (U-4300..U-4313 used).
- **Status:** plan r1, epic #2861. The first milestone (chips, board and
  cartridge files) has one issue per ticket; later milestones are a
  checklist in the epic and become issues when they open. Ticket E0 was
  added for the machine skeleton's entry into the workspace.
- **Input:** [hardware research](hardware.md). Marks and citations are there.

## Goal

Run the original-era Intellivision cartridge library and current homebrew on
an exact, deterministic machine: Master Component first, then the
Intellivoice and the game-relevant half of the ECS as pluggable parts, then
the other console models.

## Decisions

| # | Decision | Alternative rejected, and why |
| --- | --- | --- |
| D1 | **Scope is consoles.** Master Component (NTSC) is the baseline. Intellivision II, the Sears model and the reissues are profiles that select firmware. Intellivoice and ECS (second sound chip, RAM, paged ROM, extra controllers, music keyboard) are pluggable parts. | Keyboard Component, PlayCable, System Changer, the ECS as a BASIC computer (cassette, printer) and the unreleased educational model: computer, network or other-console products, out by the consoles-only rule. |
| D2 | **Reference contract: jzIntv's documented behaviour** wherever hardware knowledge is missing; MAME's driver is the second opinion. An unknown never blocks. | MAME first: the community measures Intellivision accuracy against jzIntv. |
| D3 | **Time base: the existing 45 × colour-burst reference grid** (the one the Atari families use). One STIC pixel is 45 ticks, one machine cycle 180, one line 10 260, one NTSC frame 2 688 120. | A new NTSC domain: not needed, the crystal divides the existing grid exactly. PAL (4 MHz) does not: KERNEL-GAP 1. |
| D4 | **The processor is modelled at machine-cycle level with its bus phases.** Each cycle is one of the eight phases the chip signals; devices decode phases, as the real STIC and sound chip do. Bus grant and interrupt sampling happen only after interruptible instructions. The skeleton lands decode and semantics with phase-labelled accesses; the per-cycle sequencer is its own ticket. | Instruction-level stepping with only a cycle total: it cannot place the STIC's bus request inside the instruction stream and hides the address-latch behaviour behind the register aliases. |
| D5 | **The STIC renders one card row at a time, at the moment of its bus copy.** Registers change only in the access window and the CPU cannot reach graphics memory during display, so a row is fully determined when its 20 words are copied. Collisions are computed during composition. | Per-pixel rendering: same picture, several times the cost. Per-frame rendering: loses skipped-row effects. |
| D6 | **The AY-3-8914 is a new variant inside `top-ay`**: 6-bit level registers with the envelope select, zero period as 4096, port hooks. The board maps addresses to register numbers. | A separate sound crate: duplicates the generators. |
| D7 | **A cartridge is a neutral map description**: ROM segments with width, RAM ranges with width, paged segments, feature flags (voice, ECS, JLP). `.cfg` and the built-in hash table produce it. A `.rom` file yields the Intellicart's windowed memory instead: a program may write through one window and read through another, which a map cannot express. | One type per board: the original boards are plain address maps and the files already describe them that way. |
| D8 | **Homebrew boards:** Intellicart-style bank switching comes with `.rom`; JLP (RAM, multiply and divide, save area) is a later ticket; encrypted LTO Flash files are refused with a clear message. | Supporting device-bound encrypted files: not possible. |
| D9 | **Firmware is required by SHA-1** (Executive and GROM for every launch; the model variants, the ECS ROM and the speech ROM when selected). No high-level emulation of the Executive. A free boot stub and a free GROM for Executive-independent homebrew is an optional late ticket (I4; its rules are in the ADR-0050 scope note of 2026-12-30). | High-level Executive: games call into it at fixed addresses and depend on its timing. |
| D10 | **Intellivoice is emulated at chip level**: `top-sp0256` implements the filter, tables and instruction set of General Instrument's 1981 design specification, checked against the community write-up, plus the 64-entry FIFO chip. The crate names no console; the Intellivoice addresses belong to `top-intv`. | Playing recorded samples: cartridges stream their own speech data. |
| D11 | **Controllers are faithful:** the port value is the OR of the contact patterns, conflicts included. The disc takes 16 directions from an analogue stick or 8 from keys; the keypad maps to the numeric pad and to an on-screen keypad that shows the user's overlay image. | "Fixing" disc and keypad conflicts: changes how games behave. |
| D12 | **One execution profile, Exact.** The machine is small (0.9 MHz processor, 160 × 96 picture); Play is the same engine. A fast engine is added beside it only if measurement asks for it. | Writing a fast path now: no evidence of need. |
| D13 | **State identity:** machine tag, chunk prefix, lock file, domain and instance paths are fixed by [ADR-0050](../../adr/0050-intellivision-family.md). | Self-assigned numbers: parallel plans already collided once. |
| D14 | **The debugger is word-oriented:** addresses are word addresses, cells are 8, 10, 14 or 16 bits wide. | Presenting memory as bytes: wrong for this machine and confusing for homebrew authors. |

## Crate map

| Crate | Layer | Content | Depends on |
| --- | --- | --- | --- |
| `top-cp1610` (new) | chip | CP1610: registers, flags, decode table, semantics, bus phases, cycle sequencer, disassembler | `top-state` |
| `top-stic` (new) | chip | AY-3-8900: registers and masks, access windows, frame sequencer, row buffer, background and MOB composition, collisions, palette | `top-state` |
| `top-ay` (extend) | chip | AY-3-8914 variant | — |
| `top-sp0256` (new) | chip | SP0256 speech processor and the SPB640 FIFO | `top-state` |
| `top-intv` (new) | family | board: memory map and bus decode, RAMs, hand controllers, model profiles, Intellivoice and ECS units | chips, `top-cart`, `top-state` |
| `top-cart` (extend) | chip-side library | cartridge map description, re-exported by `top-intv`; `.bin`+`.cfg`, `.rom`, `.int` readers, identification, the hash table of original-era maps | — |
| `top-machine-intv` (new) | machine | composition, run loop, power-on, state, video and audio output, input admission, session extension | `top-intv`, chips, `top-core`, `top-bus`, `top-audio`, `top-time`, `top-state` |
| `top-host-api`, `top-session`, `top-ui`, `top-systems`, `locales` | integration | family debugger extension, system entry, bindings, strings | — |

The pattern follows the newest family (`top-a8` and `top-machine-a8`): units
and connectors in the family crate, execution in the machine crate, the
kernel reached through `Composition` and `MachineOwner`.

## Work breakdown

Sizes: S up to half a day, M one to two days, L three to five days of agent
work including tests. Order is dependency order inside each group; groups A,
B, C and H1 can run in parallel.

| # | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| A1 | `top-cp1610`: registers, flags, state, full decode table (skeleton) | M | — |
| A2 | `top-cp1610`: instruction semantics and flag rules | M | A1 |
| A3 | `top-cp1610`: per-cycle bus-phase sequencer, bus request and grant, interrupt entry, interruptibility | L | A2 |
| A4 | `top-cp1610`: instruction vectors written from the manual, harness | M | A2 |
| A5 | `top-cp1610`: disassembler | S | A1 |
| B1 | Research pass on the STIC schedule against the SDK-1600 prose (U-4300, U-4302) | S | — |
| B2 | `top-stic`: registers, masks, aliases, access windows (skeleton) | M | — |
| B3 | `top-stic`: frame sequencer: interrupt, windows, bus-request schedule, row buffer | L | B1, B2 |
| B4 | `top-stic`: background composition: Colour Stack, Coloured Squares, Foreground/Background | M | B2 |
| B5 | `top-stic`: MOBs: sizes, mirrors, priority, visibility | M | B4 |
| B6 | `top-stic`: collisions | M | B5 |
| B7 | `top-stic`: delays, border extension, border, palette | S | B4 |
| C1 | `top-ay`: AY-3-8914 variant (levels, envelope select, zero period, read-back) | M | — |
| C2 | `top-ay`: port read hooks for the controllers | S | C1 |
| D1 | `top-intv`: memory map, bus decode by phase, RAMs, floating bus (skeleton) | M | A1, B2 |
| D2 | `top-intv`: hand controller contacts and patterns (skeleton) | S | — |
| D3 | `top-intv`: model profiles and firmware set; identities (U-4304) | S | D1 |
| D4 | `top-cart`: cartridge map description; `top-machine-intv`: plain ROM, cartridge RAM | M | D1 |
| D5 | `top-cart`: `.cfg` reader | M | D4 |
| D6 | `top-cart`: `.rom` container and its bank switching | M | D4 |
| D7 | `top-cart`: hash table of original-era cartridge maps | M | D4 |
| D8 | `top-machine-intv`: page flipping | S | D4 |
| E0 | `top-machine-intv`: skeleton enters the workspace, without the kernel interface | S | A1, B2, D1 |
| E1 | `top-machine-intv`: composition, run loop, power-on, reset | L | A3, B3, C2, D1 |
| E2 | `top-machine-intv`: state, savestate identity, schema lock | M | E1 |
| E3 | `top-machine-intv`: video output and aperture, audio output | M | E1, B7 |
| E4 | `top-machine-intv`: input admission and session extension | S | E1, D2 |
| F1 | Integration: workspace, `top-systems` facade, domain use, content identification, firmware gating | M | E2 (guardian numbers) |
| F2 | Desktop: system entry, controller bindings (disc, keypad, three actions, two players), strings | M | F1 |
| F3 | Desktop: on-screen keypad with the user's overlay image | M | F2 |
| G1 | Debugger: processor, word-oriented memory, disassembly, breakpoints | M | F1, A5 |
| G2 | Debugger: STIC viewers (background table, cards, MOBs, collisions, frame sequence) | M | G1 |
| G3 | Debugger: sound and speech pages | S | G1 |
| H1 | `top-sp0256`: serial microcode interpreter and filter | L | — |
| H2 | Intellivoice unit: FIFO chip, wiring, audio mix | M | H1, D1 |
| H3 | ECS unit: second sound chip, RAM, paged ROM, extra controllers | M | C1, D8 |
| H4 | ECS music keyboard and ECS keyboard as input devices (only what console games read) | M | H3 |
| I1 | JLP board | L | D4 |
| I2 | Model profiles: Intellivision II, Sears (firmware variants) | S | D3 |
| I3 | PAL profile | M | KERNEL-GAP 1 |
| I4 | Free boot stub and free GROM for Executive-independent homebrew (optional) | M | F1 |
| I5 | Achievements memory map, cheats, compatibility notes, performance measurement | M | F2 |

42 tickets. The first playable cut is A1–A3, B2–B7, C1–C2, D1–D5, E0–E4 and
F1–F2: 24 tickets.

## Foundations needed from the shared architecture

| # | KERNEL-GAP | Needed by | Without it |
| --- | --- | --- | --- |
| 1 | A reference domain for a 4 MHz crystal (PAL and SECAM consoles): 4 000 000 ticks per second or a multiple. | I3 | NTSC only. |
| 2 | Word-oriented memory in the debugger and probe interfaces: word addresses, cells of 8, 10, 14 and 16 bits, 16-bit values in watchpoints, cheats and achievement memory. To verify against `top-host-api` and `top-bus` before G1. | G1, I5 | Memory shown as bytes with a family-side translation. |
| 3 | Cartridge content made of two files (`.bin` with a sidecar `.cfg`) in content identification and launch. To verify against `top-content`. | D5, F1 | Only `.rom` and hash-table launches. |
| 4 | Pass-through cartridge-slot parts outside the Mega Drive family (ADR-0041 generalised): ECS, then Intellivoice, then the cartridge, each seeing the bus. | H2, H3 | Peripherals as machine options instead of parts. |
| 5 | A second, unrelated crystal inside one machine without a second domain (the 3.12 MHz speech clock): an exact rational divider from the reference grid is enough, and needs agreement that this is the house pattern. | H1 | A dedicated domain for one chip. |
| 6 | Input: a controller with a 16-direction disc and a 12-key pad per player, and pointer clicks on an on-screen keypad delivered as guest input. | F2, F3 | Keys only. |

Numbers assigned at integration (not gaps): machine tag, chunk ids, schema
lock family, an audio rate entry, the firmware pool directory.

## Execution profiles

- **Exact:** the only engine. Machine-cycle processor with bus phases, STIC
  frame sequencer on the same grid, row-at-copy rendering, sound chip
  clocked from the grid, speech from a rational divider.
- **Play:** the same engine under the Play name (D12). Internal batching
  that cannot change results (running the processor to the next STIC event)
  is allowed inside Exact.

## Debugger and desktop

- Debugger: CP1610 registers and flags with the double-byte latch;
  disassembly in the SDK-1600 mnemonic style; word-oriented memory regions
  with their width; bus-phase trace; STIC register view with the access
  window state and frame-sequence position; background table and card
  viewers for GROM and GRAM; MOB list with collision bits; sound registers
  in the machine's address order; speech FIFO and microcode position.
- Desktop: one sidebar entry; model choice (baseline first); Intellivoice
  and ECS as attachable parts; two controllers with disc, keypad and three
  action inputs; on-screen keypad with the user's overlay image (ADR-0043
  content overlays); firmware check by SHA-1 with a clear message naming
  the missing image by role.
  *Note of 2026-12-24:* [ADR-0067](../../adr/0067-keypads-and-keyboards.md) §6
  replaces the route through ADR-0043: the overlay image is a setting of the
  player for that game.

## Verification

- Processor: our own instruction vectors from the manual (A4); the SDK-1600
  test and example programs as black-box programs.
- STIC: probe programs for the access windows and the bus-request schedule;
  picture comparison against the reference emulator's output on the SDK
  examples.
- Sound: the existing `top-ay` tests extended to the new variant.
- System: firmware boot to the title screen of a homebrew program built
  from source; original-era cartridges by hash with owner-supplied media.

## Risks

1. **No processor test corpus.** There is no public single-step suite for
   the CP1610. Correctness rests on the manual, our own vectors and the
   reference emulator. Mitigation: A4 before the machine runs anything; a
   differential trace against the reference as a later tool.
2. **STIC timing is thinly sourced.** The cycle-exact frame sequence comes
   from one family of write-ups, and their site did not answer during the
   research session (U-4300, U-4302). Mitigation: B1 first; all constants
   in one table.
3. **Nothing runs without proprietary firmware**, and the project's
   firmware pool has no Intellivision image yet (U-4304). Mitigation: the
   owner supplies the images; I4 gives a firmware-free path for homebrew.
4. Cartridge files without a map need a hash table we must compile
   ourselves (D7).
5. Speech quality depends on details the design specification leaves open:
   the noise generator, adder overflow and output scaling (U-4306).
