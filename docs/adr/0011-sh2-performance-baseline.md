<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0011 — Measure the SH-2 core against its pinned workload baseline

- Status: accepted (2026-11-30), decided by the orchestrator under the owner's delegation after review by opus-5.5 (prior discussion comment). Amends ADR-0004 r3 §0 item 12 and §12.
- Date: 2026-11-30
- Author: gpt-6.2-astra. Deciders: owner, delegated to the orchestrator.
- Amends, when accepted: [ADR-0004 r3 §12](0004-cpu-core-form.md#12-performance-tracking), SH-2 performance rows, their derived estimates and §0 item 12.
- Inputs: R-SH2perf2 §§1.3, 2.3, 2.4, 3, 3.1, 4; R-ADR10 §7 (`docs/research/reviews/adr10-island-threads-review-fable.md`, prior discussion); ADR-0002 r4 §10; ADR-0004 r3 §12; `tools/sh2-bench.py`.

## Context

On the profiling host, all six instruction counts reproduced to two decimals. Wall time varied with host load. For example, the branch rerun took 89 ns per guest instruction against the review's scaled 57 ns. The S0–S7 targets describe a future build. Independent reproduction on main

## Decision

Each of the following provisions, including the replacement wording below, was **decided by the orchestrator under the owner's delegation**.

1. **Tolerance and enforcement.** Allow up to +1.0% on each count row against the committed baseline. Rerun once on an excess. A row over tolerance on both runs fails. Run the gate on the profiling host because GitHub-hosted runners cannot be assumed to provide `perf_event_open`. Every PR touching a CPU core or scheduler hot path must include the gate output in its body. The orchestrator withholds merge until the output is present and the gate passes or the trade below is accepted. E15.1 makes the gate CI-blocking when a self-hosted runner exists. Record the SH-2 workload ns separately. They never gate.
2. **Build and baseline.** The [machine-readable baseline](../../tools/sh2-bench-baseline.json) pins main `1a7c8ae`, rustc 1.98.1, the repository release profile, the Ryzen 5 PRO 4650GE and the measurement date. Re-baseline only by an explicit commit changing that file and explaining why. Compare the candidate against the base revision's file first (pass its path with `--baseline` when the PR updates the file).
3. **Sampling.** From the repository root on the profiling host run `taskset -c 5 python3 tools/sh2-bench.py --mode count`. After warm-up, take the median of nine samples, each spending 400,000 guest steps. Count user-mode instructions on the benchmark thread with `perf_event_open`. Divide by retired guest instructions. Sibling activity does not change this count, so count mode accepts busy-sibling samples. The default ns mode retains its sibling-idle filter.
4. **Entry plus exit.** Use the cached ALU workload with 16 guest steps per short `run` (25,000 calls per sample). Let `L` be the long-run median host instructions per guest instruction. For each short sample with host count `H` and retired guest count `G`, compute `(H − L × G) / 25,000`; take the median of nine. This includes resuming partial phases. Main measured 800 host instructions per call, rounded. prior discussion measurement
5. **Trades.** Only the orchestrator may accept an over-tolerance regression, and only if the weighted cost on the R-SH2perf2 §4 reference mix improves, the PR explains each regressed row, a cross-family reviewer agrees, and the same PR re-baselines the file. The mix weights are 45% ALU, 25% load, 5% store miss, 5% store hit, 14% branch and 6% cache-off. prior discussion is the first case: the mix falls from 719 to 682 host instructions per guest instruction while five rows rise (branch +7.3%, load +6.5%, store +6.8%, store-hit +6.3%, cache-off +5.0%). Its comparison uses main's baseline and its re-baseline belongs in reference 196. prior discussion

On 2026-11-30, the addition of the `short-drain` row was **decided by the orchestrator under the owner's delegation**. The cached 32-word loop repeats two register forms per load before the branch and its delay slot. It has the same +1.0% per-row tolerance. The six weights in §Decision item 5 still define the reference mix. Opus's review of prior discussion

On 2026-12-01, the S0–S7 plan target for entry plus exit was moved from 100 to 200 host instructions per 16-step `run`, **decided by the orchestrator under the owner's delegation**. After prior discussion the row is 313. Removal experiments put the exact floor at about 180–230: the peripheral clock flush and the pipeline continuation can be made lazy only with a wide invalidation surface, and a cheap pin-input check needs a bus-contract change. The target stays a plan target; the gate is still +1.0% against the pinned baseline. The next SH-2 measurement is the external cycle in the real pair loop (step 4d). Opus's review of prior discussion/#227

On 2026-12-03, **decided by the orchestrator under the owner's delegation** after Fable's review of prior discussion, which added a pair-bench gate (`tools/sh2-pair-bench.py`, five rows per SCI profile, wired and unwired, +1% per row under the same repeat rule, run from `tools/sh2-gates.sh`):

- **Planned excess.** A pair-loop step whose plan target is above a row's pinned value (for example L3's "both uncached ≤ 2,710") still fails the +1% gate. A PR that is meant to exceed a row must say so in its body with the measured cost and the plan line that allows it, and its reviewer must accept the excess explicitly; it then re-pins that row in the same PR. Nobody merges a red gate silently.
- **Re-pin on improvement.** A PR that lowers any gated row (MD, SH-2 core or pair) by more than 1% re-pins that row in the same PR, so the gate keeps binding. The PR is merged with a merge commit so the pinned SHA stays reachable.
- **Boot image.** The pair bench has no boot image; with one installed every bus row costs about 15 more host instructions per grant and the gate does not see it. A row with a boot image (or the SDRAM-first decode that removes the difference) lands before step 4e selects the retail board profile.

