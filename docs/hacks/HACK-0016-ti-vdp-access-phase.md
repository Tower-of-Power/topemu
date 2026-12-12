<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0016 — Discrete TI VDP access and status phase

- Status: active, default `true`.
- Owner: TI VDP maintainers. Removal is tracked by reference 542.
- Affects: standalone discrete 9918A, 9928A and 9929A video, with no title filter.
- Component: `top-vdp`, `HackId::TiVdpAccessPhase`.
- Symptom without the hack: strict execution stops before the first transfer
  request, active sprite evaluation or frame assertion requiring an unknown phase.
- What the hack does: schedule the transfer from its CPU strobe at the end of
  TI's mode-specific budget, rounded up to emulated ticks. Use the fast
  transfer budget while display is off or within the documented 4.3 ms
  interval from the frame flag. Use the display mode budget over the rest
  of the raster. Complete each transfer before a simultaneous CPU access. Preserve the old buffer until completion. A
  second request issued before completion replaces the pending request.
  Evaluate sprites at the first graphics dot of the line. Sample coincidence
  at each sprite dot, folding the left offscreen positions into the first
  graphics dot. Assert the frame flag at entry to line 192, before a
  simultaneous status read samples and clears it.
- Hypothesis: the above ordering gives a deterministic profile for conforming
  software. The exact service, evaluation and assertion phases, overspeed
  replacement and tie outcomes are provisional (`unknown`, U-0525).
- Visibility: the chip emits a timestamped first activation for logging and
  exposes the enabled and fired bitsets for host integrity reports, UI/MCP,
  movies and netplay. It saves the fired bit as part of the TI chunk.
- Evidence that would settle it: sweep the CPU strobes against sync and capture
  VRAM strobes, data and /INT on identified boards. See
  [U-0525](../unknowns/U-0525-sg-vdp-access-phase.md).
- References: [S-SG-VDP](../specs/sg1000/vdp.md#raster-and-access-windows)
  (official transfer bounds), [ADR-0015 Q-17](../adr/0015-sms-gg-family.md#resolutions-q-12-through-q-18)
  (provisional ordering).
- prior discussion (`tech-debt:hack`).

The provisional DRAM access uses R1.D7 at service completion. Unsupported
mixed modes use the 2 µs budget of the blanked-display model. See
[S-SG-VDP implementation conventions](../specs/sg1000/vdp.md#i-sg1b-presentation-and-phase-conventions).
