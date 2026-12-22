---
system: pcfx
component: "KING to SoundBox transfer timing"
question: "Which KRAM requests and byte strobes are serviced at the capture boundary under contention, and when does the IRQ become visible?"
impact: medium
impact_note: "The end IRQ can precede audible completion and can race KRAM access or a late stream refill."
---
# U-1748 — KING to SoundBox transfer timing

- System: `pcfx`
- Component: HuC6230 SoundBox
- Impact: **medium**

## Question

Which KRAM requests and byte strobes are serviced at the capture boundary under contention, and when does the IRQ become visible?

## Why it matters

The end IRQ can precede audible completion and can race KRAM access or a late stream refill.

## What the references say

NEC Device Notes §4.2 (official) describe a shared capture cycle, two channel selects, ordered byte strobes and last-complete-pair behavior. Mednafen 1.32.1 (single-source) performs an atomic word request and updates end/intermediate status on that request. PCFXemu adds a grant model in the same lineage. See the [SoundBox reference list](../../crates/top-core/src/pcfx/soundbox.rs) for revisions and locations.

## How it could be settled

Capture both byte strobes, HSYNC and the KING IRQ while making both channels request at once and sweeping KRAM access and video load.

## Current implementation choice

Use the atomic reference exchange, progressing the KING address and IRQ at fetch, then draining the latched payload.
