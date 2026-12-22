---
system: md
component: "MD VDP video DAC"
question: "Fine-resolution bench cross-check, per-channel R/G/B, board-load dependence and per-revision provenance for the VDP DAC levels? (`TmEE` 17-tap table, coarsely cross-checked, and projection policy added to `crates/top-vdp/src/lib.rs` 2026-12-04, unblocking Q46 / M-F1.)"
impact: medium
impact_note: "cited table unblocks M-F1; fine-resolution, per-channel, per-load and per-revision bounds stay open"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0106 — Video DAC output levels and shadow/highlight analog gain

- System: `md`
- Component: MD VDP video DAC
- Status: **partially settled (2026-12-04)** — a cited `hw-measured` 17-tap DAC level table (`TmEE`, with a coarse independent 0.1 V cross-check) for normal, shadow, highlight and Mode 4 is now in `crates/top-vdp/src/ports/render.rs` (§Video DAC output levels), clearing the M-F1 / frontend Q46 blocker. Still open: a fine-resolution independent bench check with full board and probe provenance, blue-channel and per-channel verification, and the curve's dependence on board load.
- Impact: **medium** — the digital operator and a cited, coarsely cross-checked DAC table are specified; fine-resolution, per-channel, per-load and per-revision bounds are not.
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the exact analog output voltages of the MD VDP RGB DAC across all 8 normal levels, all 8 shadow levels, and all 8 highlight levels per channel — and do they match a single shared curve across R, G and B and across console / die revisions?

The digital shadow/highlight decision (`0x3E` / `0x3F` / low-nibble 14 / priority) is already specified (`hw-measured`). The 2026-12-04 pass established from a directly retrieved hardware measurement (`TmEE`) that shadow and highlight are not a separate analog gain or `>> 1` shift, but taps on the same 17-tap on-die DAC ladder as normal and Mode 4 colours. What remains open is a bench confirmation with full provenance (board VA, die markings, probe node, load impedance, per-channel R/G/B sweep). It would resolve the ±1–3/255 differences against the coarse 0.0–4.7 V table (largest at Mode 5 index 6) and test Plutiedev's per-component / per-revision caveat. It would also measure how much the curve depends on board load: the unloaded VDP output is reported roughly linear, and the compression appears only under the divider load.

## Why it matters

A renderer that shifts the colour right by one or ships a linear ramp does not match the hardware's non-linear S-curve DAC (steep at the ends, compressed through the middle). Frontend Q46 kept `placeholder/1` black until `crates/top-vdp/src/lib.rs` carried a cited colour table and projection policy. Per-die shadow/highlight *enable* and integrated-ASIC behavioural differences are [U-0004](U-0004-md-integrated-asic-revision-differences.md); relative 32X/MD analogue switch transfer is [U-0334](U-0334-x32-mux-colour-levels.md).

## What the references say

### Directly retrieved hardware sources (2026-12-04)

