---
system: md
component: "Controller peripherals"
question: "What are the real-hardware timing tolerances of the 6-button TH protocol, Sega Tap / EA 4-Way Play multitaps, and the Sega Mouse serial protocol?"
impact: high
impact_note: homebrew input code breaks emulators here
---
# U-0013 — Peripheral protocol timing tolerances (pads, multitaps, mouse)

- System: `md`
- Component: Controller peripherals
- Impact: **high** — homebrew input code breaks emulators here
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the real-hardware timing tolerances of the 6-button TH protocol, Sega Tap / EA 4-Way Play multitaps, and the Sega Mouse serial protocol?

## Why it matters

Fast TH toggling, multitap polling and mouse serial reads are classic homebrew emulator-breakers (docs-census §4: 'the timing of the protocol on the TH line is exactly the kind of thing homebrew breaks emulators on'). 240p Test Suite covers function, not timing torture.

## What the references say

- **docs/research/docs-census.md, §12** — `partial`; timing tolerances `unknown`. Official product specs for the 6-button pad, stick, mouse and Sega Tap are listed in §4.13-§4.17 but were not yet archived.
- **docs/research/test-rom-census.md, §2.4 and §6 gap 5** — no timing-torture ROM exists; Eke's Mega Mouse delay test only prints measured delays on hardware (`hw-measured` intent, no packaged expected values).
- **docs/research/known-bugs.md, controller rows (MD-092 to MD-096, MD-117, MD-129 class)** — pad-type and TH-handling failures across cores (`single-source`); the hardware tolerances behind them are not established.
- **../../crates/top-io/src/lib.rs and docs/research/reviews/spec-io-review-opus.md (S43/R43, 2026-11-30)** — Six-button: the three cores (GX, BlastEm, ares) and the coarse PC-timer trace agree that the pad returns ordinary data from the fourth TH rise until timeout. The timeout origin differs:
  - GX re-arms on every rise (27 lines, ~1.72 ms);
  - ares re-arms on every rise (~1.6 ms);
  - BlastEm re-arms on every TH edge (56,000 MCLK, ~1.04 ms);
  - the PC-timer report measures 1.6 ms of reliable data and a 1.8 ms re-entry block from the **first** rise;
  - MacDonald gives about 8192 CPU clocks (~1.07 ms) with no origin.

  A TH rise from releasing an output-low TH to input is not counted by GX and is counted by BlastEm after a 210-MCLK slow rise. Mouse: Eke's 2017 hardware report shows the first acknowledgment after the `$60` idle state is much slower than later ones (18–19 polling reads against 0–3, with the loop's cycle cost unpublished), and that toggling TR with TH low without a `$60` re-initialisation leaves TL high. BlastEm's eight fixed delays (96–132 CPU clocks) do not reproduce that shape (`hw-measured` for the read-count ranking, `single-source` per emulator).

## How it could be settled

Self-measuring ROM (E1.7): sweep TH toggle periods and multitap/mouse poll phases with a microcontroller-driven input injector (or a second MD as injector), log the accept/reject boundary into save RAM. Document route: archive the five peripheral product specs (docs-census §4.13-§4.17) first to bound the sweep.

## Current implementation choice

`crates/top-io` (prior discussion, reviewed in R3f). No hack is registered; every value below is a `Config` profile parameter, not a constant.

- Six-button pad: count of TH rises saturating at 4, ID/extra/trailer at 2-low/3-high/3-low. All MD compositions select `TimeoutOrigin::FirstRise` and a single 1.8 ms re-entry deadline rounded down to regional MD ticks, following PADPC (`hw-measured`, coarse). Continuous polling cannot extend the deadline. The I/O component also supports `EveryRise` (ares/GX) and `EveryEdge` (BlastEm). Mux settle `PadTiming::mux`. A low TH released to input reaches the pad after `PadTiming::released_th` (BlastEm-style). With `count_released_th` clear, the released line settles high without advancing the phase or restarting the timeout (GX variant). The MD board counts the delayed rise. Mode held at power-on selects three-button mode, kept across timeouts. [MD I/O timeout](../../crates/top-io/src/pad.rs)
- Mouse: signed low-byte payload, overflow above magnitude 255, axes sampled at the flags acknowledgment and consumed at TH-high termination (an abort before the flags step keeps the motion). Acknowledgment delays are `Config::mouse_ack`; `MOUSE_ACK_BLASTEM` is the only profile and is `single-source`. The MD composition selects this elapsed-tick profile. The higher-confidence hardware report gives polling counts without the loop cost, so it cannot supply the eight absolute delays. The choice is provisional and is known not to reproduce the measured shape: hardware's first acknowledgment is far slower than the rest, while this profile's eight delays are of similar length. It stays until an E1.7 capture gives absolute delays. Power-on/readiness busy time is `Config::nibble_ready`.
- Team Player: start, per-nibble acknowledgment and end delays are `Config::tap_start`, `tap_ack`, `tap_end`. A six-button pad held in Mode at power-on reports type 0.
- EA 4-Way Play: shared Port 1 TH to all sockets, selection only with Port 2 Control `$7F` and the documented selector bytes, `$7C` returns `$3C`, every other selector floats (reads `$3F`). Selection is immediate.
