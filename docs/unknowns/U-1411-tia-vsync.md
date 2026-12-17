# U-1411 — TIA frame boundary

**Question** — How short a VSYNC pulse locks a receiver at each horizontal phase?

**Why it matters** — A misplaced frame cut changes movie input boundaries and audio segmentation.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Atari \[2] recommends at least two lines (official). Stella \[12] counts wraps, Gopher2600 \[13] counts HSYNC endings and MAME \[5] acts on rise (single-source each, medium).

**How it could be settled** — Sweep assertion and release across line wrap and HSYNC for pulses of one to three lines. Record vertical retrace on named CRTs and capture devices, including missing and held sync.

**Current implementation choice** — Cut at fall after two wraps. Use the §3 acquisition timeout. A separate 675-wrap ceiling is proposed for ADR #366.
