---
system: md / 32x
component: "Debugger stop and replay"
question: "What do armed misses and canonical stops cost with the session anchor and real serial 32X composition?"
impact: medium
impact_note: debugger responsiveness
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0325 — Cost of stopping probes on MD and cartridge 32X

## Question

What are the no-hit overhead and the tail latency of returning a canonical stop with the session-owned anchor, transactional output and complete tie reporting proposed in [ADR-0013 §§1–3](../adr/0013-debugger-stop-and-replay.md)?

## Why it matters

Instruction stepping saves once per stoppable call. A watchpoint on a busy resource can receive many candidates. A single whole-frame median cannot tell a homebrew author how long returning a mid-line stop takes. [ADR-0004 §9.1](../adr/0004-cpu-core-form.md), [ADR-0003 §11](../adr/0003-state-model.md).

## What the references say

On the review host, `full` with 896,040-tick calls cost 9.180 G retired instructions for Play, 32.303 G for trace-only and 36.670 G for an armed miss per emulated second. The one-pass estimate was 18.334 G and omitted journaling. One delivered pass on main at `3b67fad` (probes answered, streams and counters delivered, lookahead off) cost 18.605 G, 2.03× Play. The proposed path's measured ratio, with journal marks and the H check, and the real S32x cost remain unknown. The main SH-2 cost to isolate is loss of the folded instruction drain: it requires `!B::OBSERVED`, so even a watch that never fires can lose that fold. Measure this separately from serial grant/ready entries, slot work and tie discovery. [ADR-0013, cost and budget](../adr/0013-debugger-stop-and-replay.md#cost-when-off-and-when-armed), [SH-2 execution paths](../../crates/top-sh7604/src/master.rs), [ADR-0011](../adr/0011-sh2-performance-baseline.md).

## How it could be settled

Run paired Play, trace-only, armed-miss and armed-hit calls from identical cuts with fixed target lists and identical output sinks. Include one-PC break, sparse and dense address filters, a stop per instruction, and cross-island ties under contention. First reproduce the ADR's fixed-cut instruction-count protocol and its ≤ 2.2× Play gate on `full`. Record retired instructions by mode, bytes saved/restored, replay distance, number of whole-interval passes, instant checks and journal publications. On real X record fold coverage and grant/ready/end entries per outward cycle. Use diagnostic runs for counters that would perturb the Play hot loop. Record p50, p99 and worst command latency for cold and reused slots, and median totals for nine warmed runs. Pin host/CPU, workload hash, build, table fingerprint, rank and split schedule on x86-64 and ARM64. Compare final hashes, stream keys and output at the same cuts. [ADR-0002 §§7, 10](../adr/0002-timebase-and-scheduling.md), [ADR-0003 §11](../adr/0003-state-model.md), [ADR-0004 §12](../adr/0004-cpu-core-form.md), [ADR-0012, Consequences and acceptance](../adr/0012-32x-composition-amendments.md).

## Current implementation choice

Main at `4b33448` saves and loads a per-call anchor for stopping MD Inspect. Non-stopping Inspect on device-stoppable compositions also takes both passes. ADR-0013 r2 lends session-owned recovery storage, retains the exclusive first pass on a miss and checks H only for a frontier at H. The cost question is a software measurement and requires no hardware assumption or timing hack. [Current System API](../../crates/top-core/src/exec.rs), [ADR-0013 §§1–2](../adr/0013-debugger-stop-and-replay.md).

## Measurement on the merge of prior discussion (2026-12-03)

