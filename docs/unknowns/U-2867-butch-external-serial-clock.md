---
system: jaguar
component: "External serial clock behavior"
question: "What are the receiver and DAC clock phases and IRQ behavior at idle, stop, seek and both speeds, including switching between internal and external clocks? Probe the serial bit/word clocks, data and DSP IRQ while toggling CD_jeri and SMODE during 1× audio, 2× data, pause and seek."
impact: medium
impact_note: "audio startup, clock changes and optional DSP data transfers"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2867 — External serial clock behavior

- **Question** — What are the receiver and DAC clock phases and IRQ behavior at idle, stop, seek and both speeds, including switching between internal and external clocks?
- **Why it matters** — DSP reads and audio playback depend on clock ownership and on the first valid serial word after a transition.
- **What the references say** — Atari specifies the slave setting and the data rate. Virtual Jaguar clocks the slave SSI at 44.1 kHz regardless of data speed. See note 6. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Probe the serial bit/word clocks, data and DSP IRQ while toggling CD_jeri and SMODE during 1× audio, 2× data, pause and seek.
- **Current implementation choice** — Route the stream as an external source when Jerry is in slave mode. Keep GPU FIFO arrival timing separate from DSP sample strobes. The provisional external clock runs only during playback, with the I²S word-select boundary in the preceding word’s last bit time. CD-DA stays at 44.1 kHz and 2× data delivers 88.2 kHz pairs. Install native speed changes at the next sector boundary or when starting a stopped stream.
