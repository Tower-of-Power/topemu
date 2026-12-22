---
system: ngp
component: "TLCS-900/H vector access"
question: "What reset fetches and split entry costs occur on the actual device?"
impact: medium
impact_note: "affects boot and narrow-bus IRQ latency"
---
# U-1307 — TLCS-900/H vector access

## Question

What reset fetches and split entry costs occur on the actual device?

## Why it matters

Boot timing and the first instruction in an IRQ handler depend on the width of the stack and vector regions.

## What the references say

Official TMP95C061 pp.7,11–13 give three meaningful vector bytes and a non-additive 8/8 interrupt total. CPU900H p.39 illustrates a two-wait external reset. ares [8,9] and MAME [10] obtain three reset bytes and read a long interrupt vector. Neither supplies a pin trace.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Capture RESET release and interrupt entry with the stack and vector regions independently switched between 8 and 16 bits. Count byte strobes including the fourth vector byte and measure until first target fetch.

## Current implementation choice

CPU2 (#329). Use three reset bytes, a long interrupt vector and the printed width totals in §7. For 8/8 the aggregate is known only as printed. Leave internal placement unqualified and use split beats for ordered comparisons.
