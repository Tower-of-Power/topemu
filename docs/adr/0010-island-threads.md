<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0010 — Island threads for the 32X composition

- Status: proposed. Orchestrator decision 2026-11-30 under the owner's delegation: option (b) of the r2 review — single-threaded, island-shaped 32X composition first; threads decided again per review §4.5.
- Date: 2026-11-30
- Deciders: owner, delegated to the orchestrator
- Inputs: speed review §§3.1–4, crate boundaries, [scheduler](0002-timebase-and-scheduling.md), [state](0003-state-model.md), [CPU form](0004-cpu-core-form.md), [frontend/core contract](0006-frontend-core-contract-and-video-backends.md), [first implementation amendments](0007-amendments-from-first-implementation.md), [effect lookahead](0008-effect-lookahead.md), [start rule](0009-start-rule.md), [32X board](../../crates/top-core/src/x32/mod.rs).

## Context

The review projects 1.9–2.0 host seconds per emulated second on the Ryzen 5 PRO 4650GE after the planned SH-2 and MD work. The two sides have comparable costs. Their ability to do that work concurrently depends on when each can next affect the other. The instruction mix, useful overlap and cost of joins on a composed machine still need measurement. [U-0310](../unknowns/U-0310-island-overlap.md)

## Decision

### 1. Place the boundary at the adapter

The MD island leads host dispatch. It owns the 68000, Z80, MD video, audio, input and MD buses. A worker executes the SH-2 pair in one local ADR-0004 §6.4 pair loop. The dominant boundary is cartridge **occupancy**. A 68000 fetch at $880000 and an external SH-2 fetch at $02000000 compete even for immutable bytes. The earlier transaction finishes first, with SH-2 priority on simultaneous requests. Exact waits and tie details follow the serial model (U-0043, U-0049, U-0123).

The table assigns each resource one authority. M denotes MD and X denotes 32X. At a shared edge the coordinator invokes that authority with both islands stopped. Each bound below is the earliest indicated phase from **any** initiator, clipped by the closure in §2. Citations use the source keys and confidence of the [32X board spec, decode and timing tables](../../crates/top-core/src/x32/mod.rs).

| Resource and owner | Initiators or consumers | First possible boundary | Board evidence |
|---|---|---|---|
| Vector overlay, writable level-4 vector, BK and board mapper (M) | MD-side masters | Local decode. Respect ADEN/RV changes and expose any translation change that affects a peer ROM request before its grant. | Decode, R4 pp. 15–16, 22, 75 and TI 7–8, official. Writable vector consensus. |
| Cartridge arbiter (M) | 68000, MD DMA, Z80 bank window, either SH-2 including fills and DMA | First request/grant, including simultaneous starts, reservations and wait readiness. RV changes decode and can release a stalled cycle. | Bus timing and contention, R4 official. Exact timings unknown as above. |
| Boot ROMs, caches, SDRAM and pair arbiter (X) | SH-2s and local engines | Local until an external request, exported effect or incoming reset can intervene. | SH-2 decode, R4 pp. 17–18, 61–63, official. |
| COMM lanes (X) | M and X | First sample/write to either lane including same-edge contenders. | R4 pp. 25, 33 and SP1 §1 official. Collision/skew U-0120, U-0124 unknown. |
| DREQ0 control, FIFO and status (X) | MD producer, SH-2/DMAC consumer | First push, pop, sample or readiness change including abort. | R4 pp. 23–24, 32–33, SP1 §2 official. Length decrement consensus, exact edge U-0203 unknown. SH-2 $4006 status U-0200 unknown. |
| Adapter control and CMD (X) | MD, either SH-2 | First access, map/line transition, acknowledge, wake or reset. | R4 pp. 21–22, 28–31 official. CMD readback, auto-clear and write-zero consensus, edge U-0202 unknown. |
| Banked Z80 and post-PSG hazard (M, adapter target X) | Z80, 68000, adapter | Earliest bank-window access or PSG phase with a hazardous bank, including lock-up and phantom adapter effects. | Decode, TI 15/22 official. Mechanism U-0206 unknown. |
| Reset lines (system reset M, watchdog X) | Master SH-2 watchdog on later boards, MD reset/VRES, both CPUs | Earliest expiry, reprogramming, assertion, release or cartridge request during the 128 MD-clock post-VRES window. | Hot reset, R4 attachment 3 and TI attachment 1 official. U-0044, U-0205 unknown. |
| Raster source (M), 32X scanout and V/H IRQs (X) | MD timing controls and 32X VDP/SH-2s | Earliest timing write or affected raster edge, including H/V blank, mode/PRI/SFT latch, FS swap and interrupt/wake. | Timing and interrupt encoder, R4 pp. 28–31, 54–56 official. Exact edges U-0055, U-0202, U-0270 unknown. |
| 32X VDP registers, framebuffer aliases, CRAM (X) | MD with FM=0, SH-2s with FM=1, scanout and fill | First request, FM change, FEN/PEN/status sample or wait release. Palette waits can approach 64 µs. | VDP and wait tables, R4 pp. 37–45 official. Alias reads consensus, extent single-source (U-0201), FEN/PEN details U-0050 unknown. |
| PWM and its FIFO (X) | MD/SH-2 register access, local timer/DMA | First shared access or change to readiness visible across the boundary. | PWM, R4 pp. 26–27, 34, TI 19 official. |
| Pixel switch and audio mixer (assembled by M) | MD RGB/backdrop and audio, 32X pixels and PWM | Buffer output-only contributions privately. Merge at a common completed frontier in (time, source, ordinal) order before emitting. Any feedback needs its own bound. | Signal path and PWM official. Ordering contract ADR-0003 §10. |

