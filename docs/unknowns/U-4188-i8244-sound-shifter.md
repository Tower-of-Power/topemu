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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) and the archived homebrew developer documentation (Gust) agree on a 24-bit register, two rates (one bit per 16 or per 4 lines), a recirculate bit, a noise bit and a 4-bit volume (`corroborated`). The rates as 983 and 3,933 Hz in the first and 981 and 3,925 Hz in the second match line rate ÷ 16 and ÷ 4. Neither gives the shift direction, the noise polynomial or the condition for status b2. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) always recirculates and does not connect the documented recirculation bit; noise returns bit 0 XOR bit 5 at bits 23 and 15; the service is due every 24 shifts. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) notes that tests on an 8244 found no sound interrupt while a vendor test program for the 8245 expects one.
- **How it could be settled** — The Intel data sheet; a recording of a known register pattern from hardware; the reference emulator as interim contract.
- **Current implementation choice** — The same as the reference, sound interrupt on both parts.
