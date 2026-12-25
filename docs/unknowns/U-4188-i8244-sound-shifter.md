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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) and the archived homebrew developer documentation (Gust) agree on a 24-bit register, two rates (one bit per 16 or per 4 lines), a recirculate bit, a noise bit and a 4-bit volume (`corroborated`). Comparing [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:349-358`, `:772-835`) and [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:1344-1437`) gives `consensus` that `$A7` is the high byte and `$A9` the low byte, the register shifts right toward bit 0 at nominal rates of line÷16 and line÷4, and a sound service interrupt (when `$A0` b2 is set) is due every 24 shifts. They diverge sharply elsewhere, so MAME is `single-source (MAME)`: MAME shifts even while `$AA` b7 is 0, leaves `$AA` b6 unconnected (always recirculates bit 0 to bit 23), XORs bits 0 and 5 into bits 15 and 23 for noise, holds a due shift back on writes to `$A7–$A9` while resetting the 24-shift count, returns 0 on reads of `$A7–$A9`, and drives volume by 16-clock PWM. O2Hawk shifts only while enabled, reloads shadow registers on enable or after 24 shifts when b6=1 and b4=0, XORs bit 0 with low-byte bits 7 and 4 into bit 23, counts 455/1,820 audio ticks, and reads back shadow bytes. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) (`:94-95`) notes that tests on an 8244 found no sound interrupt while a Philips service test cartridge for the 8245 expects one. Hardware behaviour remains open.
- **How it could be settled** — A console service manual sound section; a recording of a known register pattern from both an 8244 and an 8245.
- **Current implementation choice** — The same as the reference (`single-source (MAME)` where the two diverge), sound interrupt on both parts.
