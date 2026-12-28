<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0094 — Zeebo and N-Gage identity allocation

- Status: Accepted, subject to the draft checks and independent review of the implementing revision
- Date: 2026-12-28
- Deciders: Architecture guardian under the owner's delegation
- Inputs: #3063 and its clock rulings, [N-Gage gap 9](../research/ngage/plan.md), [ADR-0053 §2](0053-playstation-family.md), [ADR-0056 §2](0056-saturn-family.md), [ADR-0063 §6](0063-video-frame-contract-views-interlace-rasters.md), [ADR-0075](0075-arcade-family.md), [ADR-0083](0083-hyperscan-family.md)
- Amends: [ADR-0062 §§3–4](0062-zeebo-family.md)

## Context

An observation tagged 28 already means Arcade. Applying the original Zeebo
assignment would give the same cut two meanings. HyperScan uses 29. The
display namespace is independent and still has the hole at 31 reserved for
Zeebo. The N-Gage plan needs a clock before its first assembly can run.
ADR-0061 remains reserved for its family design.

## Decision

1. **Wire values.** Use these rows in `crates/top-time/src/lib.rs` and
   `crates/top-bus/src/av.rs`. Domain and video numbers travel in separate
   fields. Neither family needs an audio source tag for output samples.

   | Family | Domain and constructor | Video source and layout | Machine tag | First lock | Facade |
   | --- | --- | --- | --- | --- | --- |
   | Zeebo | `Zeebo = 30`, `Time::zeebo` | `ZeeboDisplay = 31`, `Rgb888` | `ZEBO` | `schemas/zeebo.lock` | `zeebo` |
   | N-Gage and QD | `Ngage = 31`, `Time::ngage` | `NgageLcd = 42`, `Native` bits 0–11 | `NGAG` | `schemas/ngage.lock` | `ngage` |

2. **Fixed rates.** Both grids start at timebase revision 1 in
   `crates/top-time/src/fixed.rs`. Zeebo keeps the cost model of ADR-0062 §3
   in both regions. The N-Gage processor rate is nominal (consensus) and
   the 64 Hz timer is official ([research §2](../research/ngage/README.md#2-hardware-inventory)).
   Both models share them.

   | Grid | Ticks per second | Exact intervals in ticks | Live horizon in whole years of 365 days |
   | --- | ---: | --- | ---: |
   | Zeebo | 528,000,000 | millisecond 528,000 · field 8,808,800 · 48 kHz pair 11,000 | 1,107 |
   | N-Gage | 104,000,000 | 64 Hz timer 1,625,000 | 5,624 |

   Follow ADR-0053 §2. Reject a deadline at or beyond `u64::MAX` less one
   second of ticks before committing effects. Alignment with no live result
   returns the terminal sentinel `u64::MAX`.

3. **Choosing another clock** (#3063). A fixed divider or locked multiplier
   uses its parent's domain. For an independent oscillator, use a separate
   domain with exact rational comparison (ADR-0028 §1), or a common grid
   with a documented, checked and tested horizon. Save the rational remainder
   of a fractional period unless the saved cut already determines it exactly.
   For example, Intellivoice divides 3.12 MHz by 312 and restores the next
   10 kHz sample from the absolute tick (ADR-0050 §2,
   `crates/top-machine-intv/src/voice.rs:176-179,209-219`).
   Output-only sample rates use a publication grid (ADR-0028 §6).

   ADR-0056 §2 allows a nominal adjustment only within 2 ppm, well inside
   part tolerance, with integral periods and both values recorded. Larger
   differences require a saved remainder or a separate domain. Neither new
   grid adjusts a nominal rate. Record provisional rates and their evidence
   in the family decision. Changing the adopted clock ratios requires a new
   timebase revision and behaviour epoch. For example, Pippin uses a provisional
   66 MHz bus and 16.5 MHz time base on its 9.702 GHz grid
   ([U-5020](../unknowns/U-5020-pippin-clock-tree.md), ADR-0058 §2).

4. **Ownership.** `top-zeebo` and `top-ngage` own their machine tags. Each
   family's first machine pull request creates the lock with its first real
   saved layout and exports the assembly from `top-systems` under the name
   above. No placeholder layouts or assemblies are registered.

## Consequences

Every shipped wire value, scalar descriptor, behaviour epoch and saved layout
stays unchanged. New cuts use integer arithmetic with deterministic exhaustion.
The new rows add no work to existing scheduler loops.

## Alternatives considered

- Reassigning Arcade or HyperScan would reinterpret existing state and traces.
- Giving Zeebo a later display number would abandon the reserved value in
  ADR-0062 §4 without resolving any collision.
- Making the 64 Hz timer a domain would introduce cross-domain comparisons
  for a whole number of processor clocks.

## Acceptance tests

- Check both rates, foreign cuts, strict alignment, overflow and the last
  live deadline. A Zeebo post on a field edge waits for the following one.
- Round-trip cuts, chip scalars, observations and host wire tags. Reject
  unknown tags and keep the Drive exclusion for scalar state.
- Pin machine tags, pixel layouts, blanking and recording bytes alongside
  earlier sources.

## Unverified and open questions

The two machines and their saved layouts remain **UNVERIFIED**. The N-Gage
[PLL and sleep clock](../unknowns/U-5302-ngage-clock-tree.md) and
[panel refresh](../unknowns/U-5300-ngage-panel-refresh.md) remain open.
The Zeebo [posting model](../unknowns/U-5430-zeebo-frame-post-and-pacing.md)
remains a model. ADR-0062's open owner decisions are unchanged.
