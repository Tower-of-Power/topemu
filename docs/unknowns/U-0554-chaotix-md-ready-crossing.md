---
system: 32x
component: "Chaotix trips the MD readiness crossing invariant"
question: "Which MD readiness promise or continuation violates `ready_crossing` during the Chaotix Play warmup? This is a software defect investigation, not an unknown physical timing rule."
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0554 — Chaotix trips the MD readiness crossing invariant

- **Question:** Which MD readiness promise or continuation violates
  `ready_crossing` during the Chaotix Play warmup? This is a software defect
  investigation, not an unknown physical timing rule.
- **Why it matters:** The planned 1,320-field intro/level-transition anchor
  was unreachable on the affected builds.
- **Evidence inspected:** The headless Chaotix cartridge identified by decoded
  SHA-1 `0c2fff7bc79ed26507c08ac47464c3af19f7ced7`, with the firmware identities
  and warmup procedure in the B/3 receiver report.
  Shipping fat-LTO Play builds at B/1 commit `2bf1e50981a1cddebee73a9d20e717bd446d726a`
  and B/3 commit `5da6112e593a99862cd30c4b04cc3f230b07cfa2` both fail before
  READY at `crates/top-core/src/md/scheduler.rs:598`, `ready_crossing`.
  Confidence: `single-source` for this emulator's observed invariant failure;
  it supplies no hardware claim or evidence of correct rendering before failure.
- **Original investigation plan:** Capture the first offending MD promise, readiness
  producer and continuation at the assertion; reduce it to a synthetic fixture
  and compare Play with Global Exact across every tick around the crossing.
  Re-run the retail anchor after correcting the violated invariant. No other
  emulator implementation is an authority for that repair.

## Field 540 on cooperative Play

The wide-batch witness
reproduced on `24448eed` with the [qualification movie](../../testroms/x32/boundary/movies.json).
The 68000 was writing the 32X palette at PC `$88304A` with interrupts
masked. Its beat held the main bus until tick 1,448,957,349. The Z80
had requested a cartridge byte at 1,448,957,160. The first free sound
edge, 1,448,957,385, was already the projected data effect and sample
(request + 5 T). The timing validator requires both to follow grant.
Reposting the unchanged request kept selecting the same tick forever.

At the last MD offer the SH PCs were `$060008F8` and `$060002F8`,
both at interrupt mask 2. Master enabled CMD, slave enabled PWM and
had PWM pending. COMM did not drive the blocked transaction. The FIFO
was empty and inactive, DREQ lines low, fill busy zero. Master DMA0
had reached TE with count zero. Master DMA1 and both slave channels
were disabled. No guest polling loop could run while the MD scheduler
retried that grant. These are Tower observations, not hardware timings.

The [bank handoff rule](../../crates/top-core/src/md/board.rs)
keeps the existing timing checks. A [synthetic cartridge](../../testroms/x32/palette_bank.rs)
puts the Z80 request inside a blocked palette write in both profiles.
The test checks the first eligible grant, returned byte, six-clock cycle
and replay across the request, PEN release, grant, effect and end.

## Resolution and scope

The shared MD scheduler now retains the sound-clock release of an
extended 68000 palette beat. Play knows it at grant. Exact learns it when
the open wait resolves. Both use the existing bank resume state and leave
the readiness assertion in place.

On the unmodified scheduler the synthetic overlap exhausted Play's
dispatch cap and tripped Exact's `ready_crossing` assertion. Both pass
with the fix, including save and restore at seven cuts. This reproduces
the earlier B/3 assertion signature without rerunning the historical
binaries. Retail Exact completed [540,572) both before and after the
change with the same neutral input prefix. The movie alone therefore
misses the serial failure.

Stock 10-clock Play completed all 7,000 fields with the original inputs
and zero incomplete fields. The five 32-field windows starting at 540,
1320, 2400, 3900 and 6600 had 18, 1, 32, 30 and 27 distinct composite
pictures respectively. The title was still visible at 1320, with data
selection by 1440, scrolling by 2400, Level 0 by 3900 and Level 1 by
6000. The ares witness already
showed scenario selection at 1320. The stall is resolved. The timing
difference at that checkpoint remains unexplained.
