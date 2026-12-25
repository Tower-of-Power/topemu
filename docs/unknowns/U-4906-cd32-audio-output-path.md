---
system: cd32
component: "Audio output stage"
question: "What is the level of CD audio relative to Paula, and is the switchable low-pass filter of the computers fitted?"
impact: low
impact_note: "loudness balance and brightness of the sound"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4906 — Audio output path of the console

- **Question** — Two points are open: the mixing ratio of CD audio and the Paula output, and whether the filter that CIA-A port A bit 1 switches on the computers exists on this board.
- **Why it matters** — Titles that mix CD music with sampled effects depend on the balance, and music written on a computer may switch the filter.
- **What the references say** — Secondary sources say only that both are mixed in the analogue domain. WinUAE, at the revision of the [reference note](../research/cd32/references.md), has no filter setting of its own for this console: it uses the one of the Amiga 1200, which includes the switchable filter. MAME gives CD audio a fixed gain without a source. Neither is evidence about the board.
- **How it could be settled** — The service manual schematics give the resistor values (ticket R-7); a recording from the line output would confirm them.
- **Current implementation choice** — `PaulaState::output` in `crates/top-paula` gives the two channels without a filter. The mixing with CD audio is not written yet.
