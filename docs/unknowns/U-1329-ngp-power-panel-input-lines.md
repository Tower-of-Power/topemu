---
system: ngp
component: "Power and panel"
question: "What are the Power polarity, debounce, sampling and the full meaning of $B0/$B1 high bits?"
impact: medium
impact_note: power event delivery and backup checks
---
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

BOOTIO1 feeds both edges to the MCU with the gate open, including release
when IIMC.0 is set. The raw level follows the button behind a closed gate
and enabling the gate alone creates no edge. With virgin RAM and no cart,
both World BIOSes in the headless test return to their wait after a press
at field 90 and release at 100. Releasing at 120 reaches powered-on VRAM
initialization. This is a fixture observation, not a measured debounce
threshold. Compare both scripts on hardware.

A later run (#2175) narrowed the boundary. With virgin RAM and a press at
field 90, 21 to 25 fields held return to the wait and 26 to 30 switch the
console on. The Color image `edc13192054a59be49c6d55f83b70e2510968e86` and the
monochrome World image `470781ddb614d4eca11e5a3d8a97be0e04314af6` agree. The
session holds Power for 30 fields (`top_ngp::persist::RELEASE_TICKS`). The
hardware threshold is still unmeasured.

Switching off needs a longer hold. In both images the Power NMI clears a
counter at `$6C1C`. The BIOS VBlank handler then adds one for each VBlank
that finds the button down, and a release ends the count. At `$1F` (31) it
sets bit 7 of `$6F85`, and the next VBlank calls the shutdown vector. This is
our reading of the images. A close that held Power for 30 fields left both
running until its deadline. The session now holds it for 40 fields
(`top_ngp::persist::CLOSE_HOLD_TICKS`).

See also [U-1320](U-1320-ngp-inputs.md).
