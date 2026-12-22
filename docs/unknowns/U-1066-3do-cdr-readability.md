---
system: tdo
component: "CD-R optics"
question: "Which mechanisms reproducibly focus, read the TOC and deliver sectors from representative CD-R media?"
impact: medium
impact_note: hardware fixture qualification
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1066 — CD-R optical readability by mechanism

- **Question** — Which drive models and conditions can attain focus, read the TOC and repeatedly deliver data from representative CD-R media?
- **Why it matters** — The hardware lab needs repeatable optical fixtures and a way to distinguish a read fault from an ordinary guest boot decision.
- **What the references say** — The [FZ-1 Technical Guide](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf) lists regular and hybrid write-once formats (official). The manuals and emulator drive models do not supply a controlled optical matrix for known mechanisms and media condition (unknown). See drive notes 8 and 11.
- **How it could be settled** — Blocked on hardware. Compare a pressed control and authorized CD-R data/audio samples by known payload identity. Record focus, TOC availability and ordinary reads, as well as board/drive model and media condition. Record guest UI outcomes separately.
- **Current implementation choice** — Spec only. Describe what the image preserves and report sector-read faults separately from guest authentication. Do not infer physical readability from the container format.
