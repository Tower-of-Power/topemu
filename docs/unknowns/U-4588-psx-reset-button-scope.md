---
system: psx
component: "Console"
question: "Which parts of the console does the reset button leave alone?"
impact: low
impact_note: "software that looks for its own data after a reset; the first field after a reset"
filed_from: "[PlayStation machine](../../crates/top-machine-psx/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4588 — What the reset button leaves alone

- **Question** — Which parts of the console does the reset button leave alone?
- **Why it matters** — Software could keep data in main RAM, video memory or sound memory over a reset. The chips could also hold registers, or a disc could go on spinning.
- **What the references say** — Mednafen has no reset of its own: its button switches the console off and on, which clears the main and the video memory, and a note in its source calls that wrong for the controllers (`single-source (Mednafen)`, `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:libretro.c:2735-2775`). `psx-spx` does not describe the button.
- **How it could be settled** — Fill the three memories and the chip registers from a program, press the button, and read them back from a replacement firmware.
- **Current implementation choice** — The processor and every chip return to their state at power on. The memories keep their contents, because memory chips have no reset input (`inferred`). Controllers and memory cards keep their own state. The picture starts a new field. The console starts again as the button goes down and runs while it is held; on the real one the reset line probably stays low until the button is up (`inferred`).