Mega CD as a second island is unverified. Sub-CPU PRG-RAM, bus grants, Word RAM and gate-array registers give a different cut, with two exact clock domains ([gate-array spec](../../crates/top-core/src/mcd/gate.rs), main-side registers 00/02, official, Word RAM timing U-0021 unknown; ADR-0002 §2.3). For 32X CD, keeping CD with MD gives a critical path of max(M + C, X) before joins. C is the incremental CD cost on that island. Real time would require C plus overhead to fit in at most 0–0.10 s of MD headroom. There is no supported real-time projection for that partition. Measure C ([U-0312](../unknowns/U-0312-cd-island-cost.md)) before considering a three-island split via MD. Both CD compositions stay serial pending their own audit, including combined decode (U-0058).

### 2. Grant only intervals proven independent

At a rendezvous the coordinator obtains both islands' exact domain-edge frontiers, pending transactions and reservations, scheduled line/device changes, waits and wake sources. Core code computes the ADR-0002 §3 closure over **both** islands, host events and the run target. For each island derive a lower bound on its next possible outward observation or influence, including requests, samples, reset, map changes and changes to readiness. The bound must hold over every legal local path from the published state. An unclassified path contributes its earliest possible phase, which can be the present instant.

Revision 2 requires both islands to use a common endpoint. Asymmetric endpoints would change the protocol and its counter manifest. Take the minimum of those two bounds and the next external deadline or cut target. Give each side an **exclusive** endpoint at that exact time. Each runs only private work strictly before it, under its ordinary local phase bounds. Ahead distance is at most the remaining granted interval. The exclusive cartridge interval below additionally requires a sole-toucher proof. A lower bound may be reused until its endpoint only while its stated dependencies are immutable over the grant. ADR-0008 eligibility is per effect (quiet, covered, reset-safe, within target). ADR-0009 J1/J2 allow eligible private samples under P, with starts under B. Neither permits crossing the island endpoint. J3 remains deferred. If a positive interval cannot be proved, execute the next legal phase group with the ordinary serial scheduler and recompute. In particular a pair waiting on one another must return to serial arbitration.

At the endpoint both sides yield before touching shared state. Exchange outstanding intents (edge/domain, master, phase, resource, address, lanes and data), device deadlines and pending line transitions. Resolve them with the same core routines as the one-thread machine. Collect all eligible same-instant contenders, including newly discovered starts, before granting. Apply the ADR-0002 §3.2 instant law and §4.4 arbitration with ADR-0007 cycle and line rules: samples see pre-edge state, changes take effect in tie order, starts see post-change state. Return read results, grants or waits, occupancy, updated lines and wake edges, then derive fresh bounds. A target at the endpoint takes its canonical cut before phases at that time. Never use message arrival order to break a tie.

#### How far can either island grant?

Use ADR-0008 §2.3 for each dependency set. Close it over everything that can drive or reschedule a member. Its change floor is the minimum of scheduled effects, device edges and wait-ready floors, each possible initiator frontier F plus its least grant-to-effect lead, and the target. Occupancy starts at the grant, so its lead is **zero**. Count already-granted occupancy through its recorded release. Clip by the first possible request, observation or sample as well as the first change. Composition construction must cover CPU, DMA, device and pin paths in both decode tables, or use the earliest phase for an uncovered path.

