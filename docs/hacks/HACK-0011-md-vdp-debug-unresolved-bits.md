<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0011 — Omit unresolved VDP debug-register-0 effects

- Status: active, default `true`.
- Owner: MD VDP maintainers; removal tracked by reference 364 and U-0003.
- Component: `top-vdp`; `HackId::DebugUnresolved`.
- Affects: selector-0 writes in Mode 5 / 64 KiB on the current early-MD profile;
  general mechanism, no title-name or hash conditional. reference 364 debug candidate:
  SHA-1 `ec69c4bfbaf3325d9bbdaac0e5da7d470c31bdb2` (selector 0, word `$3B3B`, Z80 writer PC `$3B04`).
- Symptom without the hack: a register-0 write setting any bit in `$803F`
  stops with U-0003. This includes bits 0/2/4/15.
- What the hack does: retain raw register 0; omit the effects of `$803F` while
  modelling documented bits `$7FC0`. Activate visibly only if unresolved bits
  are set. Keep HACK-0009 independent. This does not substitute for PSG override
  integration, confer extra VRAM slots, or model nonzero debug selectors.
- Hypothesis: omitting these effects is sufficient to continue the affected
  software's normal path. **Unverified compatibility hypothesis**, not a claim
  that silicon ignores the mask. Bits 1,3,5 have reported boot/DMA/address hazards;
  the omission can give incorrect results when software depends on those hazards.
  No broad safe no-op mask was found in the references.
- Strict mode / disabled switch: stop at the first affected operation before
  advancing it; report HACK-0011/U-0003, selector, raw word and writer PC.
- Visibility / reproducibility: the video-hypothesis bitset records activation
  in UI/MCP, save states, movies and netplay, per `docs/process/HACKS.md`.
  No randomness or host timing is introduced to imitate electrical instability.
- Scope limits: no Mode 4, 128 KiB, other revision profile, or nonzero selector
  fallback is specified. Do not mask those requests into register 0.
- Evidence that would settle it: run synthetic
  bit sweeps including boot, DMA, addressing and port interactions on identified
  dies. Replace each omitted effect with a cited model; remove the hack when
  the mask is fully resolved. Raster-only tests cannot prove the bits harmless.
- References: [Kabuto v1.5, Debug register bits / write glitches](https://plutiedev.com/mirror/kabuto-hardware-notes),
  [Plutiedev debug port](https://plutiedev.com/vdp-debug), and
  [U-0003](../unknowns/U-0003-md-vdp-debug-register-per-revision.md).
  Confidence of this fallback: `unknown`.
- prior discussion (`tech-debt:hack`).
