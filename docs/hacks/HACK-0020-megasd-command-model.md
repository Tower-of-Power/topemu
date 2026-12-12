<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0020 — MegaSD MD+ interim command/reset model

- Status: active
- Affects: explicitly selected MegaSD MD+ cartridge profile, no title matching
- Component: top-cart
- prior discussion (`tech-debt:hack`)
- Symptom without the hack: reset values and command completion edges cannot
  be derived from the available evidence. Construction refuses the profile.
- What the hack does: every command completes after **384 emulated MD master
  cycles (1,152 MD reference ticks)**, including unsupported requests. This
  short, nonzero interval allows polling and open/send/close drivers without
  claiming an ARM speed. `COMMAND_MASTER_CYCLES` is the single latency constant.
  Busy reads as `$0100`, ready as `$0000`; previous results stay visible until
  completion. Parameters are captured on submission. Busy writes are ignored
  and counted. Unsupported/firmware-unavailable commands set a sticky opcode
  diagnostic bit and preserve shared area and playback intent. Unsupported
  `$1C`–`$1F` return **0**, their documented error result, so a preceding status
  response of 1 cannot masquerade as success. Other unsupported opcodes retain
  the stale response because their response behavior is unspecified.
  Invalid track/range requests preserve intent and increment a separate counter.
- Reset policy: overlay closed (also documented by D p.2), command/response,
  shared buffer, pending edge, selection, loop/fade and diagnostics zero;
  playback stopped; volume **255** (neutral full-scale intent, not the manual's
  separate 80% mixer option). Firmware is explicit, default **1.04 R00**;
  serial is all zero, avoiding an unverified byte-order claim. Key-port reads
  float. Byte key writes close the overlay. Console reset repeats this policy.
- Additional unresolved field policy: shared u32 parameters use big endian,
  natural to the 68000 but unverified. `$1B` uses a half-open range and does not
  infer CUE overrides. CUE directives are inactive for 1.03. Play requests
  replace selection; resume changes paused to playing only. A nonzero fade
  records its duration/target and leaves playing true; PCM progression and
  fade completion belong to P3. The fade destination is implicitly zero;
  no always-zero target field is serialized. Immediate pause preserves selection
  and volume.
  - `$14` resume cancels an in-progress fade, including when already playing.
  - `$15` volume cancels an in-progress fade and applies the requested volume.
  These two cancellation rules are provisional, not verified firmware behavior.
- Hypothesis: the ARM accepts a parameter snapshot then publishes a result
  after finite processing; there is no evidence for the chosen duration.
- Disable-able: `Config::command_model = false` refuses construction before
  applying any reset hypothesis. `State::active_hack()` and the saved diagnostic
  status expose activation, including at reset. No silent instantaneous mode.
- Evidence that would settle it: run `testroms/megasd` on named 1.03/1.04
  cartridges; trace reset, busy/read/write edges, undefined opcodes, serial
  bytes and invalid requests. Extend it for range endpoints and fade edges.
- References: `docs/specs/md/megasd-mdplus.md`, U-0531 and U-0532. These choices
  are implementation policy with confidence `unknown`, not hardware facts.

## P3 PCM and mixer hypotheses (U-0532)

These policies remain confidence `unknown`; no hardware result is asserted.
The same `MegaSdCommandModel` gate controls them; disabling it refuses the
profile rather than silently selecting another audio model.

- Clock: integer rational 44,100 stereo sample pairs/second against exact MD
  reference rates 161,079,525 NTSC / 159,610,272 PAL ticks/second. 588 pairs per
  sector. This is a deterministic implementation of the documented input rate,
  not evidence of the cartridge DAC rate.
- Onset: **0 additional ticks** after command completion, structurally enforced by
  `Cursor::seek` in `crates/top-cart/src/megasd.rs`, with no tuning knob. A future
  measurement of nonzero onset requires changing that function and the pending
  onset/output model.
  New play commands restart at the selection's first pair, phase zero. The first
  pair is audible at completion; pair N changes at ceil(N × tick_rate / 44,100).
- Loops: **0 sample gap**, structurally enforced by the end-to-loop wrap in
  `State::advance_pcm` in `crates/top-cart/src/megasd.rs`, with no tuning knob.
  A future measurement of a gap requires changing that wrap and its output model.
  End/range boundaries are half-open.
  The loop-sector first pair replaces the pair after the last program pair.
  Rational phase is retained across loops; CUE overrides only track commands.
  Ranges outside the prepared resident extent are refused with an invalid-request
  diagnostic while PCM is enabled; no missing sectors are invented.
- Volume: **linear amplitude register / 255** (`VOLUME_FULL_SCALE`), with signed
  division truncated toward zero. It never changes native FM/PSG state.
- Fade: **linear amplitude to zero** in exactly N/75 seconds, using rational
  tick arithmetic. Command processing completes before the fade. At the first
  tick at/after that duration, pause and retain the PCM cursor and fraction.
  Keep the volume register; resume restores its full gain. Immediate pause also
  preserves cursor/fraction. Resume/volume cancel a running fade as stated above.
  A one-shot reaching its end during a fade becomes ended and cancels the fade.
- Mixer: **80/100 linear amplitude** (`top_audio::MEGASD_GAIN_PERCENT`) relative
  to a signed-16-bit full-scale expansion input, added to existing FM/PSG before
  the mixer's single saturation. This explicitly interprets the manual's 80%
  menu default, not a measured analog ratio or a `$15` reset value.
- Projection: the same **nearest-previous-sample** projection as Mode 1 CD-DA
  (zero-order hold) onto the existing 48 kHz mix grid. A shared band-limited
  44.1→48 kHz expansion resampler is tracked in
  reference 589.
  No interpolation/filter delay is invented. Output buffering and
  discarded fast-forward PCM never drive cursor/status timing.

CART v4 appends the rational cursor. v3 contains no elapsed PCM position:
its migration starts the saved selection at its first pair, phase zero, retaining
pause/volume/loop intent. A prepared PCM attachment starts this migrated cursor
at the load cut; no past audio is fabricated. A v3 save with a fade in progress
restarts the full requested fade duration at the load cut (`enable_megasd_pcm`
in `crates/top-cart/src/lib.rs`); elapsed fade progress is unavailable. A P3 PCM
save requires a matching resident attachment before loading. v2 still migrates
with MD+ absent.