* M can prove the next 68000 bus start (ordinary cycles about four CPU clocks). A decoded register write can have positive effect lead, but a future unclassified bus start can request ROM immediately. Include earlier Z80, DMA and device edges.
* X can prove its current phase or the end of an already committed private phase when that phase excludes any earlier request. Either SH-2 can otherwise start an external fetch/data cycle at its next clock. Include both DMACs, pending fills, watchdog and wakes. A cache hit already resolved inside a phase is private. A prediction that the next fetch will hit supplies no bound (ADR-0002 §3.4, ADR-0009 §16).

Without a stronger proof this gives at most about one ordinary 68000 bus cycle per grant in running code, sometimes zero. R-K12 in ADR-0008 r3.3 measured 1.42 M fetch/ROM reads among 1.84 M bus cycles per emulated second on plain MD. The corresponding stress scale is **1.4–1.84 M joins/s**, about 0.54 µs and 17 retired SH-2 instructions across the pair at the dense end. This is a workload proxy, not a measured frequency or a ceiling for 32X.

#### When can several cartridge cycles fit?

A candidate extension gives M exclusive use of the cartridge arbiter until E. Starting from a resolved edge, X must certify that neither CPU nor any other X initiator can request, sample or alter that arbiter strictly before E. A previously granted local operation with a known completion, or both CPUs dormant until published wake floors, can supply such a certificate. Include DMA, asynchronous reset, remap and every event that could advance a wake or invalidate the certificate. RV blocking an SH-2 access alone is insufficient: preserve the pending request, its release edge and any observable reservation. Apply the same proof to all other paths in the table in **both** directions. If successful, M can arbitrate successive actual MD-side cartridge cycles locally in reference order, preserving occupancy and pending effects at E. X executes only certified independent phases. At E return the full arbiter record and collect same-edge contenders before resolution. This conditional ownership is an extension to qualify with §5, not a blanket private classification.

A quiet SH-2 cartridge port buys nothing when M's next unclassified cycle could issue CMD, change FM or touch COMM and X could observe it immediately. Truncate at that cycle unless its reach or earliest observable effect is independently bounded. Persistent cache residency, the next PC and a measured average miss rate certify no future access. Serial execution of a known prefix can discover its *actual* next phase, but the discovery work is on the critical path and cannot pass an unresolved inbound effect. STOP, reset and long private phases can extend some grants while leaving little simultaneous work.

If certificates actually cover k consecutive baseline intervals per meeting **on average**, and other boundaries are included, J is approximately (1.42–1.84 M)/k: k=4 gives 355–460 k/s, k=16 gives 89–115 k/s. At the dense end and 100 ns excess per join the optimistic 40 ms budget requires at most 400 k joins/s (k ≥ 4.6); at 500 ns, 80 k/s (k ≥ 23). These are required or conditional rates. No measured distribution or exact scheme presently establishes such coverage in ordinary 32X code. Record lengths, limiting resource and work on **both** sides ([U-0311](../unknowns/U-0311-cartridge-grant-length.md)).

### 3. Keep scheduling semantics in top-core

Expose synchronous operations on disjoint owned island state for bound computation, bounded execution, assembly and serial resolution. Keep guest time, policy, output ordering and all device transitions in top-core. top-runtime owns the worker, message transport, parking, joins and host-mode selection. A delayed worker can only delay delivery to the host. Both modes use the same machine schema, exact clocks and event admission contract. Host-arriving input enters through ADR-0002 §3.6 at a legal cut.

ADR-0001 items 2 and 5 keep libretro, CLI and MCP on their serial executor. A thread-free top-session run driver accepts a synchronous executor supplied by its caller, serial by default, also for rewind, run-ahead and rollback. Only top-runtime supplies the threaded implementation. One caller makes every public core call (ADR-0006 §2.5 rule 1). Within a run a scoped worker borrows one disjoint island mutably and joins before the caller reassembles the machine. Safe Rust enforces the lifetime without unsafe code or persistent borrowed pointers.

### 4. Publish only canonical cuts

An internal rendezvous alone cannot be saved or hashed. At the ADR-0002 run target, quiesce both executors and assemble the ADR-0003 image, including pending guest bus and line state. Recreate grants and empty host mailboxes on load. Images must load across modes. Rewind restores the same anchor and input log. Run-ahead and rollback isolate provisional output and persistence in their normal ADR-0003 slots and journals.

Only qualified fast `Play` can use threads. Exact and Global audit tables give zero independent work. Switch to serial `Inspect<O>` at a canonical cut when attaching a debugger. The serial observer implements ADR-0004 §9 and ADR-0002 §7.1, including discovery and replay for stopping probes.

The ADR-0007 §12.1 per-CPU source behaviour digest and trusted-base continuation checks apply in both modes. Thread selection adds no behaviour revision, identity bit, serialized channel or digest input. The dynamic ADR-0003 §7 state hash is taken separately at each canonical cut.

