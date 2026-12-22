---
system: sg1000 / sc3000
component: "SG power-on state"
question: "Which RAM bytes and PSG internal states are reproducible at power-on?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0524 · Which RAM bytes and PSG internal states are reproducible at power-on?

**Why it matters.** Direct boot and replay need reproducible defaults. Early sound and arbitrary readback depend on power history.

**Evidence.** [SC-3000H observations](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt) §4 report audible cold-start tone and short-cycle retention (`hw-measured` for that board). The [discrete PSG survey](../../crates/top-psg/src/lib.rs) records conflicting software defaults (`single-source` each). [TI VDP manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf) §2.1.7 defines only a subset of reset state (`official`).

**How to settle it.** With synthetic reset code capture first reads of RAM, VDP buffer and status and analog PSG output before initialization. Repeat with controlled discharge time. Compare bare data writes and noise restart timing. Record board and part markings.

**Current choice.** ADR-0015 Q-16 selects the SG/SC discrete cold preset v1. The emulator zeroes WRAM, VRAM and volatile cartridge RAM, resets the TI latches and starts the SN76489A model muted at its initial phase. The clocks share the cold origin. Physical Pause and SC RESET request NMI without reapplying the preset. The discrete noise output-stage delay also depends on [U-0290](U-0290-psg-sn76489-vs-sn76489a-noise-output-stage.md).
