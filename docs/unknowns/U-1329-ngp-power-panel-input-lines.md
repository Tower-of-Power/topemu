# U-1329 — Power and panel

## Question

What are the Power polarity, debounce, sampling and the full meaning of $B0/$B1 high bits?

## Why it matters

A false Power edge or battery warning changes boot and shutdown. Raw panel reads can differ from the BIOS lever byte.

## What the references say

SNK System Work documents a debounced lever byte. ares `cpu/io.cpp:647–675` and `cpu/cpu.cpp:70–75,102–108` use active-low raw Power and a falling-edge NMI, set backup-good and bit 2, and expose an optional debug button. MAME `ngp.cpp:251–257,612–631` reports an active-high raw press and sets backup-good. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Capture Power electrical level and raw I/O reads on press/release. Compare $B1 with/without the coin cell and link cable. Observe how the BIOS filters successive panel changes.

## Current implementation choice

Use ares polarity and normal battery defaults, with deterministic transitions. Treat opposing directions and development-input bit 7 as board or input-policy questions.

See also [U-1320](U-1320-ngp-inputs.md).
