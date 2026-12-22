---
system: tdo
component: "CLIO overlays"
question: "What drives the bypass PRNG, and how do overlay, key and absent inputs affect the emitted color?"
impact: medium
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1042 — Bypass PRNG and SlipStream/key behavior

- **Question** — What drives the bypass PRNG, and how do overlay, key and absent inputs affect the emitted color?
- **Why it matters** — Bypass-bit noise or overlay underflow appears directly in the native digital samples.
- **What the references say** — Opera Hardware Specification §§3.15.3–3.15.4 describes video-clock PRNG low bits, transparency and two SlipStream samples. The VDLP community page translates the enable fields. There is no pinned RTL or measured sequence here. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Capture RGB and the encoder key signal on repeated cold/warm starts. Vary RANDOMEN, replicate and bypass selection, and supply identified digital or external video test patterns where supported.
- **Current implementation choice** — Use zero and replicated bypass modes as specified. Keep any PRNG state clock-driven and record unsupported overlay cases. The crate currently contains the specification only.
