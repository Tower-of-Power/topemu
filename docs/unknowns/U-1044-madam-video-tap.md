---
system: tdo
component: "Native video tap"
question: "Which digital color and key signals cross the stock encoder boundary on integrated and extension boards?"
impact: medium
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1044 — Integrated and external video routing and native tap

- **Question** — Which digital color and key signals cross the stock encoder boundary on integrated and extension boards?
- **Why it matters** — A distinct digital path or encoder-key signal may require a versioned extension to canonical output.
- **What the references say** — The Panasonic FZ-1 schematic and §3-1-3 establish discrete CLIO RGB888 before the encoder. 3DO Development Repo terminology identifies Anvil as integrated. Equivalent taps and extension behavior are unverified on those board variants. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Compare encoder data and keying on a known Anvil board against a discrete FZ-1 using a palette ramp, bypass and blanking. Trace the integrated encoder route if the bus is inaccessible externally.
- **Current implementation choice** — Emit the discrete-board post-VDLP RGB888 code. Defer any extension until the output path is documented. The crate currently contains the specification only.
