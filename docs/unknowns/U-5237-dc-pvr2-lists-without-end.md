---
system: dc
component: "PowerVR2 renderer"
question: "What does the renderer do with a region array or an object list that never ends?"
impact: low
impact_note: "broken display lists only"
filed_from: "[renderer input](../../crates/top-pvr2/src/scene.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5237 — PowerVR2: display lists without an end

- **Question** — What happens in a render whose region array has no entry with the last-region bit, or whose object list links back to itself? Does the chip read on around the memory until the program resets it, and does any error interrupt come?
- **Why it matters** — A program with a broken list hangs or recovers depending on the answer.
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §3.7.7: the bit "must be set" for the last tile. §8.4.2: a render that has not ended needs a reset of the CORE before another one.
- **Current implementation choice** — `top_pvr2::scene` stops a walk after as many words as the memory has, and the render ends as usual.
- **How it could be settled** — A console test with such lists that watches the end-of-render interrupts.