Opus-5.5 on `4acfcf9`, same protocol as the ADR: armed miss 17.615 G per emulated second against Play 7.788 G, **2.262×**. On `46e3ccb` (before main's 2b and 3e) it was 17.954 against 8.493, 2.114×. The armed path got cheaper; Play-only shortcuts that never run on an observed bus moved the denominator. Per the ADR-0013 clarification of the same date, the 0.062× gap (≈0.48 G) must be closed by making the armed path faster before frontend step F4b exposes the debugger.

## Measurement on prior discussion (2026-12-03)

Fable-5.2, review of prior discussion (reference 264), same protocol: `full`, 896,040-tick calls, matched Play cuts and sinks, one emulated second of warm-up, median of nine one-second counts on logical CPU 5. Billions of retired user-mode instructions per emulated second; the author's counts reproduced to the digit, from binaries with the same SHA-256.

| Mode | `6643718` (before) | `814b19e` (PR head) | PR head / its Play |
|---|---:|---:|---:|
| Play | 7.7881 | 7.8317 | 1.000× |
| Armed miss, benchmark matcher | 17.6006 | 16.7653 | 2.141× |
| Armed miss, shipping `top-probe` PC rule | 17.8641 | 17.1355 | **2.188×** |

**The gap recorded on the merge of prior discussion is closed.** Both parts of the ADR-0013 budget hold: the armed path is 0.73 G cheaper in absolute instructions, and it is within 2.2× of the Play measured with it. The headroom is thin, 0.012× Play (about 0.09 G), and part of it comes from the denominator: Play rose 0.56% (0.044 G), because each retirement now compares its edge with the call horizon to keep a boundary receipt across calls. Against the earlier Play the shipping rule would sit at 2.2002×.

Where the 0.73 G went, from PR-head builds with one change reverted (shipping rule, three counts each):

| Reverted on the PR head | Armed miss | Share of the saving |
|---|---:|---:|
| nothing | 17.1355 | |
| the certified local route for an observed Fast bus (reference 238's decode, formerly `!STEPPED && !OBSERVED`) | 17.5123 | 0.377 G |
| the folded pre-phase and start on an observed Fast 68000 | 17.1451 | 0.010 G (0.145 G on the benchmark matcher) |
| both | 17.5219 | |
| remainder against `6643718`: probe collection specialized per call site, history kept out of the observer | | 0.342 G |

None of these skips retained work. On `full` and on a two-CPU interrupt workload, about three fields each, the event, application and reservation streams of a trace-only Fast run, an armed Fast run in irregular calls and a one-step Global Exact run (which never takes the local route) hash identically, as do the final states. The conditional check at H and the single publication are unchanged code.

Still open:

- **Hit latency.** A stop one tick past a CPU's own edge (ADR-0013 §3, clarification of 2026-12-03) now costs up to three passes over the call: discovery, a retained replay when another master had run past the cut, and an unobserved replay to the edge followed by one Exact instant for the activity report. The ADR's hit protocol (+42,500 ticks per loop call) has not been re-run on this path.
- Tail latency (p50, p99, worst) for cold and reused slots, dense watch filters, a stop per instruction, and everything on the cartridge 32X.


## F4b measurement on the test host

The shipping PC rule on `full` retired **16.9954 G** instructions per
emulated second. Matched Play retired **7.8315 G**, giving **2.1701×**
against the 2.2× ceiling. Each is the median of nine processes with one
emulated second of warm-up and one counted second, ignoring sinks,
896,040-tick calls, Fast table, default rank and logical CPU 5.
`tools/md-profile.py full --seconds 1 --repeat 9 --cpu 5` drove
`md-bench` with `TOP_MD_FIXED_DEBUG=shipping-armed` or `play`.
The authored cartridge SHA-256 was
`18c9b52ca22acc85f09cafe7518b62a6db9c808d61926e8d55407826455f4ddd`.

For hit latency, `taskset -c 5 md-bench debug-hit` ran the authored
`MOVEQ #1,D0` / `BRA.S` loop on the early NTSC MD board. The command
horizon was +85,000 ticks and its first eligible 68000 start was at or
after +42,500 ticks. All 1,000 measured hits in each series returned the
strict successor and an activity report. Play ran to each returned cut.
The final machine hashes matched. Times below are elapsed microseconds
after 100 warm-up calls. Fresh-slot measurements include allocating
both slots on every armed call. Matched Play reused its recovery slot.

| Command | p50 (µs) | p99 (µs) | Worst (µs) |
|---|---:|---:|---:|
| Hit, reused slots | 343.842 | 474.797 | 515.363 |
| Play at those cuts | 72.275 | 102.150 | 125.715 |
| Hit, fresh slots | 411.569 | 586.927 | 674.681 |
| Play at those cuts | 75.260 | 117.559 | 155.100 |

Host was an AMD Ryzen 5 PRO 4650GE, x86-64 Linux, rustc 1.98.1,
workspace release profile. Benchmark binary SHA-256 was
`e35c0a04b1a04976fe180a990d4ccde2e8c147bfbe7e6cd3c3477858823b83b2`.
Elapsed percentiles describe this run and include host scheduling.
The remaining cartridge 32X and watch-filter measurements stay open.

## Review of prior discussion (2026-12-03)

Fable-5.2, same host and protocol. The benchmark binary and the authored
cartridge rebuilt to the SHA-256 values above, and every count repeated
to the digit over nine runs. Billions of retired user-mode instructions
per emulated second on `full`, 896,040-tick calls, logical CPU 5.

| Mode | `0c5deac` (main) | `adeb392` (PR head) | PR head / its Play |
|---|---:|---:|---:|
| Play | 7.8300 | 7.8314 | 1.000× |
| Armed miss, benchmark matcher | | 16.8053 | 2.146× |
| Armed miss, shipping `top-probe` PC rule | 17.1224 | 16.9954 | **2.170×** |

Both parts of the ADR-0013 budget hold. **The 0.127 G the armed miss
gained is not a property of the PR.** The only change on that path is one
more `AND` per instruction start (the 24-bit mask in the shipping rule),
which can only add work. The rest is how the compiler laid out a binary
that now links `top-session`'s debugger. The same source can lose that
again, so the dependable headroom is the 0.012× of prior discussion and not the
0.030× measured here. A later PR that lands at 2.19× has not regressed
the armed path.

The hit protocol reproduced on the same binary, under load: 354 µs p50,
369 to 393 µs p99 and 451 to 508 µs worst with reused slots, 379 to
381 µs p50 with fresh ones, and an activity report on every hit. That
bench drives `run_stoppable` with its own matcher. Through the session
(`DebugSession::run_frame` on `full`, release, with the capture, the
projection and the location reply; a scratch measurement, not a gate):

| Command | p50 | p99 | Worst |
|---|---:|---:|---:|
| Play, one field | 14.98 ms | 16.81 ms | |
| Armed miss, one field | 31.27 ms | 33.11 ms | |
| Step one 68000 instruction, early or late in a field | 10.5 to 11.3 µs | 16.6 to 19.3 µs | 48.4 µs |
| Step one Z80 instruction, early or late in a field | 13.7 to 14.5 µs | 18.7 to 21.7 µs | 52.2 µs |
| Continue to a breakpoint one field away | 31.29 ms | 31.61 ms | 32.09 ms |

A step is three orders of magnitude under a display frame, and it does
not grow with the retained part of the field. A breakpoint costs the
armed run that reaches it and no more than one chunk of replay, because
the session never asks the core for more than 896,040 ticks at once
(frontend plan 8.1, Q52). Both are far below what a person notices. The
cost that a person does notice is the armed run itself: 31 ms for a
16.7 ms field on this host, so a game with a rule armed runs at about
half speed here. F9d measures that with the frontend around it.

Still open: watch filters, a stop per instruction on a busy resource,
and everything on the cartridge 32X.
