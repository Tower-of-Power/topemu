---
system: marty
component: "Sound"
question: "Do the switches of the MB87078 act with the control write, and which wins when both the 0 dB and the −32 dB switch are set?"
impact: low
impact_note: "wrong CD audio level in software that writes only the control register or sets both switches"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4740 — Control register of the electronic volume

**Question** — Do the switches of the MB87078 act with the control write, and which wins when both the 0 dB and the −32 dB switch are set?

**Why it matters** — Software that mutes CD audio with a control write alone would stay audible if the part waits for the next data write. Software that sets both switches would play about 32 dB too loud or too soft.

**What the references say** — The data sheet (Fujitsu, *MB87078*, edition 2) states each switch alone. Its timing figure (p6) and block diagram (p2) can be read as switches that the next data write latches, and a barely legible cell of its table (p4) as "0 dB wins". Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/audio/audio.cpp:246-267`, `:597-611`) and the FPGA core `Marty_MiSTer` (commit `06075787`, `rtl/gatearray/towns_audio_mixer.sv:93-106`, `:179-187`) apply the switches at once and let −32 dB win.

**How it could be settled** — A legible copy of the data sheet, or a line-output recording of a console that plays a CD audio tone while software changes only the control register, and then sets both switches.

**Current implementation choice** — The behaviour that Geartowns and the FPGA core share. See `crates/top-mb87078/src/lib.rs`, quirks 1 and 3.