### 5. Require a differential CI job before enabling two threads

**A. Host order cannot affect a grant.** Each interval call takes only an exclusive borrow of its own state and its grant by value. Owned buffers carry its results. Type-check both island types as Send and forbid shared mutable references between them. Extend architecture lint across top-core and chip crates to reject interior mutability, atomics, mutable/global execution state, thread-locals and unsafe escape hatches. (Amendment 2026-12-22: an island may own a `Cell` that memoizes a derived deadline or holds measurement counters. It is outside the machine image and is dropped or invalidated on load. `Cell` is `Send` but not `Sync`, so rustc still refuses a reference shared between islands. `ISLAND_LOCAL_CELLS` in `tools/arch_lint.py` lists the files.) Thus either arrival order executes the same two independent calls. Run actual threaded Play repeatedly with injected delays on alternate sides. Compare grants, joins, serial steps and entries by cause exactly across runs and against the windowed driver's own ADR-0002 §10 manifest (count logical joins there). Compare canonical state, native pixels and audio at each frame.

**B. The grant protocol equals the serial reference.** In no_std top-core run the same grant and resolver on one thread: advance M, advance X, then resolve. From equal initial states the audited bounds exclude cross-island effects in the open interval; the resolver applies the same contenders under the same instant law. Induct over grants and serial fallback groups. For each grant kind require a dependency/ownership argument; differential tests exercise that argument on covered paths. Compare this windowed fast driver with the exact reference under ADR-0002 §7: per-master cycles, line and input events, per-resource application streams, reservations, pending records and full guest state at canonical cuts. Instrument the fast ownership table to assert no unleased shared apply within a grant and no peer-private apply; a Global-only audit run would never exercise the grant.

For every boundary class in §1 exercise both directions that exist and require a mutant that suppresses or misclassifies its dependency to fail. Examples include dropping cartridge occupancy, making COMM private, ignoring a raster reprogram, a phantom PSG access or watchdog expiry, and reversing equal-edge output order. Include simultaneous requests/writes, reset during a wait, FIFO backpressure, FM/CRAM waits, VRES and interrupt acknowledge. Report the first differing event/resource or output sample and its time. Pin synthetic fixtures, input movies, region and firmware/content identities. Exercise reproducible randomized exclusive cuts including mid-transaction, serial↔threaded save/load, rewind/replay and attaching Inspect at a cut. A skipped corpus cannot qualify the composition.

### 6. Qualify speed separately

At 32 M instructions/s the S0–S7 projection gives X = 0.68 s cores + 0.03 entry + 0.20 bus + 0.05–0.10 devices = 0.96–1.01 host s/emulated s. That assumes 0.13 external cycles/instruction at 50 ns. At 90 ns the bus costs 0.37 s and X becomes 1.13–1.18 before joins. M = 0.90–1.00 is a plain MD estimate. Neither the 32X resource table nor two busy cores at the single-core calibration of 0.096 ns/host instruction have been measured. Speed review §§3.1–4

Against serial M+X, two workers' elapsed time is max(M,X)+O, where O includes rendezvous, serial resolution and uneven work within grants. At 1.84 M joins/s, breaking even requires O/J below min(M,X)/J, **about 490–540 ns per join** for the review's configurations. Real time requires O/J ≤ (1−max(M,X))/J, **at best 22 ns**, with zero or negative headroom in other cases. The earlier real-time projection is withdrawn. R-ADR10 §3's 1.2–1.4 host s/s is an unmeasured expectation. PWM at about 22 k periods/s describes one device workload; cartridge arbitration sets the stress frequency.

**Acceptance gate.** Require the stacked prototype report at `docs/research/join-cost-prototype.md` before accepting this ADR. On the reference 4650GE use two busy cores, roughly 0.5 µs of private work per interval, both arrival orders, and the proposed two-way handoff and resolution payload. Measure excess wall time per logical join above ideal concurrent private work, with equivalent serial work as control. Report dispersion, placement, spin/park policy and the workload's realized J. Compare total excess (including any resolution or imbalance omitted by the prototype) against the thresholds above. At or above measured break-even reject that configuration. Below break-even but above the real-time budget, only an explicitly accepted throughput gain justifies implementation. At or below the real-time budget the prototype permits a real-time candidate; require end-to-end equivalence and measured throughput before enabling it. An optimistic lower bound alone cannot pass. For longer proven grants repeat the test at their measured rate and recompute both budgets. R-ADR10 §3

### 7. Retain the single-thread reference

