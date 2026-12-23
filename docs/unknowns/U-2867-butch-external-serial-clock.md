---
system: jag
component: "External serial clock behavior"
question: "What are the receiver and DAC clock phases and IRQ behavior at idle, stop, seek and both speeds, including switching between internal and external clocks? Probe the serial bit/word clocks, data and DSP IRQ while toggling CD_jeri and SMODE during 1× audio, 2× data, pause and seek."
impact: medium
impact_note: "audio startup, clock changes and optional DSP data transfers"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2867 — External serial clock behavior

- **Question** — What are the receiver and DAC clock phases and IRQ behavior at idle, stop, seek and both speeds, including switching between internal and external clocks?
- **Why it matters** — DSP reads and audio playback depend on clock ownership and on the first valid serial word after a transition.
- **What the references say** — Atari specifies the slave setting and the data rate. Virtual Jaguar clocks the slave SSI at 44.1 kHz regardless of data speed and supplies silence between media transfers. Idle behavior is single-source. See note 6. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Probe the serial bit/word clocks, data and DSP IRQ while toggling CD_jeri and SMODE during 1× audio, 2× data, pause and seek.
- **Current implementation choice** — A powered drive supplies 44.1 kHz zero words to routed slave Jerry while paused, stopped, seeking or empty. Idle edges do not publish a FIFO pair, subcode, sector status or an error. Play and resume enter on the next eligible frame boundary. The I²S word-select boundary occupies the preceding word’s last bit time, so that bit still arrives at the previous cadence when a stream ends. CD-DA stays at 44.1 kHz and 2× data delivers 88.2 kHz pairs. Native speed changes take effect at the next sector boundary or when starting a stopped stream. Hardware measurement is still needed for the phase and IRQ at clock ownership and speed transitions, including alignment of the first word when Jerry switches back to the CD clock mid-word.
