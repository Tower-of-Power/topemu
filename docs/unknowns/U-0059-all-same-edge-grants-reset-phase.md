---
system: all
component: "Bus arbitration (all systems)"
question: "When two masters request a shared bus (or a line changes) on the same clock edge, who wins on real hardware — and what is the physical clock phase ..."
impact: high
impact_note: determinism claims rest on unmeasured ties
---
# U-0059 — Same-edge grant winners, tie priority, and reset clock phase per board

- System: `all`
- Component: Bus arbitration (all systems)
- Impact: **high** — determinism claims rest on unmeasured ties
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When two masters request a shared bus (or a line changes) on the same clock edge, who wins on real hardware — and what is the physical clock phase relationship at reset on each board?

## Why it matters

The scheduler (ADR-0002) must order same-edge events somehow. Stable device-ID order is only safe for independent commuting events; real arbiters have priority, grant history and synchroniser delays that no current spec states. If the tie rule is wrong, exact-mode lockstep is deterministically wrong instead of nondeterministically right.

## What the references say

- **docs/research/reviews/stack-review-astra.md, Time/causality** — 'Leave unknown same-edge winners as explicit lab questions'; 'Physical phase at reset and synchronizer delays require evidence per revision' (proposal; hardware behaviour `unknown`).
- **docs/research/reviews/stack-review-fable.md, §2.2** — ordering rule breaks ties by fixed master id as a design choice; the hardware tie behaviour itself is not claimed (`[lead]` level).
- **crates/top-m68000/src/state.rs §1.2 item 3 and new-unknowns item 8** (added 2026-11-29) — The E-clock divider is free-running. FX68K clears it on power-up (`fx68k@0602ee4:fx68k.sv:468-504`). The UM does not state the phase. On the clock where `/RESET` and `/HALT` are both negated, what is `e_counter`, and is that the same for cold power-on and warm reset? The first autovectored interrupt's length depends on it ([U-0085](U-0085-md-68k-vpa-iack-eclock-bounds.md)). Confidence: `unknown`. This is the phase half of this entry, not a second unknown.
- **docs/adr/0002-timebase-and-scheduling.md §6 and §14** (added 2026-11-29) — Which lines cross a synchroniser, its depth, its pulse filtering, and its state at reset are explicitly this entry. The ADR's receiving-record structure is `placeholder`. Also filed here rather than beside it: when two buses disagree about priority across a bridge, which bus's order wins (§4.4). Same-instant *data* writes to dual-port storage are a different question, [U-0124](U-0124-all-same-instant-write-winner.md).

- **Added 2026-11-29 (ADR-0002 r4 §14):** the state of a 68000's `/IPL` filter at reset, and whether it is clocked while the CPU is held in reset — `unknown`.

## How it could be settled

Hardware-lab: phase-swept contention ROMs (E1.7) on each composition (68K/Z80, dual-SH-2, Word RAM) logging grant order versus relative phase into save RAM, plus logic-analyser reset-phase captures per board. The E-clock half is the same HV-counter ROM as U-0085, repeated across a warm reset. Until then, ADR-0002 must record the tie rule as a decision under uncertainty, not as hardware fact.

## Current implementation choice

The current choice is implemented in `crates/top-bus/src/lib.rs` (`TiePolicy`), with the Mega Drive clock phase in `crates/top-core/src/md/mod.rs` (`clock`).

ADR interim (`docs/adr/0002-timebase-and-scheduling.md` §0 decision 7 and §8): grant ties, reset phases, and synchroniser depths are `TiePolicy` configuration. Defaults are holder-then-rank on each bus, all phases and crossing delays 0. The 68000 spec does not pick an E-clock phase. FX68K's power-up clear is a lead, not the adopted phase.