Ship a selectable one-thread interpreter on desktop, App Store and Play Store builds. Default to it on single-core, constrained or unqualified hosts and if worker creation fails. Switch at canonical cuts. A slow worker delays completion. On worker failure publish no partial result; recover from the last canonical anchor and replay serially if needed. Accuracy, saves and debugger semantics apply even below real time. Keeping the ordinary serial scheduler independently runnable provides an oracle for every threaded optimization.

## Consequences and known risks

Spinning at this frequency can cost power and thermal headroom on phones. Measure sustained throughput. The serial fallback makes zero useful lookahead correct but potentially expensive. Record a histogram of granted guest intervals and time spent resolving serial phases. Compare end-to-end throughput with the unmodified serial driver on the reference host and on low-end targets. A win on the isolated SH-2 bench cannot qualify this execution mode.

## Alternatives considered

- A worker per SH-2 puts the pair arbiter on the thread boundary and leaves the MD cost on the critical path.
- A fixed scanline quantum can pass a COMM read or a reset inside the line. An optimistic executor would need rollback of guest effects and output on each conflict.
- Faster hosts alone avoid worker overhead but leave the reference host near half real time under the review's assumptions.
- An asynchronous published frontier (ADR-0002 §12) could avoid symmetric waits. Its host-dependent grouping would require a different proof and counter contract. The windowed driver admits a thread-free reference execution of every grant.

## Supersession

On acceptance this amends ADR-0002's deferral of island workers for the qualified 32X composition.

## Review response (r2)

All eleven requests from R-ADR10 and the review comment on prior discussion are adopted.

| Request | Disposition and evidence |
|---|---|
| 1 | §§1–2 assign cartridge occupancy and derive each frontier and the baseline join rate (ADR-0008 §2.3 and R-K12). |
| 2 | §6 budgets the critical path at the bus-cycle rate (R-ADR10 §§2–3). |
| 3 | §6 makes the prototype a prerequisite. U-0310 specifies two-core, M and external-cycle measurements (R-ADR10 §3). |
| 4 | §5 separates ownership from equivalence of the windowed driver (R-ADR10 §4.1). |
| 5 | §1 assigns owners and bounds to decode, pins, waits and output (board spec, R-ADR10 §2.3). |
| 6 | §5 adds stream comparisons, boundary mutants, random cuts and counter equality (ADR-0002 §§7, 10–11). |
| 7 | §4 restricts threads to fast Play (ADR-0004 §§8–9). |
| 8 | §3 specifies serial frontends, executor injection, core entry and scoped borrowing (ADR-0001 items 2/5, ADR-0006 §2.5). |
| 9 | §1 limits the CD claim and budgets C separately (R-ADR10 §6). |
| 10 | Separate proposed amendment reference 195 carries the seven R-SH2perf2 §3.1 rows. |
| 11 | §1 gives confidence by field, including disputed subfields (board spec decode, contention and register tables; R-ADR10 §8). |

## Open items for r3

The single-threaded 32X composition design takes the seven properties in
R-ADR10-2 §4.4
as requirements. Revisit threads using the composition measurements and
decision criteria in R-ADR10-2 §4.5.

- **Grant bound.** The minimum of the two bounds in §2 limits a running
  grant to about one SH-2 instruction. To reach the 68000 bus-cycle scale,
  resolve the Mega Drive bus start, then pass the occupancy, release and
  scheduled effect records by value to the 32X island. The 32X island
  arbitrates its cartridge requests against those records and applies
  effects at their recorded times until the next Mega Drive start. It
  returns the arbiter record, including any in-flight transaction and
  request at that edge, for joint resolution. This handoff needs the
  equivalence argument and a mutant under §5 B.
  R-ADR10-2 §2.1
- **Z80 bus starts.** The join-rate calculation omits the Z80's 1.09 M
  bus starts per emulated second on `full`. Determine the lead from a
  banked access to cartridge occupancy using the
  [MD bus spec](../../crates/top-core/src/md/board.rs) and account for starts that can
  shorten a grant.
  R-ADR10-2 §2.2
- **32X-owned resolution.** Decide which thread applies MD accesses to
  32X-owned resources such as COMM, the DREQ FIFO and VDP with FM=0.
  Worker execution can add a second round trip. Coordinator execution
  requires reconciling access to the state with the scoped borrow in §3.
  R-ADR10-2 §2.4
- **§6 gate.** The prototype measures transport. Measure resolution
  cost and the distribution of work on each side per grant on the
  composition. The longer side of each grant determines the overlapped
  work on the critical path. Use those measurements to revisit the
  gate under §4.5 of the review.
  R-ADR10-2 §§3.4 and 4.1
