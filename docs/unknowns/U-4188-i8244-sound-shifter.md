---
system: odyssey2
component: "Intel 8244 / 8245"
question: "In which order do `$A7–$A9` shift out, what is the noise source and where does it enter, does the register shift while sound is disabled, and when is the service flag raised?"
impact: medium
impact_note: "every sound effect"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4188 — Sound: bit order, noise, service flag

- **Question** — In which order do `$A7–$A9` shift out, what is the noise source and where does it enter, does the register shift while sound is disabled, and when is the service flag raised?
- **Why it matters** — The register contents are the waveform. The wrong order plays every effect backwards; the wrong noise changes explosions and engine sounds.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) and the archived homebrew developer documentation (Gust) agree on a 24-bit register, two rates (one bit per 16 or per 4 lines), a recirculate bit, a noise bit and a 4-bit volume (`corroborated`). The rates as 983 and 3,933 Hz in the first and 981 and 3,925 Hz in the second match line rate ÷ 16 and ÷ 4. Neither gives the shift direction, the noise polynomial or the condition for status b2.
- **How it could be settled** — The Intel data sheet; a recording of a known register pattern from hardware; the reference emulator as interim contract.
- **Current implementation choice** — `top-i8244` treats `$A7` as the high byte and shifts towards bit 0, outputs bit 0 at the programmed volume, recirculates into bit 23, shifts only while enabled, ignores the noise bit and never raises the service flag.