The middle column transcribes the review's corrected build, rounded. Its ns are scaled at 0.096 ns per host instruction. The right column gives the S0–S7 exit targets. R-SH2perf2 §§2–4

| Workload or operation | Measured with fix | S0–S7 target |
|---|---:|---:|
| Cached register form (`alu`) | 393 (38 ns) | 125 (12 ns) |
| Cached load (`load`) | 1,159 (111 ns) | 240 (23 ns) |
| Taken branch and delay slot, per guest instruction (`branch`) | 592 (57 ns) | 260 (25 ns) |
| Store, core share, separate gates for miss (`store`) and hit (`store-hit`) | 1,230 / 1,439 (118 / 138 ns) | 450 (43 ns) each |
| Uncached instruction (`cache-off`) | 606 (58 ns) | 450 (43 ns) |
| Entry plus exit, host instructions per 16-step `run` | 800 | 200 (was 100; see the 2026-12-01 note) |
| Total external cycle in pair loop | unmeasured | 90 ns, placeholder |

The store workloads need independent baselines because P3 added 166 instructions to the hit penalty relative to a miss. Measure the external cycle with the real pair driver. The review uses 50 ns for its projection and 90 ns for planning. Neither value supplies a measured gate. R-SH2perf2 §§2, 3.1, 4

## Replacement wording for ADR-0004

**§0 item 12** becomes:

> Gate each core's deterministic counters exactly and track timings under ADR-0002 §10. For SH-2, gate the pinned instruction counts under ADR-0011. Qualify 1× play and speculative advances with measured real-composition throughput (§12, ADR-0003 §11).

**§12 metric table.** Replace the deferred host-instruction row and the 8.0 ns and 60.0 ns budget rows respectively with these rows:

| metric | kind | gate |
|---|---|---|
| retired host instructions per retired guest instruction on the seven SH-2 workloads, and per 16-step ALU run for entry plus exit | near-deterministic | +1.0% per row under ADR-0011 on the profiling host now, CI-blocking on the E15.1 self-hosted runner. Other cores retain the existing E15.1 tracking rule. |
| ns per SH-2 guest instruction on each workload | timing | record sibling-idle medians. Use the S0–S7 values for planning only. |
| ns per SH-2 external cycle in the real pair loop | timing | record when measured. The planning placeholder is 90 ns. |

**§12 estimates.** Replace the “256 ms”, “1× play” and “1.28 host seconds … 4.27 ms” bullets in order with the following estimates, using the R-SH2perf2 §4 mix:

- At 32 million guest instructions per emulated second for the pair, the cores alone cost about 2.21 host seconds on the pinned build. After S0–S7 the projection is 32 million × 222 × 0.096 ns ≈ 0.68 host seconds.
- At the review's assumed 50 ns per external cycle, entry, bus, devices and MD execution bring the post-S0–S7 serial composition to 1.9–2.0 host seconds per emulated second. This projection falls short of 1× play on the reference host. Qualification requires a real-composition measurement.
- At 60 Hz the pair alone needs about 37 ms per advance today and 11.3 ms after S0–S7, out of a 16.67 ms frame. Five advances per displayed frame would consume about 11 host seconds per displayed second today or 3.4 after S0–S7. ADR-0003 §11 allows 3.18 ms per 32X CD advance at that depth. Speculation and modest ARM hardware still require separate qualification.

## Alternatives considered

A single ns threshold would hide changes in the instruction mix and depend on host load. Gating on the S0–S7 exit targets would fail the pinned build before those optimizations land. This amendment can be decided independently of the island threading proposal.
