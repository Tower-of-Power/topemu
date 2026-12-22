<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0016 — Discrete TI VDP access and status phase

- Status: replaced-by-model. See “VRAM access slots”, “CPU requests and
  overspeed accesses” and “Frame flag and status reads” in S-SG-VDP
  (`crates/top-vdp/src/ti.rs`).
- Affects: standalone discrete 9918A, 9928A and 9929A video, with no title filter.
- Component: `top-vdp`, `HackId::TiVdpAccessPhase`. The ID stays reserved.
- Former symptom with the switch disabled: strict execution stopped before the
  first transfer request, active sprite evaluation or frame assertion.
- Former interim model: every transfer completed at the end of TI's
  mode-specific budget, and a request that found another one waiting replaced
  it. A run of Graphics writes 27 or 28 T-states apart lost all bytes but the
  last, although 17 measured MSX1 machines accept that spacing.
- What replaced it: the slot schedule reconstructed from a TI timing diagram,
  with request delays, overspeed results and the lost-flag window measured on
  TMS9918A and TMS9928A parts in MSX machines and published in 2026.
- Evidence still needed: nothing was measured on a Sega board. See
  [U-0525](../unknowns/U-0525-sg-vdp-access-phase.md) for the remaining test.
- Issue: 253 (previous tracker: reference 542).
