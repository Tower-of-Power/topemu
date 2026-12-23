---
system: 32x
component: "32X PWM audio"
question: "What are the exact 32X PWM timing semantics: FIFO service timing, timer-interval derivation per region, DREQ1 rate, and output for over-cycle (out-..."
impact: high
impact_note: "PWM streaming is the 32X homebrew audio path"
---
# U-0054 — 32X PWM exact timing: FIFO, timer interval, over-cycle widths

- System: `32x`
- Component: 32X PWM audio
- Impact: **high** — PWM streaming is the 32X homebrew audio path
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the exact 32X PWM timing semantics: FIFO service timing, timer-interval derivation per region, DREQ1 rate, and output for over-cycle (out-of-range) pulse widths?

## Why it matters

PWM is how 32X homebrew streams audio. MAME and ares already disagree audibly (over-cycle widths play in one bench and collapse to silence in the other, with no physical waveform measured), sample events go missing or noisy across cores, and NTSC/PAL hardware behaviour itself was reported to differ (working PWM on NTSC, silent on PAL for one title).

## What the references say

- **docs/research/docs-census.md, §12 (32X row)** — PWM exact timing `partial` (manual/bulletins register-level, 32XDK wiki).
- **docs/research/known-bugs.md, rows 32X-027 to 32X-034 and 32X-052** — over-cycle disagreement (`single-source`, desk benches), BC Racers sample loss with two different fixed causes, Primal Rage manual-cited fix, NTSC-works/PAL-silent report (`hw-measured` for 32X-030), PWM DMA failure on ares for hardware-working code.
- **docs/research/test-rom-census.md, §6 gap 2** — no PWM register/FIFO/clock torture ROM exists (`unknown`). Mars Check covers some of this coarsely and is unredistributable.

## How it could be settled

Self-measuring PWM ROM (E1.7): sweep FIFO write rates, timer intervals and pulse widths (including over-cycle), timestamp FIFO-full/DREQ behaviour via FRT, store the accept/clip/silence boundaries in save RAM; keep the console audio capture as the waveform golden. Run NTSC and PAL. Document input: official PWM Driver 1.06 documentation (docs-census §3.11).

## Current implementation choice


Step 4h's serial board uses S-clock-aligned period boundaries. Enabling or
rewriting the cycle starts a full period from the preceding S-clock edge.
A running TM rewrite retains the elapsed count. A timer event with RTP set
pulses both channel-1 inputs on the next S clock for one clock. Overlapping
requests coalesce while a pulse is in progress. The receiver's own CHCR
selects the qualifying edge. Over-period counts saturate at the period.
The development audio projection integrates rectangular pulses and mixes
them on the existing PCM grid with a provisional gain of ±8192 per enabled
pin (U-0007). Strict inspection reports the timing and gain assumptions.

Two same-edge cases are project choices and are reported to strict
inspection: a push on a period edge lands after that edge's pop (so it never
evicts the sample being consumed), and an MD push and an SH-2 push into the
same FIFO on one edge apply in the board's lane order. A status read on a
period edge returns the occupancy from before the pop. The divider after a
stop and restart is zero; this is provisional and deliberately not pinned
by a test.

## Output reconstruction baseline (2026-12-09)

The [PWM output contract](../../crates/top-audio/src/pwm.rs) now adopts the owner-selected
ares baseline for reconstruction: signed raw 12-bit W divided by the period,
DC removal, amplitude clipping and cubic resampling. This supersedes the
rectangular-pin audio projection described above as the implementation target;
this docs-only change does not claim the existing code already implements it.
The manual W−1 mapping and above-period physical comparator remain distinct
from that audio abstraction. Warm reset is another silicon-confirmation target:
ares clears its active samples and queued entries but its FIFO fallback value
is not explicitly cleared, so an empty read can restore a pre-reset value.
Measure cold versus warm reset after a nonzero sample (single-source: ares
revision and paths in the linked contract). None of these hardware questions
blocks implementing the selected reference output model.
