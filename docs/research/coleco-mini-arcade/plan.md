<!-- SPDX-License-Identifier: MPL-2.0 -->
# Coleco Mini-Arcade — implementation plan

- Date 2026-12-27. Proposed epic, no issue tree or reserved numbers.
- Inputs are the [hardware inventory](README.md), especially §§1–6 for
  evidence, §7 for integration and [Q1–Q9](README.md#8-open-questions)
  for measurements. Design and test expectations below are **UNVERIFIED**.
- Working slug `colecomini`. Four milestones. Each ticket has dependencies
  and a completion test. The scope of the first compatibility claim is five
  VFD boards, six masks, subject to the evidence actually obtained.

## 1. Decisions

| ID | Choice | Reason |
|---|---|---|
| D1 | Start with Pac-Man A29. Compare A28 separately. | One MCU, two joysticks, a shared grid and input strobe, direct audio and known program identities exercise the whole path. A28 gives a boot regression on the same board. |
| D2 | Use the two proposed [reference rows](README.md#9-proposed-reference-rows) pending approval. | The pinned reference supplies board routing missing from the user guides. Related CMOS or SP documentation has a narrower scope. Treat agreement with that reference as `single-source`. |
| D3 | One home family, one profile per physical board and mask. | A driver resolves a fixed harness and MCU. A hash can identify hardware. A title never selects a shortcut, scripted input or sound replacement. |
| D4 | Count light at the pins and rasterize in the session. | Both MCU families can drive the same shared display model. Host resolution, artwork and colour correction stay out of the canonical comparison. |
| D5 | Reuse the 26.46 GHz `Pcfx` grid, with 1.2 MHz light units, 60 Hz frame steps and 48 kHz audio as proposed in §7. | All current reference divisors are integral. A 264,600-tick cycle can cross a 441,000,000-tick cut. The frame step does not pace the firmware scan. |
| D6 | External, identified program data and optional local geometry. | The machine remains testable without commercial data. Missing art has an explicit diagnostic view. Playability requires a usable layout. |
| D7 | Publish Exact only under [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md). | Implement and test the timed circuit model first. No additional execution profile is justified by a measurement yet. |

## 2. Crate map and shared decisions

The [crate map](README.md#crate-map) assigns the two processors and timed
display to sibling chip crates. `top-colecomini` connects them and
`top-machine-colecomini` owns the kernel composition. The host sees
`top-systems`. Implement hardware specifications in the corresponding
`//!` headers, with numbered behaviour, original prose, confidence, the
individual unknown links and pinned references. Keep board wiring out of
the instruction cores.

Resolve these before relying on a new shared contract.

| Gap | Resolution and owner | Acceptance |
|---|---|---|
| G1. New family and timing | T02 family ADR and T03 grid reuse. Agree on stable names, physical identity, per-board epochs, sample ties, input on power-up and active resource paths. | Existing domain bytes still decode. Wrong family, board, oscillator or fill is rejected before mutation. |
| G2. Segment display | T02 presentation ADR and T07 output. Agree on the light unit, cut ownership and snapshot rows under ADR-0005 and ADR-0063 §§3, 6, 12. | A synthetic timing trace and its logical picture are independently checkable. Existing raster, stereo and auxiliary digests stay byte-identical. |
| G3. Program as content | T02 and T09. Ratify one fixed program image under ADR-0066. No firmware search for a title selected by its mask. | Archive ordering, filename and art are immaterial. Two distinct program payloads cannot silently trade places. |
| G4. Optics | T12 and T17. Reuse software frames and ADR-0074 film. Obtain a presenter decision before adding any outer bezel, backdrop pass or shared vector interface. | No effects on another family, machine identity, canonical light, audio or native captures from toggling a final sheet. |

## 3. Tickets in dependency order

### M1 — processors and VFD renderer

| Ticket | Depends on | Work and completion test |
|---|---|---|
| T01 Evidence and ledger | — | Recheck the reference pin, request baseline approval and update the similarity manifest with the approved rows. Reserve a free ledger range after inspecting concurrent plans. File each distinct Q1–Q9 question with impact, choice, evidence and a resolving test. Leave the generated index alone. |
| T02 Family and segment ADRs | T01 | Take free ADR numbers and obtain independent review and acceptance for G1–G3. Freeze clock ratios, tags, storage order, digest inputs, still-picture handling, presentation boundary and a worked two-grid example. Record the chosen alternative if the light-field proposal changes. |
| T03 Clock definitions | T02 | Define the board periods on the existing grid. Verify the divisors against Q1 and test oscillator alignment, a cycle split by a frame boundary, limits and load with a wrong domain. Keep existing time codecs. |
| T04 Hitachi execution | T01 | Specify and implement the HMCS44A/45A execution engine in `top-hmcs40`. Cover the 64-address sequence, page delay, four return levels, arithmetic flags, aliases, pattern destinations, missing pages and the extra cycle with original programs. |
| T05 Hitachi pins and timer | T04 | Add PMOS release and readback, both pin counts, interrupt inhibition and priority, prescale, counter mode and reset. Test a held line versus a new edge, INT1 as clock, coincident overflow and pattern writes to R2/R3. |
| T06 Mitsubishi execution and pins | T01 | Specify M58846 in `top-melps4`. Verify 9-bit fetch, page wrap, pointers, calls, skip length, IRQ deferral, D/K/S/F/G and reset using synthetic words. Exercise both timers across reload, including the 127-cycle boundary and T transitions. Label the Q3 assumptions. |
| T07 Timed display | T02, T03 | Implement `top-segment-display` and the agreed output adapter. Exercise all matrix sizes, simultaneous selects, inactive intervals, an edge exactly at the cut, multiple pieces on one pair and a switch without an MCU write. Test accumulation with and without a video sink and rounding only at the cut. |
| T08 Software renderer and audio | T07 | Draw original rectangles and disjoint paths from integer duty in `top-session`. Test zero, partial and full exposure. Project one-bit pulses to stereo PCM, split an asserted pulse across samples, then save and restore partway through it. |

**Exit.** Both MCU test suites and the synthetic display/audio examples
run on CI without external media. For a hand calculation in light units
(22,050 ticks each), drive one pair on [3, 10) and [18, 27), cutting at
20. The first window counts 9 units, the next 7. A stop at 19 cannot
change either. This miniature example uses a shorter window than D5.

### M2 — first playable tabletop

| Ticket | Depends on | Work and completion test |
|---|---|---|
| T09 Program importer | T02 | Implement §6 admission and mapping for a raw image and one-program bundle. Verify program/pattern boundaries, hashes and source-independent keys. Reject a truncated tail, a swapped word, a conflicting manifest and a multiple-mask container. Test with invented data and a test-only identity. |
| T10 Model 2390 | T05, T07, T09 | Connect the A29 harness. Test D13 skill, D14/D15 stick order, simultaneous rows, D0 edges, D1/D2 plates, held controls at boot and switching off. A synthetic scan must update input and output on the same port write. |
| T11 Machine and state | T03, T08, T10 | Add the machine, facade, scheduler, run/stop and identity witnesses. Version and lock each layout when introduced. Save mid-scan and resume through a cut. Compare state, light and audio against uninterrupted execution. Reject another mask and verify failure leaves the machine unchanged. |
| T12 Minimum playable panel and session | T08, T11 | Bind a locally supplied, validated 2390 panel to software frames, plus an abstract fallback. Register the family and runtime via ADR-0064, aligning the dossier directory with the final slug. Bind the console switch and both devices through ADR-0065. Test a labelled synthetic panel and two controllers in a headless session. |
| T13 A29 play check | T12 | On a machine with authorized media, record hashes, input ticks and results for cold power, both skills, regular, head-to-head, Eat & Run, demo, score change and restart. Demonstrate visible, distinguishable play positions and matching D0 activity. Verify rewind through one input edge. |

**Exit.** An operator can start and play A29 from power-on using an
identified local image and usable panel. CI supplies the reproducible
synthetic proof. A skipped external run leaves T13 open.

### M3 — remaining boards, artwork and desktop

| Ticket | Depends on | Work and completion test |
|---|---|---|
| T14 A28 and Ms. Pac-Man | T12 | Select A28 by image, compare boot illumination with A29 and keep states distinct. Add 2395 with reversed player strobes, changed D lines and its own panel. Test right-stick selection and both skills. |
| T15 Donkey Kong | T12 | Add 2391 direct directions and INT0 start/jump. Test D15 left independently of every grid, interrupt rearm, gain hold/release and mid-decay restoration. Confirm both play screens with authorized media. |
| T16 Galaxian | T12 | Add 2380 HMCS44A, two fire interrupts and the switch-controlled corners. Cover both single-player choices, both two-player durations, mode changes during drive and variable explosion duty. Capture the D1 trigger. Track the sweep separately under Q6 until measured. |
| T17 Panel bundles and desktop | T12 | Complete the §6 static SVG subset, hash checks, profile binding, orientation, film and layout selection. Exercise absent, mismatched and malformed art. Verify screen overlay placement, captures, scaling and a return to the diagnostic matrix. Implement additional decorative layers only under G4. |
| T18 Frogger | T06, T12 | Add the 701P loader and harness. Check the F plate/select overlap, independent K3 and reset pin. Confirm four versus six homes, reset while held and T frequency. Reject 700P as a replacement. |
| T19 Debugger and controls | T14–T18 | Add processor and disassembly views, nibble RAM, IRQ cause, port history, electrode duty and audio edges. Put family commands in the extension file. Test stepping a shared write, configuring both players, localized labels and persistence of bindings. |
| T20 Evidence for remaining variants | T01 | Publish per-specimen findings for Q7–Q9. For Zaxxon require verified A62 data, pin map, both glasses and an optical alignment test. For 2398 require separate chip, LCD, timekeeping and identity decisions. For each catalog design establish working hardware first. Record unavailable evidence and split confirmed hardware into follow-up tickets. |

**Exit.** All six known image profiles have synthetic harness, state and
desktop coverage. Record separate play results or explicit missing-media
status. T20 completes with an evidence report even if a specimen cannot be
found. Keep unverified hardware out of the runnable catalog. A future
Zaxxon bring-up should test fire held during power-on and both depth planes
before judging play. The LCD unit cannot inherit the VFD colour or timing
model.

### M4 — verification and polish

| Ticket | Depends on | Work and completion test |
|---|---|---|
| T21 Differential harness | T05–T07, T11 | Pin the reference build, machine settings, startup model and test program hashes. Run each MCU on original vectors. Compare instruction address, elapsed cycles, requested interrupts and timed pin activity at the first differing edge. Document exclusions and any instrumentation. |
| T22 Matrix and sound verification | T13–T19, T21 | Replay matched control schedules on each available mask. Compare the electrical trace first, then integrated duty per pair and electrical pulse widths. Keep glass alignment and analog response as separate checks. File discrepancies by mechanism. |
| T23 Determinism and regressions | T19, T21 | Run split, save/load, rewind, prediction rollback, movie and headless tests across every supported composition. Verify state rejection, reset phase and accounting with sinks disabled. Preserve existing domain, field and audio golden results for other families. |
| T24 Close and publish | T20, T22, T23 | Report compatibility by hash, display requirement, evidence tier and known gaps. Measure Exact throughput and memory with synthetic content. Verify inspector help, controller prompts, missing-media diagnostics and license provenance. Publish unresolved lab work with owners and acceptance tests. |

## 4. Verification protocol

1. **Make the inputs comparable.** Record revision, build options, MCU,
   mask hash, input schedule, switch detent, cold state, oscillator and
   trace units. Use MAME at [A](README.md#boards-decapsulation-and-reference-model)
   with the board and rates from §§1–3. Freeze any later revision separately.
   Compare at the pins before host resampling, persistence or SVG rendering.
   An oracle that exposes only a screenshot cannot prove a port timestamp.
2. **Use small discriminating programs.** On Hitachi, address both mirrors
   and toggle a plate via a pattern read during a selected grid. Run a timer
   overflow against an external edge. On Mitsubishi, span a page end and
   compare timer 1 rollover, timer 2 reload and T under a skipped instruction.
   On each harness, drive one line at a time, then two at once. CI uses
   project-authored programs and artificial panels exclusively.
3. **Account for every tick.** With D5, three frame steps span exactly
   1,323,000,000 ticks, 5,000 nominal machine cycles and 2,400 sample frames.
   Split immediately before, at and after reset, switch, timer, grid,
   sample and frame boundaries. Require exact integer equality for the
   agreed digital trace, complete fields, canonical PCM and final state
   between TopEmu runs. Reorder the package or replace decorative film
   and repeat. Alter a program byte and require refusal.
4. **Report differences honestly.** Compare reference CPU cycles, port
   values and edge order on the same initial conditions. Quantify any
   sub-cycle uncertainty, unobserved signal or missing analog effect.
   Derive lab tolerances from measured oscillator and instrument error.
   Save only hashes, counts, timing summaries and original observations in
   the project. Keep commercial media, captures and raw dumps outside it.
   A comparison with one emulator remains `single-source`.

## 5. Risks and release criteria

- The largest risk is mistaking a correct MCU trace for a playable display.
  Require the panel check in T13 and T22. A matrix alone proves routing.
- Treat the missing Galaxian sweep and uncertain Frogger timer separately
  from visual compatibility. Report partial sound until evidenced. Never
  key a correction to a game title.
- Distinguish an unavailable legal input from a failed run and from a
  passed synthetic test. No public compatibility claim follows from a skip.
- Each implementation PR follows the [merge gate](../../process/MERGE-GATE.md).
  Include the relevant locks and identity tests in the PR that introduces
  state. Leave media off the runners and report any external checks by hash.
  This research plan changes no code, shared policy, ledger or lock.
