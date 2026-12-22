---
system: pcfx
component: "IRQ, NMI, fatal exception and HALT edges"
question: "What are the isolated entry and return clock phases, how does NMI relatch, and are both ECR halves and fatal writes visible on retail PC-FX?"
impact: high
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1704 — IRQ, NMI, fatal exception and HALT edges

- System — `pcfx`
- Impact — high
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

What are the isolated entry and return clock phases, how does NMI relatch, and are both ECR halves and fatal writes visible on retail PC-FX?

## Why it matters

Small differences change handler return or exception recovery, and make kernel timing probes disagree.

## What the references say

NEC Architecture §§5.3 and 6 describe vector state, NMI latch and fatal writes (official). Mednafen omits external NMI/fatal writes, can run past HALT until its event, and replaces both ECR halves on IRQ (single-source). FE_game hwtest6 and DIAG12 K19 time complete handler paths (hw-measured).

## How it could be settled

Use a one-instruction handler with a marked vector/cache setup, then add a prior duplexed exception. Capture reset/NMI and fatal write strobes where accessible.

## Current implementation choice

Use the architectural entry state and HALT boundary. Use zero separate entry clocks in the reference timing model, with the board charging actual bus waits.
