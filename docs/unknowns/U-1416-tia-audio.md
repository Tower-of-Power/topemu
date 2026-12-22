---
system: a2600
component: "TIA audio phases"
question: "Which sub-cycle phases and output transfer curves apply to separate and tied sound pins?"
impact: medium
impact_note: phase and gain errors change the waveform of sample playback
---
# U-1416 — TIA audio phases

**Question** — Which sub-cycle phases and output transfer curves apply to separate and tied sound pins?

**Why it matters** — PCM via AUDV depends on the integration window and gain at high volume.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Stella \[21] uses two unequal windows and a nonlinear sum. Gopher2600 \[22] quantises sampling to CPU steps and attenuates output. MAME \[22] uses linear addition (single-source each, medium).

**How it could be settled** — Sweep a DAC step across both phases, then hold all 256 pairs of levels. Capture pins and mixed output before filtering on discrete and integrated boards with known loads.

**Current implementation choice** — Use §10’s per-CC integration and mono transfer. Keep stereo diagnostics separate from the machine mix.
