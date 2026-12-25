---
system: vb
component: "VSU"
question: "Which edge rules does the sound chip follow where the documentation is silent?"
impact: low
impact_note: "phase of a restarted or reprogrammed channel"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4131 — VSU edge rules

**Question** — The documentation gives every stepping rule of the chip, and the header of `top-vsu` records them. It does not say when the automatic stop starts to count, whether a frequency written during a wave step changes that step, or what a shorter envelope step does to the running one. It also reports, without an explanation, 5 to 10 ms of silence when a channel starts with its envelope enabled.

**Why it matters** — The phase of a channel that software restarts or reprograms while it plays.

**What the references say** — Sacred Tech Scroll, VSU section, read in full on 2026-12-24 (doc-verified for the rules, silent on these points). Mednafen 1.32.1 (`src/vb/vsu.cpp:95-440`): the automatic stop and the envelope count from the SxINT write, a new frequency counts from the next step, and one output sample takes 120 clocks (single-source). It restarts a channel only when the write also enables it, and then also drops a swept frequency, against the documentation.

**How it could be settled** — A console recording.

**Current implementation choice** — The project choices listed in the `top-vsu` header; the silence is not modelled.