- **Tiido Priimägi (`TmEE`) — SpritesMind `https://gendev.spritesmind.net/forum/viewtopic.php?t=2188` (`p27350` 2015-10-20, `p27361` 2015-10-21) and `t=2189` (`p27367` 2015-10-22; `p37497`–`p37498` 2022); consolidated 17-tap table in NESdev `https://forums.nesdev.org/viewtopic.php?p=233530` (`t=18403`, 2019-02-03)** — all directly retrieved 2026-12-04 (SpritesMind by the reviewer; the first pass had a 403).
  - *What was measured:* all 17 taps of the MD VDP RGB DAC (15 Mode 5 levels covering normal, shadow and highlight, plus 2 dedicated Mode 4/SMS levels).
  - *Console / die revision:* MD1, "a variety of MD2 ASICs" and the ASIC shared by MD2 and Genesis 3 "seemed to have identical output, and all color channels have same levels too" (`p27350`). One combined table, no per-VA or per-die breakdown.
  - *Method:* voltage at the board RGB voltage-divider output before the video encoder (`0`–`951 mV`; Mode 4 run `952 mV` peak, `p27367`). It is referenced to the lowest output level, not ground. The output "was noisy, and I took the center point of the noise". Values were "fit between lowest and highest values measured". Earlier readings at the VDP pins differed by ±1 8-bit level (`p27361`). Read the millivolt digits as noise-centred readings, not 1 mV accuracy. Test ROMs: full ramp, plus the 8 levels in normal, shadow and highlight (`p27361`). The instrument model and termination load are not named.
  - *Numbers (Mode 5 shared 15-tap ladder `L[0..=14]`, with Normal = `L[2c]`, Shadow = `L[c]`, Highlight = `L[c+7]`):*
    - Full 15-tap mV: `0, 108, 192, 261, 324, 378, 432, 483, 537, 588, 642, 699, 768, 849, 951` mV (plus Mode 4 taps `368 mV` → `99` and `604 mV` → `162`).
    - Published 8-bit (`round(reported_ratio × 255)`):
      - Normal: `0, 52, 87, 116, 144, 172, 206, 255`
      - Shadow: `0, 29, 52, 70, 87, 101, 116, 130`
      - Highlight: `130, 144, 158, 172, 187, 206, 228, 255`
      - Arithmetic note: at Mode 5 index 2 (`192 mV`), `192 / 951 = 0.20189…`; `TmEE` printed ratio `0.202` → `52`, whereas direct `round(192 × 255 / 951) = 51`. All other Mode 5 entries match direct integer rounding. The spec carries 52, the published value; see `crates/top-vdp/src/lib.rs`, *Tap 2 carries 52, not 51*.
  - *Load dependence (`t=2189`, 2022):* Eke notes "the RGB levels coming from VDP pins are linear when disconnected from the board then gives the known 'compressed' levels only when connected to voltage dividers and video encoder". `TmEE` replies: "MD VDP RGB DAC output is roughly linear when unloaded indeed, but it is quite high impedance and the loading from the divider will cause nonlinearities that all models follow." In the same exchange he is unsure of one 2015 SMS-side probe point ("I think I made a typo and meant to write CXA output instead"). That concerns the Master System measurements, not the MD table.
  - *Confidence:* `hw-measured`.
- **Plutiedev — `https://plutiedev.com/vdp-color-ramp`** — directly retrieved 2026-12-04. Not an independent measurement: the page names no source but carries `TmEE`'s exact 15-level Mode 5 8-bit ramp (`0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255`) and Mode 4 ramp (`0, 99, 162, 255`), noting 0 V to 1 V hardware scaling. Adds an explicit warning under `#mode-4`: *"Turns out that ramps can be slightly different per component, and again this differs per VDP revision, so consider this information outdated. These ramps are still much more accurate than linear ramps, so they can still be used for reference meanwhile."* No replacement numbers or per-revision tables are published.
- **SEGAChips — `https://github.com/emu-russia/SEGAChips/blob/main/VDP/RGB_DAC.md` (commit `c4b90308`, 2022-07-15), `VDP/RGB.md`, `VDP/Revisions.md`** — directly retrieved 2026-12-04. Documentation pages, not code. `RGB_DAC.md` is two unannotated micrographs (a die overview and a strip with three identical blocks beside five pads). It has no text, pad labels, voltages or resistance values, so reading the pads as AVDD/R/G/B/AVSS is ours. It corroborates three identical per-channel DACs and nothing finer. `RGB.md` is the RGB encoder. Lists YM7101 rev C (MD1 VA0), D, E and FC1001 rev C.

### Independent coarse measurement, other sources, and disagreement (not averaged)

- **SpritesMind `t=519` "Megadrive video timings", page 6 (`https://gendev.spritesmind.net/forum/viewtopic.php?f=22&t=519&start=82`), reposted in `t=2188` `p27358`** — directly retrieved 2026-12-04 by the reviewer (the first pass had a 403 and used search summaries). HardWareMan took DC-coupled oscilloscope records directly at the VDP's R and G pins in an RGB-connected console (`p10040`, 2010-01-07, previous page). Thread order suggests the stimulus was `TmEE`'s S/H test ROM (`p10034`). Eke read the levels off those records with scope cursors (`p10063`, 2010-01-08). The console model is not stated. The probe is in-circuit, so it is under the divider load; it is not an unloaded pin.
  - Raw voltages: `0.0, 0.5, 0.9, 1.3, 1.6, 1.9, 2.2, 2.4, 2.7, 2.9, 3.2, 3.5, 3.8, 4.2, 4.7` V.
  - Scaled (`round(V / 4.7 × 255)`):
    - Normal: `0, 49, 87, 119, 146, 174, 206, 255`
    - Shadow: `0, 27, 49, 71, 87, 103, 119, 130`
    - Highlight: `130, 146, 157, 174, 190, 206, 228, 255`
  - *Disagreement with `TmEE`:* −3 to +3 on 0–255, with the same 15-level topology and curve shape. Scaling `TmEE`'s ratios to 4.7 V and rounding to 0.1 V reproduces 14 of 15 readings. Index 6 reads 2.2 V where `TmEE` scales to 2.134 V (+0.066 V, +3/255), just outside half a step. Confidence: `hw-measured`, coarse. It is an independent cross-check of the shape and of the values to about ±3/255, and **not** averaged with `TmEE`.
