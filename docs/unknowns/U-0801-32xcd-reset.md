---
system: 32xcd
component: reset retention
question: "What survives the MD button on each board when a CD grant or FIFO transfer is pending?"
impact: high
impact_note: restart during transfers
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0801 — 32X CD reset retention

- System — `32xcd`
- Impact — high — restart during transfers
- Source keys and contract — [composition §3](../../crates/top-core/src/x32cd/mod.rs (notes 6-7))

## Question

What survives the MD button on each board when a CD grant or FIFO transfer is pending?

## Why it matters

A hot restart can resume old SH code, lose an unconsumed word or let Sub finish a pending write.

## What the references say

R pp. 29, 83–87 (`official`) describes VRES. P `32x/32x.c:241–249`
posts that interrupt. G `genesis.c:276–289` retains CD state on warm
reset. A `system/system.cpp:67–72,179–195`, `mcd/mcd.cpp:207–227` and
`m32x/m32x.cpp:46–59` restart both add-ons and preserve both H-INT
latches (each emulator `single-source`). Physical ordering is `unknown`.

## How it could be settled

Use independent Main, Sub and SH entry counters and sentinels. Sweep
button timing over PRG grant, RET, partial FIFO, DMA commit and drive
activity. Record the first bus cycle on each side before software clears
state. Repeat with adapter RES, SRES and RES0 as controls.

## Current implementation choice

The composed button is each board's documented pulse: Main restarts, both SHs receive the VRES request with ADEN and RES unchanged, and the CD side keeps running (G, and [U-0550](U-0550-mcd-front-panel-reset-fanout.md)). It is not A's button action, which powers the whole stack again and has no VRES request. The manuals are not silent on this point, so the reference-emulator rule does not apply to it: R pp. 29, 71, 83–87 gives the button a VRES request and a hot path chosen from ADEN and RES still being set, and TB #33 states what CD software must do on a reset taken with ADEN=1. [Composition note 6](../../crates/top-core/src/x32cd/mod.rs) carries the reasoning and keeps A's row as the recorded divergence.

Each local reset stays separate. The button path only restarts Main and raises VRES, so it clears none of a pending PRG grant, a partly filled FIFO or a DMA in flight, the same as VRES on the cartridge 32X ([U-0205](U-0205-x32-reset-domain-retention.md)). No source settles what hardware does with them, and that is the part of the question that remains open. Track same-edge cancellation in [U-0123](U-0123-all-reset-between-grant-and-effect.md). This is an M6 specification decision. No new hack.

Witnesses for the retained cases live in `crates/top-core/tests/support/x32cd_reset.rs` (issue 280): the button around a PRG grant and around the DMA grant and effect edges with the CD FIFO partly read (`vres_during_prg_grant_at_line_end_keeps_one_effect`, `vres_does_not_cancel_a_sampled_dma_word`), the button with a partly written FIFO block (`button_preserves_a_partly_written_fifo_block`), the button leaving the Sub side executing across it (`button_leaves_the_cd_side_running`), RES around a pending CD PRG grant, around the DMA grant and effect edges, and with queued words (`res_during_pending_cd_prg_grant_settles_cd_grant_once`, `res_revokes_dma_but_settles_physical_grants_once`, `adapter_res_clears_irqs_but_keeps_queued_words_and_warm_vectors`), and a Sub reset with a partly written FIFO block (`sub_res0_then_sres_preserve_the_adapter_and_partial_fifo`).
