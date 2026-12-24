---
system: marty
component: "Sound"
question: "What are the relative levels of FM, PCM, CD audio and the buzzer at the console's output?"
impact: medium
impact_note: "wrong balance between music, effects and CD audio"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4707 — Levels of the sound sources

**Question** — What are the relative levels of FM, PCM, CD audio and the buzzer at the console's output?

**Why it matters** — Wrong balance between music, effects and CD audio.

**What the references say** — the *FM TOWNS Technical Databook* (3rd ed.) draws the routing without levels. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) derives CD audio and the buzzer about 12 dB below FM full scale from recordings of a Marty 2, and uses 5/8 for PCM (`src/audio/audio_inline.h:38-43`, `src/audio/audio.cpp:38-39`). The FPGA core `Marty_MiSTer` (commit `06075787`, `rtl/gatearray/towns_audio_mixer.sv:224-236`) has the same FM level, 1/2 for PCM, 7/32 for CD audio and a buzzer of 4096 on one side of zero, and calls the buzzer unmeasured.

**How it could be settled** — Line-output recordings of the public test disc's level schedule from more than one console.

**Current implementation choice** — The levels of Geartowns, as named constants in `crates/top-marty/src/mixer.rs`.
