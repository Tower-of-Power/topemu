<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0023 — Neo Geo CD atomic DMA and provisional bus cost

- Status: active. Registry default is enabled on all four Neo Geo CD boards.
- Affects: All four Neo Geo CD boards when guest firmware or software starts a supported, nonempty DMA.
- Component: `top-core::ngcd` LC8953/LC98000 DMA and 68000 bus.
- Symptom with the hypothesis disabled: strict hardware execution stops at
  the first valid DMA start before committing the strobe.
- Model: commit all stores in iteration order, perform decoder end when
  armed and selected, and clear board busy. Revision 1 holds the 68000 bus
  for four CPU clocks per modeled access after the start cycle. Each
  decoder word costs two source byte accesses. Other devices keep their
  deadlines. Save the release deadline and installed revision.
- Hypothesis: the atomic commit and four-clock costs approximate visibility
  and contention at the board interface. Setup, waits, per-word visibility
  and interrupt routing need board measurements.
- Reporting: the core exposes the configured and fired IDs and emits
  `HardwareHypothesis` at each charged start. The cost revision and enable
  flag are part of machine identity, for the later host, movie and peer
  integrations. `ngcd_boot_strict` disables the hypothesis.
- Evidence that would settle it: capture bus ownership, destination
  strobes and IPL on both controller families during one-word and sector
  transfers, with each destination width and a coincident VBlank.
- References: [ADR-0016](../adr/0016-neo-geo-cd-family.md#provisional-dma-bus-time),
  [system §5](../specs/ngcd/system.md#5-upload-and-dma),
  [U-0709](../unknowns/U-0709-ngcd-dma-bus-timing.md).
- prior discussion.

The Geolith DMA length-limit toggle and its BIOS bookkeeping rewrite are
excluded compatibility workarounds (U-0710). The unconditional blank-vector
copy suppression is also excluded (U-0708). This ID covers the atomic timing
hypothesis only. The ordinary decoder byte-count bound is part of the transfer
model.
