<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0011 — Omit unresolved VDP debug-register-0 effects

- Status: active, default `true`.
- Owner: MD VDP maintainers; removal tracked by #2258 and U-0003.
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
- Provisional part in code: `HackId::DebugUnresolved` in `crates/top-core/src/md/chips.rs`, mask `$803F`; the boundary is described in `crates/top-vdp/src/ports.rs`.
- Issue: #2258 (open: needs the hardware measurement below)

## Test design

Goal: a cited model, or a measured "no effect", for each bit of the mask
`$803F` of debug register 0 (bits 0 to 5 and bit 15) in Mode 5 with 64 KiB of
VRAM. A raster picture alone cannot show that a bit is harmless, so every step
reads state back.

Equipment: consoles with identified VDP dies (marking and board revision
noted; at least one of each family the profiles name), a flash cartridge with
battery RAM, video and audio capture. A logic analyser on the VRAM bus is
optional.

The program is original and synthetic; the repository stores only its hash
and the observations.

Baseline, run once with the register clear:

- a scene in which plane A, plane B, the window and the sprites each use
  their own colours;
- VRAM, CRAM and VSRAM checksums after a 68000 transfer, a DMA fill, a DMA
  copy and a 68000-to-VRAM DMA;
- the number of data-port writes accepted per line (the slot count), in
  active display and in blanking;
- HV counter and status register samples at fixed points of a frame;
- the address reached after a known sequence of control-port and data-port
  accesses, found by writing a marker and searching VRAM for it;
- fixed, unequal PSG attenuations, recorded as audio.

For each bit alone, then for each pair of mask bits, then for each mask bit
with each value of the documented field `$7FC0`:

1. Set the bit in vertical blanking. Repeat the whole baseline. Record every
   difference.
2. Clear the bit. Repeat the baseline. A difference that remains is state the
   bit corrupted, not an effect that lasts while the bit is set.
3. Set the bit in active display at eight horizontal positions and capture
   the frame.
4. Repeat the write with different values on the bus just before it, to find
   effects that depend on bus residue.

Bits 1, 3 and 5 have reported boot, DMA and address hazards, so a step can
hang the console. Before every write the program stores a step number in
battery RAM. After a reset it reads the number, logs "hang at step N" and goes
on with the next step. Run the three bits after a cold boot and after a soft
reset: whether the register survives reset is part of the answer.

Three runs per console. A result that differs between runs on one console is
recorded as electrical and is not modelled.

Result: one table row per bit and die. A bit with a stable effect gets a
cited rule in `crates/top-vdp/src/ports.rs`. A bit with no difference in any
step on every die tested gets the rule "no effect (measured on …)". Each
leaves the mask. HACK-0011 is removed when the mask is empty, and the strict
stop with it.

No such run has been made.
