---
system: 32x
component: "SH-2 fetch queue / external bus"
question: "Does a fetch discarded by a miss, MA split or exception still complete on the bus if it was already granted? Branch part derived 2026-11-30 (C4)"
impact: medium
impact_note: pin order and peer contention
---
# U-0181 — Bus order of SH-2 fetches discarded by a redirect

- System: `32x`
- Component: SH-2 fetch queue / external bus
- Impact: **medium** — bus traces, contention with the peer, and exception entry timing
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When a cache miss, an MA/IF split, an exception or a branch redirect discards a sequential fetch, does a fetch that was already granted complete on the external bus before the target fetch, or is an ungranted fall-through request squashed?

## Why it matters

The programming-manual timelines show overrun instruction fetches and say their opcodes are discarded at the redirect while the bus effects remain. They do not order those beats against the new target fetch. Two cores can retire the same architectural state and still disagree on pin order, which is what a logic analyser and the other SH-2 observe.

## What the references say

- **Hitachi SH-1/SH-2 programming manual, figures 7.79–7.82 and 7.95–7.97** — taken branches and the three exception pipelines can overrun IF. The drawings do not state cancellation of an already requested beat (`official` that overrun exists; `unknown` for bus order).
- **Hitachi SH7604 hardware manual §§8.4.1, 8.4.5, fig. 8.4; §6.3.2 item 3** — a cacheable read miss fills the whole 16-byte line by LRU before the access completes. With CCR.ID set, an instruction miss reads without replacement. Overrun fetches are real instruction fetch cycles (`official`).
- **Mednafen SH7095 (beetle-saturn-libretro `7126d65`)** — a discarded fetch is a full `MemReadInstr`: it fills the line on a miss and the CPU waits (`single-source`). srg320 `e5edb8a` never issues one at a redirect.
- **crates/top-sh7604/src/lib.rs** — requires the queue to retain bus effects of discarded opcodes and leaves the order open.

## Partial resolution (2026-11-30, SH2-C4)

Branch redirects, derived from the official sources above: an overrun IF listed in [SH7604, Fetch past a redirect](../../crates/top-sh7604/src/pipeline.rs) is a full fetch. On a miss it fills and can evict a line. It sits in the slot before the target IF, so it finishes, fill included, before the target fetch. No model requests an unlisted fetch at a branch, so nothing is squashed there. The default is `Completes`. Hardware confirmation is still needed. Exceptions, MA splits and the pin order of the beats stay open.

## How it could be settled

The fetch-overrun ROM in [SH7604, Test plan](../../crates/top-sh7604/src/lib.rs) uses address-array readback to show whether the discarded fetch filled a line. FRT timing against a hitting control shows whether the CPU waited for that fill before the target fetch. Exact pin order still needs the capture below.

Place the fall-through instruction on a cache-line boundary so the speculative fetch misses. Capture fetch addresses and strobes and compare them with the MA beat and with the handler or branch-target timestamp. Both the taken and not-taken paths, and an interrupt taken at the same boundary, are required.

## Current implementation choice

No code on `main` yet. The lockstep default for both models is `Completes`, with `SquashUngranted` kept as a variant. No hack is registered for this behaviour.
