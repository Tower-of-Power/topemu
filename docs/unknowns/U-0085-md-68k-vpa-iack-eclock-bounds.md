---
system: md
component: "MC68000 E-clock / IACK"
question: "Does an autovectored /VPA IACK take 9–18 CPU clocks or 10–19?"
impact: high
impact_note: "H-int and V-int raster handlers are timed from this cycle"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0085 — Autovectored /VPA IACK length: 9–18 or 10–19 CPU clocks

- System: `md`
- Component: MC68000 E-clock / IACK
- Impact: **high** — H-int and V-int raster handlers are timed from this cycle
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a real Mega Drive (discrete MC68000 and integrated FC1004/FJ3002) and on the Mega CD sub-CPU, does an autovectored `/VPA` interrupt-acknowledge cycle take 9–18 CPU clocks or 10–19 CPU clocks? The cold-reset E-clock phase that picks a point inside that range is [U-0059](U-0059-all-same-edge-grants-reset-phase.md).

## Why it matters

Mid-line CRAM writes and Overdrive 2-class effects synchronise to the H-int edge. A one-clock shift of the acknowledge moves every handler that samples the HV counter. ares ignores the phase and uses a fixed 14.

## What the references say

- **crates/top-m68000/src/lib.rs §9 item 1** — FX68K (`fx68k@0602ee4:fx68k.sv:468-504,2314-2341`) and BlastEm (`blastem@930f80483cee:genesis.c:994-1001`, citing Genesis measurements) give **9–18** CPU clocks (49–58 clocks of interrupt latency). Motorola MC68000UM Appendix B figures B-4/B-5 draw **10–19** (50–59). ares (`ares@f14ca4059:ares/component/processor/m68000/m68000.cpp:63-66`) uses a fixed 14. Confidence: `single-source` for each endpoint; the silicon choice is `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md, errata item 1** — FX68K `fx68k.sv:475-504,2299-2340` confirms a modulo-10 E phase and phase-gated VMA. "The exact 9–18 versus 10–19 clock endpoints and BlastEm's measurement provenance remain open." No console was used in that review.
- **crates/top-m68000/src/lib.rs §1.1** — the E clock is `CLK/10`, low for 6 clocks and high for 4 (`official`, UM). That duty cycle does not by itself pick the 9–18 or 10–19 window.

## How it could be settled

Self-measuring cartridge ROM: sweep the instruction length into a known H-int edge and read the VDP HV counter inside the ISR, storing the observed latency in save RAM. Repeat on one discrete MD1, one ASIC board, and (backup RAM) the Mega CD sub-CPU. The same ROM's warm-reset pass is the U-0059 phase measurement.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-m68000/src/lib.rs` §9 item 1): model the modulo-10 E-clock counter and use **9–18** CPU clocks, following the FX68K RTL reading. Phase alignment against a real board stays open.
