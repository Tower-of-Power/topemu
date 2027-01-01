---
system: a2600
component: "TIA palette calibration"
question: "Which measured transfer functions represent NTSC, PAL and SECAM at documented calibration settings?"
impact: low
impact_note: "calibration changes the displayed colours for the same TIA codes"
---
# U-1417 — TIA palette calibration

**Question** — Which measured transfer functions represent NTSC, PAL and SECAM at documented calibration settings?

**Why it matters** — Palette differences can mask correct timing or make adjacent codes indistinguishable.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Stella and Gopher2600 share palette ancestry \[23]. MAME synthesises colours \[23]. O’Neil’s PAL RF ramp \[16] supplies one capture (high for image samples, low for generalisation). Calibration choices vary \[24].

**How it could be settled** — Record a full ramp and colour bars on each system with part number, warm-up, phase adjustment, termination, decoder, gamma and SECAM line parity. Archive raw phase and luma readings.

**Current implementation choice** — Generate presentation colours with the §11 synthesis recipe. Its NTSC and PAL numbers are fitted to the colours that Stella shows by default \[32], because players know them. The 7800 keeps its own end points for MARIA ([U-1818](U-1818-maria-palette-calibration.md)). They are not a measurement of a console. Keep the standard palette fingerprints for compatibility checks only.
