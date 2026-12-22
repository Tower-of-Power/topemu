---
system: 32x
component: "SH-2 fetch queue"
question: "How many instruction words ahead of EX does the fetch queue hold under waits and at a half-longword entry? Branch redirects settled 2026-11-30 (C4). RTE still open"
impact: medium
impact_note: "speculative IF and peer-overwrite tests"
---
# U-0180 — SH-2 fetch-ahead distance under waits and redirect

- System: `32x`
- Component: SH-2 fetch queue
- Impact: **medium** — discarded-opcode and peer-overwrite tests, and any cycle model that charges speculative IF
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How many instruction words ahead of the instruction in EX does the SH-2 fetch queue hold when a slot is stretched by waits, when execution enters at `P mod 4 = 2` without a queued pair, and when a branch or exception redirects?

## Why it matters

ADR-0004 requires the core to keep a fetch queue of address, word, and whether the fetch was bus-silent. The programming manual draws one unstalled aligned trace (when P is in EX, IF at P+4 obtains P+4 and P+6). It does not say whether a stall starts another sequential fetch, or how much of that queue survives a redirect. A core that keeps only the latest pair and a core that keeps an extra in-flight fetch disagree on which external reads a peer can observe.

## What the references say

- **Hitachi SH-1/SH-2 programming manual, §§7.4 and 7.7, figures 7.7, 7.80–7.82** — paired fetch from a longword boundary, silent IF for the upper half, and overrun fetches on a taken conditional branch at a 4n boundary (`official` for those drawings). Distance under waits and across a redirect is not stated (`unknown`).
- **Hitachi SH-1/SH-2 programming manual, figs. 7.78, 7.80, 7.82, 7.92 (2026-11-30, C4)** — for branch redirects the figures draw the overrun IFs. Taken BT/BF and BT/S/BF/S fetch A+4 in the branch's EX slot. BRA, BSR, BRAF, BSRF, JMP, JSR, RTS and RTE draw no IF while the slot's ID is stalled (`official` drawings). H §6.3.2 item 3 confirms overrun fetches are real fetch cycles.
- **Mednafen SH7095 (beetle-saturn-libretro `7126d65`, `mednafen/ss/sh7095.inc`, `sh7095_ops.inc`)** — matches the drawings for the BRA family, BT/BF and BT/S/BF/S. For RTE it adds the IF of A+4 (`single-source`).
- **srg320 SH core (`srg320/SH` `e5edb8a`, `core/SH_core.sv`)** — suppresses fetch requests while a multi-state instruction holds ID (`IFID_STALL`), so no taken branch overruns, BT/S included (`single-source`). MAME `a914b3e`, Kronos `e21fe2f` and PicoDrive `26ecb2b` have no fetch model.
- **docs/adr/0004-cpu-core-form.md, §17** — names fetch-ahead distance as a behaviour the SH-2 spec must either settle or carry as candidate behaviours.

## Partial resolution (2026-11-30, SH2-C4)

Settled in [SH7604, Fetch past a redirect](../../crates/top-sh7604/src/pipeline.rs). For the BRA family nothing is fetched past the longword holding the slot (`consensus`). For taken BT/BF and BT/S/BF/S A+4 is fetched and discarded (`official`). Still open:

- RTE: no overrun (fig. 7.92, srg320) against one IF of A+4 (Mednafen). The default is no overrun.
- Fetch-ahead under a stretched slot and at a half-longword entry, the original question.

## How it could be settled

Redirect part, including RTE: the fetch-overrun ROM in [SH7604, Test plan](../../crates/top-sh7604/src/lib.rs). Purge the cache, put the branch at 16k+12 or 16k+10, then read the address array for line 16k+16. This is self-measuring and needs no analyser.

Stalled-slot part: self-measuring dual-SH-2 ROM: from the peer, overwrite a future synthetic opcode at swept offsets and phases while the measured CPU is inside a stretched slot and at a half-longword entry. Record the first stale opcode executed and the external read addresses. A logic analyser on the instruction bus distinguishes a queued word from a new fetch.

## Current implementation choice

No code on `main` yet. The lockstep defaults are in the SH7604 pipeline header: the stage reference and the fold both follow the redirect table, RTE with no overrun. No hack is registered for this behaviour.