- **archived project notes (`knowledge/platforms/sega-mega-drive.md`, lines 709–735, 849–870)** — inspected 2026-12-04. Holds only `MD_DAC = [0, 52, 87, 116, 144, 172, 206, 255]` for Normal mode from a MAME 0.289 capture (`final-fight-2-genesis`, message 1500, curator response 4676), with an explicit curator note that physical-hardware universality was not established, and no shadow/highlight entries.
- **Inspected sources with no VDP DAC voltage tables:** official Sega manuals archived in archived project notes (`Genesis Technical Overview 1.00`, `Genesis Software Manual`, 1991 Japanese manual, MD1/MD2 PAL/NTSC service manuals — confirm CRAM packing, `S/TEN`, priority rules, and external video encoders `CXA1145`/`CXA1645`/`MB3514`/`KA2195D` only); Kabuto's hardware notes (`https://plutiedev.com/mirror/kabuto-hardware-notes` — YM2612 audio DAC and VDP S/H digital operator only); RasterScroll (`https://rasterscroll.com/mdgraphics/vdp-inner-workings/`); GameTechWiki (`Sega_Mega_Drive/Genesis`); Exodus TechDocs (`techdocs.exodusemulator.com/Console/SegaMegaDrive/`); ASSEMblergames `t=41397` (reprints `TmEE`'s 8-bit arrays only). Console5 `315-5313` (HTTP 403) and Sega-16 `showthread.php?31789` (HTTP 404) could not be fetched.
- **`crates/top-vdp/src/ports/render.rs` (§Video DAC output levels)** — now carries `TmEE`'s 17-tap table (`hw-measured`, coarsely cross-checked), the linear-normalized-voltage-to-8-bit-sRGB projection policy (a project decision), and the `SpritesMind-4.7V` comparison.
- **docs/research/reviews/spec-vdp-review-muse.md** — confirmed the digital operator decisions (`0x3F`, `0x3E`, low-nibble-14 forces normal, high-priority sprite never shadowed), which remain `hw-measured`.

## How it could be settled

To close the remaining cross-check and provenance gap:

1. **Bench capture on identified hardware (batched with [U-0334](U-0334-x32-mux-colour-levels.md) and [U-0004](U-0004-md-integrated-asic-revision-differences.md)):** oscilloscope or precision capture on at least one discrete MD1 (`YM7101` / `315-5313`, recording exact VA board and die rev) and one later integrated ASIC (`FC1004` / `FF1004`, plus `TC6158AF`, `FJ3002`, `FQ8007` when available). Sweep all 8 CRAM levels × 3 gains (normal, shadow, highlight) plus Mode 4 on **R, G and B separately**, recording exact probe point (raw VDP pin, post-divider pre-encoder input, and 75 Ω terminated encoder output) and encoder IC. Save RAM cannot see the voltage; do not schedule a cartridge ROM alone as the instrument.
2. **Load dependence:** on the same boards, measure the levels unloaded (VDP pins lifted from the divider) and loaded, to bound how much a different divider, encoder or RGB mod bends the curve.
3. **Archive** SpritesMind `t=2188`, `t=2189` and `t=519` page 5–6 in the archived project notes `references/`. They answered a direct fetch on 2026-12-04, but the forum has returned 403 before.

## Current implementation choice

`top-vdp` (prior discussion): the canonical `PixelCode` carries the unmodified CRAM word (`0x0EEE` mask, bits 0–11) beside the gain symbol (bits 16–17: `0` normal, `1` shadow, `2` highlight) and blank flag (bit 18). No voltage or `>> 1` is applied in the core; the `DacProfile` in `top-session` owns the numbers (ADR-0005 §3.2).

`top-session` defaults to `measured/1`, using the cited `TmEE` Mode 5 table and projection policy in the VDP spec (`crates/top-vdp/src/ports/render.rs`), with blanking mapped to level 0. `placeholder/1` remains selectable for all-black output. The Mode 4 levels await a `PixelCode` marking that lets the resolver distinguish Mode 4 from Mode 5. `VID2` and `AUD1` are independent of the DAC profile.
