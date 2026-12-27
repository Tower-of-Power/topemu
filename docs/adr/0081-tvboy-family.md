<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0081 — Gakken Compact Vision TV Boy standalone machine

- Status: Proposed
- Date: 2026-12-27
- Deciders: Owner or delegated architecture guardian after independent review
- Inputs: ADR-0003, ADR-0046 §2, ADR-0063, ADR-0076, [hardware survey](../research/tvboy/README.md), [plan](../research/tvboy/plan.md)

## Context

Each cartridge carries a processor and a 4 KiB program. The MC6801U4
and HD6801V0P have different RAM starts and timers. Loading a file made
with the other processor could turn a RAM write into an external access,
even with identical program bytes. The MC6847 can also hold a display
byte that the processor has since overwritten. A snapshot of memory
alone cannot resume the picture. The evidence and confidence for the
wiring are in `crates/top-tvboy/src/lib.rs`.

## Decision

1. **Composition.** The chip crates `top-m6801` and `top-mc6847` own
   their respective continuations. The family `top-tvboy` owns the slot,
   memory, controls, sound, interrupt shaping and clock order. The machine
   `top-machine-tvboy` implements the kernel contracts, re-exported as
   `top_systems::tvboy`. Fit one resolved cartridge and one VDG character
   mask before power-on. There is no boot BIOS.
2. **Time.** Reuse the rate and checked horizon of `DomainId::Pcfx`,
   26,460,000,000 ticks per second. Take line and field periods from
   `top-tvboy`. Its working 228-clock line is one dot longer than a
   PC-FX line. Every live tick is an exclusive cut. Admit contact
   changes and warm reset at the cut. Expire the IRQ pulse, close any
   due sample, step the VDG and then clock the MCU on even dots.
   A simultaneous display fetch sees the byte before the CPU write.
   One global Exact table applies to every run.
3. **State.** Machine `TVBY`, behaviour epoch 1, all chunk versions 1.
   The path is the number below followed by three zero bytes. The CPU
   continuation counts local cycles within the opcode or interrupt
   entry. Changes to that sequence require an epoch review. Bind the
   power-on policy, ordering, clock, fitted part, audio revision and
   decoded glyph digest. The media manifest lists the 4,096-byte
   cartridge and 280-byte mask by SHA-256 and length, in that order.
   The host supplies the decoded rows along with the mask. No image
   bytes go in the file.

   | Path | Tag | Owner | Contents |
   | --- | --- | --- | --- |
   | 0 | `TVBD` | `schemas/tvboy.lock` | Cut, oscillator origin, held AS address and IRQ expiry |
   | 1 | `M681` | `schemas/shared.lock` | Processor, phase, ports, internal RAM, timer and SCI |
   | 2 | `6847` | `schemas/shared.lock` | Beam, pins, address and row counters, fetch and shift state |
   | 3 | memory key 1 | Shared memory format | One volatile 2 KiB 6116 |
   | 4 | `TVAU` | `schemas/tvboy.lock` | Sound pins, gain, decay, sample deadline and integral |
   | 5 | `TVIN` | `schemas/tvboy.lock` | Seven contact levels |

4. **Outputs.** Append native video source `Mc6847` at 40. Preserve
   456 × 262 timed dots with `SOURCE_BLANK` or colour codes 1–11 from
   `crates/top-mc6847/src/colour.rs`. Presentation can crop to 372 × 243
   visible dots. Scale the unipolar Q24 sample mean to positive signed
   16-bit range on both channels. The first frame ends at tick 551,250.
5. **Scope.** The standalone milestone excludes retail recognition,
   firmware discovery and decoding, session input queues, desktop,
   debugger, catalogue and comparison with external media.

## Consequences

The shared kernel needs no additional clock or scheduler primitive.
Every run processes every VDG dot, including when a sink discards the
picture. A warm reset changes the MCU phase relative to the VDG. The
board retains that phase origin and checks it on load.

Existing families keep their savestate identities. TV Boy replay is
deterministic because the saved cut, chip phases and input levels fix
the next event, including ties. The cost of processing every dot is
**UNVERIFIED**. No speed measurements have been taken.

## Alternatives considered

Rounding cuts to an E boundary loses changes between AS and E. Using
the PC-FX line period moves FS earlier on every line. Reusing an
existing video tag would give the same number two colour encodings.

## Acceptance tests

The tests of `top-machine-tvboy` compare one run, split runs and restored
runs for both parts, exercise contacts at falling E and distinguish warm
and cold reset. They check all raster slots, sample ownership and atomic
rejection of incompatible files. The standalone witnesses in
`crates/top-systems/tests/standalone_ids/tvboy.rs` pin both identities.

## Unverified and open questions

**UNVERIFIED** on hardware and retail images. The survey's Q1–Q9 remain
open, particularly mask packing, arbitration, reset reach, line timing
and analogue output. No TV Boy ledger range is allocated.
