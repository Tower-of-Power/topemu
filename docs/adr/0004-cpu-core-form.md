<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0004 — CPU core form and static composition

- Status: **ACCEPTED** (revision 3), accepted on 2026-11-30 by the
  orchestrator under the owner's delegation. §16 questions are answered by
  specs and measurements (P2, P4), not by this acceptance.
  Amended by [ADR-0007](0007-amendments-from-first-implementation.md)
  (accepted r5.2), [ADR-0008](0008-effect-lookahead.md) (accepted r3.3),
  and [ADR-0009](0009-start-rule.md) (§§2.2–2.3, J1+J2 accepted, J3 deferred).
  §0 item 12 and §12 amended by
  [ADR-0011](0011-sh2-performance-baseline.md) (accepted). §6.4 and §8 amended by
  [ADR-0012](0012-32x-composition-amendments.md) (accepted r3; its §6.4
  replacement amended in place on 2026-12-01).
  Amended by [ADR-0013](0013-debugger-stop-and-replay.md) (accepted r2) — §9.1: armed runs keep a clean first pass.
  Amended in place on 2026-12-23 — §12: the ARM64 Rust-versus-C++ tripwire is retired (dated note in that section).
  Amended in place on 2026-12-24 — §8: chip crates may depend on library crates.
- Date: 2026-11-29
- Author: fable-5.2 (design sub-agent). Deciders: owner.
- Independent review (second architecture voice, per
  `docs/process/AGENT-ROUTING.md`):
  `docs/research/reviews/adr-0003-0004-review-astra.md` (gpt-6.2-astra),
  verdict *accept with changes*. Revision 2 applies it. §18 maps each
  required change to the rule that answers it; §19 lists where this ADR
  keeps a different position.
- Inputs: ADR-0001; ADR-0002 r4 (§3.1, §3.6, §4, §5, §6, §7, §7.1, §9,
  §10, §14);
  ADR-0006 r2 (§1.1, §1.2, §1.4);
  `docs/research/reviews/stack-review-fable.md` §1.2 f, §2.4, §2.5, §2.7,
  §5; `docs/research/reviews/stack-review-astra.md` (resumable chips,
  budget); `prototypes/p1-scheduler/REPORT.md` (P1b cost);
  `crates/top-m68000/src/lib.rs` §2.2, §3, §5.3.9, §6, §6.2, §6.3, §7.1, §11;
  `crates/top-z80/src/lib.rs` §1.1, §5.4, §7, §8, §9, §21;
  `docs/research/sh2-deep-dive.md` §3, §4.3, §5, §7, §10;
  `tools/arch_lint.py`.
- Companion: ADR-0003 (state model).

**Evidence tags.** As in ADR-0002: `official`, `consensus`, `single-source`,
`unknown` for hardware claims; `placeholder` for a value chosen so the
contract is complete; `estimate` for a figure computed from assumptions. No
SH-2 behaviour spec exists yet (`sh2-deep-dive.md` is a skeleton), so §6
fixes a form and leaves its contents to that spec. Nothing in this ADR is
measured: no core exists, and P1 ran scripted masters.

---

## Scalar cartridge 32X Play amendment (2026-12-12)

The cartridge 32X Play CPU shares SH
decoding, integer effects, cache storage and registers with Exact. Its
continuation describes a demand fetch, operand, exception or DMA transfer.
The pipeline, speculative fetch and pin timing below apply to Exact.
Observing a running CPU must preserve its selected model.

## 0. Decision in brief

1. **The 68000 and the Z80 are table-driven micro-op machines.** One
   micro-op is at most one sample before it, one bus cycle, and one sample
   inside that cycle, plus the internal work before it. The 68000's
   micro-op alphabet is the token notation of crates/top-m68000/src/lib.rs §6; the Z80's is
   the M-cycle alphabet of crates/top-z80/src/engine.rs §9.1.
2. **One engine loop per core owns every stop point.** Actions never touch
   the bus, the inputs or the micro-program counter. They compute and
   return a condition. The engine performs the samples, the `cycle` and
   the `finish` in a fixed order, with the position inside the micro-op
   and the state of each sample as machine state.
3. **A sample is taken once and is its own phase.** A sample inside a
   cycle has a pending state and a taken state, an edge and a retained
   value. A micro-op never commits across a sample that is still due.
4. **Micro-programs are generated, checked in and checked.** Control flow
   is in the description, so the generator enumerates every path and
   checks its ordered bus sequence against a machine-readable extract of
   the spec. What an action computes is checked by vectors, not by the
   generator. There is no JIT.
5. **The SH-2 is instruction-stepped with a fetch queue** and an explicit
   step inside the instruction. A cache hit is no phase at all. It is not
   qualified until an independently written stage-level reference agrees
   with it on registers, cache state, interrupt acceptance and timed
   streams.
6. **The two SH-2s run in one hand-written loop** in `top-core`. It
   specialises control flow and never the rule: every bound it computes
   reads the active resource table.
7. **Systems are concrete types.** Type parameters exist for three things
   only: the composition, the execution policy, and the island extension.
   `dyn` is banned from the core layer outside an allowlist.
8. **Two shipped instantiations of each system loop**: `Play`, and
   `Inspect` with one observer multiplexer. State is the same type, so
   switching happens at any cut.
9. **Observation rides on the bus type.** A probe is a request. A stop is
   produced by replaying from a checkpoint to an exclusive run target,
   which is the one cut the scheduler already guarantees.
10. **No unsafe, no floats, no panics reachable from guest data** in any
    core.
11. **Vectors drive a core through a rig that holds the whole
    transaction**, three ways: straight, split at every stop point with a
    save and a restore of core and rig into a fresh pair, and under random
    bounds.
12. **Each core has deterministic counters gated exactly and timings
    tracked** under the protocol of ADR-0002 §10. The timing budgets
    qualify 1× play only (§12).

---

## 1. Context

ADR-0001 deferred this decision with its outline: 68000 and Z80 as
bus-cycle micro-op machines resumable mid-instruction, the SH-2
instruction-stepped with stop points before each bus cycle, the two SH-2s
in one merged loop.

ADR-0002 then fixed what a core must do (§5): stop before every sample,
every `cycle` and every `finish`; resume there from plain serialisable
state; execute a phase at edge e only if e is before the bound; observe
lines only at its sampling points; be split-invariant; declare and prove
its dormant states; and take time only through `charge`. Its §14 asks this
ADR for the stop points, the validity conditions and the dormant states of
each core.

The specs say what the state must hold: the 68000's two-word prefetch
queue, its `/IPL` latches and the position of the interrupt sample inside
each instruction (crates/top-m68000/src/state.rs §2.2, §3.2, §6.3); the Z80's `WZ`, `Q` and
`P`, its prefix state, and its sampling of BUSREQ at the last T-state of
every M-cycle (crates/top-z80/src/state.rs §1.1, §7.5).

Cost, from the reviews: the 68000 and the Z80 together execute fewer than
3.2 million bus or machine cycles per emulated second (7.67 MHz / 4 and
3.58 MHz / 3), the sub-68000 fewer than 3.2 million more, the two SH-2s up
to 46 million instructions. So the first three cores are designed for
clarity and checkability, and the SH-2 for speed.

Rust has no stable stackful coroutine and the pinned toolchain (1.85) has
no guaranteed tail call. A native stack could not be serialised anyway.

---

## 2. The contract every core meets

### 2.1 Shape

A core is one struct in its chip crate: its scalars (ADR-0003 §2.2), its
identity data, and derived tables. It implements ADR-0002's `Master`.

```rust
pub struct M68000 {
    #[state(scalars)] pub st: M68000State,
    #[state(config)]  pub cfg: M68000Config,   // master id, clock period, rmw_writeback, …
}
impl Master for M68000 {
    type Inputs = M68000Inputs;                // levels as a sample would see them
    fn now(&self) -> u64;                      // the edge of the next phase (§2.2)
    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Self::Inputs, limit: Limit) -> Stop;
    fn skip_to(&mut self, edge: u64);
}
```

The main and the sub 68000 are the same type with different `cfg`.

### 2.2 The order inside one micro-op

For the 68000 and the Z80 a micro-op runs in this order. `pos` is state.

| `pos` | what happens | stop point? |
|---|---|---|
| `Pre` | only if the micro-op is flagged: take the pre-cycle sample (§2.3) | yes: its edge must be before the bound |
| | **action**: internal work. It sees every earlier result. It writes latches and registers and returns a `Cond`, which is stored. It never reads `inputs`, never calls the bus and never assigns `upc` | no |
| `Start` | build the request from the latches and call `bus.cycle`. `Posted`: return `Blocked`. `Granted` or `Done`: store what was returned; if the cycle kind has an in-cycle sample, mark it due | yes: `now` must be before the bound |
| `InCycle` | only if a sample is due: take it (§2.3) | yes: the sample's edge must be before the bound |
| `Finish` | unless the cycle came back `Done`: call `bus.finish`. `Pending`: return `Blocked` | yes |
| | **commit**, by status. Success: `now = end`; latch the data by the micro-op's kind; `seq += 1`; the next micro-op is the description's edge for the stored `Cond`. Fault: the fault transition of the core (§3) | no |

- The action runs exactly once, on the way from `Pre` to `Start`. A core
  resumed at `Start`, `InCycle` or `Finish` rebuilds the same request from
  its latches and reissues it with the same `seq`, as ADR-0002 §4.3
  requires.
- **A micro-op commits only after its in-cycle sample is taken.** A cycle
  that came back `Done` in one call has retired its *record*; the
  micro-op is still at `InCycle` and stops there if the sample's edge is
  not allowed.
- `now()` is the edge of the next phase: the pre-cycle sample at `Pre`,
  the request at `Start`, the due sample at `InCycle`.
- A micro-op with no bus cycle is internal time: the engine charges it and
  goes on. It needs no stop point unless it is flagged for a sample.
- The core re-reads `bus.until()` after every bus call.
- `seq` is a `u32` that wraps. Only equality with the record matters.

### 2.3 Samples

A core reads lines only at a sample, and at most once per edge. One sample
reads all of the core's inputs. `inputs` holds the levels a sample sees at
any edge before the bound. The filter and the edge count are the
receiving record's (ADR-0002 §6): per line a sample reads a `Received`,
which is the level, the edge since which it has stood, and `edge_id`. A
core stores only what it has sampled.

**Every sample has a state**, which is machine state:

```rust
pub enum SampleState { None, Due, Taken }
pub struct Sampled<I: Pod> { pub state: SampleState, pub edge: u64, pub seen: I }
```

- `Due`: the engine knows a sample is owed, and its edge if the edge is
  known. `Taken`: `seen` holds what it read. A sample that is `Taken` is
  never read again; it is cleared at commit.
- **A pre-cycle sample** is at the first edge of its micro-op.
- **An in-cycle sample** is declared in the composition's cycle-kind
  table with an **anchor**:
  - `FromGrant(n)`: n clocks after grant. Legal only if n is at or before
    the point where that cycle kind inserts wait states.
  - `FromEnd(n)`: n clocks before the cycle's actual `end`. This is the
    form for "the last T-state", which moves with every inserted wait.

  The bus places it with the `scale` arithmetic of ADR-0002 §9 and
  reports it in `Timing.sample` or `Cycle.sample`: `At(edge)`, or `Open`
  while the cycle is in an open wait and its `end` does not exist yet.
  For an internal micro-op the core places it with the same `scale`
  function from `top-time`.
- **`Open`** means the edge is not known. The core returns `Blocked`. On
  resume it calls `cycle` again with the same `seq`, which returns where
  the record stands (ADR-0002 §4.2), now with the edge.
- **Taking it**: the edge must be before the bound. The engine reads
  `inputs`, stores `seen` and `edge`, and sets `Taken`.
- **Order against the cycle's own effect.** A sample and an effect on one
  edge follow the instant law: the sample sees the state before. While a
  master's own effect at e has not been applied, no in-cycle sample of
  that master after e is allowed; the composition's `until` says so, and
  the core returns `Bound`. A cycle whose effect can change a line the
  calling master samples never comes back `Done` in one call.
- **`finish` acknowledges the sample.** The engine calls `finish` only
  with no sample due, so the composition records, at the first `finish`
  of a `seq`, that the sample of that cycle was consumed. The record
  holds that bit (ADR-0003 §3).

*Failing scenario (review 1).* A Z80 memory read is granted at 0. BUSREQ
is sampled at 3, the rising edge of the last T-state. A wait delays
completion to 7. Revision 1 took the in-cycle sample inside `Finish`. (a)
If `cycle` returned `Done` at once, `Finish` never ran and BUSREQ was
never sampled. (b) If it returned `Granted`, `Finish` sampled, got
`Pending`, returned, and on re-entry sampled again, by then perhaps a
different level. (c) With the wait, the last T-state is at 6, not 3, and
a sample at a fixed offset from grant read the wrong edge. Now: the
sample is its own position; it is `Taken` once and re-entry at `Finish`
sees that; a one-call `Done` leaves it due; and `FromEnd(1)` puts it on
the real last T-state.

**Edge-latched inputs are accepted by identity, not by a clear.** Revision
1 had the composition clear an edge latch at the first bus cycle of the
interrupt response.

*Failing scenario (review 1).* An NMI is accepted. Before the first cycle
of its response is granted, a second NMI edge arrives. Clearing the latch
at that grant erases the second edge. And a response cycle that comes
back `Posted` is reissued: as an acknowledgement it would fire more than
once, or not when it should.

The receiving record counts qualifying edges: `edge_id`, incremented once
per edge as the core would see it. A sample reads the count. The core
keeps `accepted`, the count it has acted on. An edge is pending iff
`seen.edge_id != accepted`. At the sample on which the core decides to
accept, it sets `accepted = seen.edge_id`. That happens once, in core
state, with no call and no clear. A second edge after that sample makes
the counts differ again. Reset sets `accepted` to the current count.
ADR-0002 r4 §6 carries `edge_id` in place of the boolean latch, as a
`u64` that does not wrap, and states that the receiver never writes its
record (§2.5).

### 2.4 Time

- After a bus cycle, `now = end`. The composition charged it at grant.
  The core never charges a bus cycle.
- For internal work the core calls `bus.charge(n)` with nominal clocks and
  adds the clocks returned. `n` is a `u16`; a longer run is charged in
  parts.
- The cost ratio and its remainder live in the composition's master record,
  because a cycle can be granted while the core is not running. At ratio
  1/1 `charge` is the identity and must compile to no division.
- A divider of the CPU's own clock that software can observe (the 68000's
  E clock) is a closed form of the edge count and a reset-time origin held
  in state. It is not stepped.

### 2.5 What this asks of ADR-0002

Revision 1 asked for four signature changes. The review's disposition and
what was done:

| asked in revision 1 | disposition | ADR-0002 r3 |
|---|---|---|
| `Bus::charge(nominal) -> u32` | add | `fn charge(&mut self, nominal: u16) -> u32`, with the width bound |
| `Bus::OBSERVED` and `Bus::probe` | accept as an optional hook | added, default no-op; stated to be a local yield that makes no cut (§9 here) |
| `sample: Option<u64>` in `Timing` and `Cycle` | necessary, insufficient | `sample: SampleAt` (`None`, `At`, `Open`), latched in the record with its consumption, with the anchor, inline and same-edge rules of §2.3 |
| generic `LineSink` on `Target::change` and `Device::advance` | an optimisation, not a requirement | not changed; `&mut dyn LineSink` stays (§19, item 3) |

**Four semantic items**, which revision 2 of this ADR listed as still
owed by ADR-0002. ADR-0002 r4 carries them. This ADR depends on each:

| owed in revision 2 | ADR-0002 r4 | used here |
|---|---|---|
| `Receiving` carries an edge count, not a boolean latch | §6: `edge_id`; the receiver never writes its record | §2.3, §4 |
| a receiving-record kind that passes a level only after two equal consecutive samples, for the 68000's `/IPL` | §6: `Filter::EqualSamples`, with `Received.since` | §3.4 |
| the exclusive debugger cut is the run target of its §7 and nothing else | §7.1: a stop request is a time; a pass that is not clean at it is provisional | §8, §9.1 |
| host events as change sources with a capacity bound | §3.6: a source whose frontier is the run target; capacity is identity | ADR-0003 §10 |

---

## 3. The 68000

**State** (`M68000State`, a `Pod`), from crates/top-m68000/src/state.rs §2.2:

| group | fields |
|---|---|
| architectural | `d[8]`, `a[8]`, the inactive stack pointer, `pc` (the next prefetch address, `AU`), `sr` |
| prefetch queue | `irc`, `ir`, `ird` |
| interrupts and trace | `int_pend`, `inl`, the level-7 fields of §3.4, `accepted`, `trace_pend` |
| run state | `Running`, `Stopped`, `Halted`, `InReset`; `in_group0` |
| continuation | `upc: u16`, `seg: u8`, `pos`, `cond`, `seq: u32`, the two sample states |
| latches | address out, data out, data in, four 32-bit temporaries, a counter (shift count, `MOVEM` mask) |
| fault record | access address, function code, read or write, instruction or not, `IRD` at the fault |
| time | `now`, the E-clock origin |

**Micro-op kinds** are the tokens of crates/top-m68000/src/lib.rs §6: `n` (idle, 2 clocks),
`np`, `nr`/`nR`, `nw`/`nW`, `ns`/`nS`, `nu`/`nU`, `nv`/`nV`, `ni`; plus
the two halves of the read-modify-write cycle (§3.1 item 3 of the spec),
the `RESET` pulse and `STOP` entry.

```rust
#[repr(C)]
pub struct Uop { pub kind: UopKind, pub flags: UopFlags, pub act: Act }   // u8, u8, u16
```

### 3.1 Success, fault and what each latches

Every micro-op with a bus cycle has two outcomes, and the description
gives an edge for each.

| where | condition | what happens |
|---|---|---|
| `Start` | a word or long access to an odd address | **no bus call.** The fault record is latched from the address and the micro-op's kind. The core goes to the Group 0 entry sequence |
| commit | `status` is ok | `now = end`; the data latch named by the kind is loaded; next micro-op by `Cond` |
| commit | `status` is a bus error | `now = end`; `seq += 1`. **No data latch is loaded and the prefetch queue is not moved.** The fault record is latched. Group 0 entry |
| commit, `Iack` kind | ok | the vector number is the cycle's data. The composition supplies it: the device's, or 24 + level where `/VPA` is wired |
| commit, `Iack` kind | bus error | vector 24, spurious interrupt (crates/top-m68000/src/lib.rs §11.3 item 1). Not a Group 0 fault |
| any fault while `in_group0` | — | `Halted`: a double fault (crates/top-m68000/src/group0.rs §6.2.4). Dormant; leaves by reset only |

*Failing scenario (review 3).* A target reports `/BERR` in the status of
`Done` or `finish`, which arrives after the action has run. Revision 1
had one commit: it latched the returned word into `IRC` and stepped to
the next micro-op, and only a redirect "from the action of the faulting
micro-op" could raise the exception, an action that had already run
before the bus answered.

- The 4-clock faulting access and the **54 clocks** after it are the
  boundary of the `SingleStepTests` corpus and of precise Moira
  (crates/top-m68000/src/engine.rs §6.2.3, `consensus` of that oracle lineage). An odd
  `MOVE.W (A0),D0` is 58 clocks. The table is gated on that, and labelled
  as agreement with that oracle. The silicon boundary (the manual prints
  50) is `unknown` and stays open.
- Which registers an instruction has already committed when it faults is
  `unknown` per form (the spec's new unknowns 4 and 10). The description
  marks **commit stages**: which micro-op writes which architectural
  register. A fault at a micro-op sees exactly the commits before it.
  The tables can express any answer and wait for one.

### 3.2 The prefetch queue, per operation

Revision 1 defined one prefetch: `IRC → IR`, a program read into `IRC`,
`AU += 2`. The spec has more than one (crates/top-m68000/src/engine.rs §3.2). A program read
is a micro-op with these flags, set per use in the description:

| flag | meaning |
|---|---|
| `ADDR_AU` or `ADDR_T` | the address is `AU`, or a target held in a temporary |
| `SHIFT` | `IRC → IR` before the read |
| `LOAD_IRC` | the word read is kept in `IRC`. Clear for a read whose word is discarded |
| `ADV` | `AU += 2` after the read |
| `LOAD_IRD` | `IR → IRD`, and decode. Set on the first micro-op of the next instruction |
| `INL` | latch `inl` from the pending level |
| `POLL` | the `[IPL]` decision (§3.4) |

- A refill after a control transfer is two program reads at `target` and
  `target + 2`, not necessarily adjacent: `JSR (An)` reads the target,
  writes the two halves of the return address, then reads `target + 2`
  (`consensus`); exception entry waits 2 clocks between them.
- An instruction that writes `SR` or `CCR` refills at `P + length` and
  `P + length + 2`. Whether the first of those words stays in the queue
  is `unknown` (MAME keeps it, Moira discards it). It is one flag,
  `LOAD_IRC`, on one micro-op, and the tables hold the spec's choice
  when there is one.
- Self-modifying code behaves as §3.2 of the spec describes with no
  special case, because the order of reads and writes is the order of
  the micro-ops.
- A long access is two micro-ops. Another master can take the bus between
  them.

### 3.3 Other rules

- `TAS` on memory is two cycles of kinds `RmwRead` and `RmwWrite`. The
  arbiter holds the bus between them. Whether the write reaches memory is
  `cfg.rmw_writeback` (crates/top-m68000/src/engine.rs §7.1).
- A cycle that never gets `/DTACK` is an open wait in the composition
  (ADR-0002 §4.1). It is not a core state.
- While another master holds the bus the core is `Blocked` on its next
  cycle. Idle micro-ops before that cycle still run.

### 3.4 Interrupt recognition

From crates/top-m68000/src/engine.rs §6.3 (`consensus` of FX68K and Moira; not measured on a
board). Four different things happen, on different enables.

1. **Recognition of a level** needs two equal consecutive clock samples.
   That is a kind of receiving record: `Filter::EqualSamples` (ADR-0002
   §6), clocked by the record and not by the core. The core sees, through
   `inputs`, that record's `Received`: the stable level (`level`), the
   edge since which it has been stable (`since`), and the count of rising
   edges into level 7 (`edge_id`, with the edge rule `Into(7)`).
2. **`int_pend`** is a per-clock recurrence in the hardware: set when the
   stable level exceeds the mask or on a rising edge into 7; otherwise
   cleared by a level-7 acknowledge or when the stable level is neither 7
   nor above the mask; the set wins when both fire. The core does not
   step it. It evaluates the same recurrence in closed form **at the
   `POLL` sample**, from the sampled values and three fields of its own:
   - stable level below 7: pending iff level > mask. No history enters.
   - stable level 7 and mask below 7: pending.
   - stable level 7 and mask 7: pending iff, since the last level-7
     acknowledge, there was a rising edge into 7 (`seen.edge_id !=
     accepted`) or the mask was below 7 at some clock while the level was
     already stably 7 (the edge at which the mask last rose to 7 is after
     the edge since which 7 has been stable, and after the acknowledge).
   The core keeps: `accepted`, the edge of the last level-7 acknowledge,
   and the edge at which the mask last became 7. No line is read outside
   the sample.
3. **`inl`**, the level copied into the acknowledge cycle, is latched on
   the `IRC → IR` strobe: the `INL` flag.
4. **The Group 1 decision** is made on a microcycle with `IRC → IR`: the
   `POLL` flag, at the class A, B or C position the spec's table gives.
   `IR → IRD` is a third enable, `LOAD_IRD`.

- The clock inside the microcycle at which `POLL` samples is a
  `placeholder`: its first edge. The corpus cannot see it (§16, Q1).
- Trace wins over a pending interrupt at an instruction's end; the
  interrupt is then taken after the trace entry's prefetch and before the
  trace handler's first instruction (crates/top-m68000/src/engine.rs §6.2.2).

*Failing scenarios (review 3).* (a) Level 7 pulses between two polls while
the mask is 7, then stays high, and the mask is lowered: a single "level-7
edge memory" bit either loses the edge or re-enters for ever. (b) A
multiply is interrupted during its trailing idles: with one `[IPL]` flag
tied to "the last micro-op" the sample lands on an idle, and the spec
puts it on the prefetch before them. (c) Trace and an interrupt pending
together.

### 3.5 Sample contracts

Revision 1 required one `[IPL]` sample on every instruction path. `STOP`
has none: its entry is two idles and no prefetch (crates/top-m68000/src/execute/control.rs §5.3.9,
`consensus`). Every path through a description entry declares one
**sample contract**, and the generator checks the path against it:

| contract | paths | samples |
|---|---|---|
| `Poll(class)` | ordinary instructions | exactly one `POLL`, on the micro-op the class names |
| `Stop` | `STOP` | none on entry. Then one per clock on the grid while `Stopped`, as a dormant state (§7) |
| `Entry(group)` | exception and interrupt entry | none until the handler's entry prefetch; the pending check of §3.4 before its first instruction |
| `Halt` | double fault | none. Reset only |
| `Reset` | the `RESET` instruction | the `POLL` of its final prefetch |

---

## 4. The Z80

**State** (`Z80State`), from crates/top-z80/src/state.rs §1.1: the registers and shadows,
`IX`, `IY`, `SP`, `PC`, `I`, `R`, `WZ`; `IFF1`, `IFF2`, `IM`; `Q` as the
byte the vectors use; `P`; the EI delay; the HALT latch; the prefix state;
`accepted` for NMI; then the continuation, latches and `now` as for the
68000.

**The micro-op is the M-cycle.** Kinds are the alphabet of crates/top-z80/src/engine.rs §9.1:
opcode fetch (4 T), operand fetch, memory read, memory write, I/O read and
write, internal operation, and the three interrupt responses. Each record
may carry extra T-states that extend the cycle.

**Rules.**

- Every M-cycle has one in-cycle sample, at the rising edge of its last
  T-state: `FromEnd(1)`. It reads BUSREQ (crates/top-z80/src/engine.rs §7.5). On the last
  M-cycle of an instruction the same sample reads INT and the NMI edge
  count (§7.3), so there is still one sample per edge. Wait states and
  the automatic T-states of I/O and acknowledge cycles lengthen the cycle
  and move the sample with its end.
- An M-cycle to private RAM comes back `Done` in one call. Its sample is
  still due and is taken at `InCycle` (§2.2). This keeps the common case
  at one bus call.
- Interrupts are honoured only at instruction boundaries. The prefix state
  and the EI delay are state and suppress acceptance as §5.4 and §7.3 of
  the spec say. NMI is accepted by edge identity (§2.3). While BUSACK is
  asserted a pending NMI edge stays pending (crates/top-z80/src/engine.rs §7.5); nothing
  clears it.
- `R` increments in the commit of each opcode fetch (§8).
- `DD` and `FD` set the prefix state and re-enter decode. Decode is a table
  of seven spaces of 256 entries (base, `CB`, `ED`, `DD`, `FD`, `DDCB`,
  `FDCB`). Where an indexed form differs from the `HL` form only in the
  register, both share a micro-program and the action reads the prefix
  state.
- HALT repeats a 4 T opcode fetch. Whether that state is dormant depends
  on where `PC` points (ADR-0002 §5.1).

---

## 5. Micro-program tables

### 5.1 The description

One description per CPU, in the chip crate. For each instruction form it
gives:

- a **form id**, never reused (ADR-0003 §6.2); the opcode pattern and its
  fields; sizes and addressing-mode masks;
- the micro-op sequence in the spec's own tokens, with the flags of §3.2;
- the action bound to each micro-op, by name and revision, and the
  `Cond` values that action can return;
- **every edge out of every micro-op**: `next`; `branch(cond) → label`;
  `loop(counter, max) → label`, a counted loop with its bound (16 for a
  `MOVEM` mask, 63 for a shift count); `exit(kind)` for each exception
  the micro-op can raise; `end`;
- the **commit stages** (§3.1) and the **sample contract** (§3.5);
- the totals the spec prints, as a constant or as a formula in the loop
  counters (for the 68000, clocks and `(reads/writes)`; for the Z80,
  T-states and M-cycles).

*Failing scenario (review 2).* In revision 1 an action could assign `upc`,
loop on an operand, or change a latch that the next branch reads. The
generator was said to check "every path through an entry", and it could
not know what the paths were: they were in hand-written Rust. Now an
action returns a `Cond` and the engine follows the description's edge
for it. The paths are data.

### 5.2 The generator

`tools/tablegen`, a host-side Rust program in the workspace, outside the
core layer, depending on no `top-*` crate. It writes Rust source into the
chip crate. The output is **checked in**. CI regenerates and requires an
identical file.

It refuses to emit unless all of this holds:

1. Every opcode has exactly one entry: all 65,536 for the 68000, all 7 ×
   256 for the Z80. Illegal, line-A, line-F and privileged cases are
   entries.
2. **Along every path, the ordered sequence** of bus kinds, sizes and
   strobes, function-code classes, and the index of each flagged sample
   equals the sequence in the **spec extract**: a machine-readable copy
   of the spec's per-instruction table, written by the spec's author and
   not by the core's (§17). A counted loop is checked as one iteration
   and a formula. The clocks and the read and write counts follow.
3. The validity conditions of ADR-0002 §3.1: a micro-op has at most one
   pre-cycle sample, one bus cycle and one in-cycle sample; a micro-op
   with no bus cycle lasts at least one clock.
4. Each path satisfies its sample contract.
5. Every action named is defined, every action defined is used, every
   `Cond` an action declares has an edge, and every loop has a bound.
6. Continuation digests are computed and checked against
   `actions.lock` and `continuations.lock` (ADR-0003 §6.2, §6.3).
7. The output is a pure function of the description.

*Failing scenario (review 2).* Swap the read and the write of an
instruction. Reverse the two halves of a `MOVEM`. Move the `[IPL]` flag
across an idle of the same length. Each keeps the clock total and the
read and write counts, and each passed revision 1's check 2, which
compared totals.

**What the generator does not check, and what does.** It cannot see what a
Rust action computes: which address, which data, which latch. Those are
checked at run time against an expectation that does not come from the
core: every transaction of every vector, by kind, address, function code,
strobes and value (§11). The static claim is about structure and order
only. Cases that totals and structure both miss are named as required
vectors: `MOVEM` with an empty mask and with all sixteen bits; the fetch
that a not-taken and a terminating `DBcc` discard; `TRAPV` taken.

**The composition's tables are checked where they are built.** A cycle
kind's sample anchor, its wait-insertion point and its effect offset are
composition data, not CPU data. The composition validates them at
construction: `grant < effect ≤ end`; a `FromGrant` sample at or before
the wait point; a `FromEnd` sample strictly after grant at every allowed
cost ratio; every sampled kind of every core covered.

### 5.3 Layout

| table | 68000 | Z80 |
|---|---|---|
| decode | `[u16; 65536]`: opcode → entry | `[[u16; 256]; 7]` |
| entry | form id; start `upc` of up to three segments: source address, destination address, execute | form id; start `upc` |
| micro-ops | `[Uop]`, 4 bytes each, contiguous per sequence | the same |
| edges | `(upc, Cond) → upc` | the same |
| ids | `upc` ↔ `(form id, segment, step)` | the same |

- Address-mode sequences are shared between instructions. A segment that
  ends continues at the next segment of the entry; the entry is a function
  of `IRD`, so only `upc` and `seg` are state.
- Register numbers come from `IRD` at run time. Tables are not expanded
  per register.
- **Actions are hand-written Rust**: one `match` over a dense
  `#[repr(u16)]` enum that the generator emits. The match has no wildcard
  arm, which a lint enforces, so a missing action does not compile and a
  new one cannot fall into a default.
- In memory a micro-position is `upc`. In a file it is a versioned
  continuation (ADR-0003 §6.2).

**Speed without a JIT.** A micro-op costs one table load, one jump for the
action, one edge lookup and the shared engine code. The stop-point logic
exists once per core, not once per instruction. The decode table is one
load per instruction. No function-pointer tables and no trait objects.

---

## 6. The SH-2

The unit is the instruction, executed at its EX stage.

**State** (`Sh2State`):

| group | fields |
|---|---|
| architectural | `r[16]`, `pc`, `pr`, `gbr`, `vbr`, `mach`, `macl`, `sr` |
| fetch queue | the opcodes already fetched ahead of EX, each with its address and whether its fetch was bus-silent |
| hazards | the register a load has not written back yet; when the multiplier is free; delay-slot pending and its target |
| continuation | class id, `step`, `seq`; access address and data latches; the pending write-back value and its destination |
| time ledgers | the instruction's start edge; whether its internal states are charged; the end of its last external cycle |
| cache | tags, the six LRU bits per entry, 4 KiB of data, `CCR` (`sh2-deep-dive.md` §5.1) |
| on-chip peripherals | FRT, WDT, DIVU, DMAC, INTC, BSC, SCI, UBC |
| run state, time | running, sleep, standby; `now` |

### 6.1 The step inside an instruction

Revision 1 kept `phase`, a count of the external accesses completed.

*Failing scenario (review 5).* `MAC.L @Rm+,@Rn+` posts its first external
read and the state is saved before the read completes. Zero accesses are
complete, and zero is also what a fresh instruction has. The restored
core re-enters the handler at the top: it applies the post-increment a
second time, and it passes the interrupt check again, where an interrupt
asserted in the meantime is now accepted in the middle of the
instruction.

`step` is an enumeration, not a count, and each class that can stop
inside itself declares the values it uses:

| `step` | meaning |
|---|---|
| `Idle` | between instructions. **The only step at which the interrupt sample is taken** and at which acceptance can begin |
| `Exec` | sampled and decoded; no register changed yet |
| `Acc(k, Ready)` | access k: its address and data are latched and **its register side effects are applied** (pre-decrement, post-increment). The request is not complete |
| `Acc(k, Done)` | access k is complete; a read's data is latched |
| `Wb` | a write-back is pending: its value and destination are latched |
| `Fill(b, Ready)`, `Fill(b, Done)` | fetch-queue refill, beat b |
| `Charge` | every access is done; the internal states are not yet charged |

- A transition applies its register effects and advances `step` with no
  stop point between the two. Stop points are exactly: before the sample
  at `Idle`, and before each `cycle` and `finish`.
- Re-entry dispatches on `step`. Nothing is inferred from a count.

**One instruction:**

1. `Idle`: if `now` is not before the bound, return. The bound is the
   smaller of the composition's and the next change of the core's own
   on-chip interrupt sources. Then the interrupt sample, one comparison
   against a flag recomputed when `SR` or the inputs change.
2. `Exec`: decode the opcode at the head of the fetch queue; one `match`.
3. **Each memory access**, classified by its address
   (`sh2-deep-dive.md` §5.2, `official` for the partitions):

   | class | what it is | phase? |
   |---|---|---|
   | cache hit | completes inside the core | none |
   | external | a line fill, a cache-through access, every store (the cache is write-through) | a stop point and a `bus.cycle` |
   | on-chip I/O | a peripheral register. The composition's table classifies it; it can wait on the external bus (`sh2-deep-dive.md` §7.3, `single-source`) | as the table says |
   | address array, data array, associative purge | operations on the cache's own RAM. Neither a hit nor a bus cycle; their data and LRU effects are `unknown` (U-0033 to U-0036) | none, with their own cost entries |
4. `Wb`, then the refill. A fetch that misses is an external cycle like
   any other, ordered after the memory access of the same slot (§3.2 of
   the deep dive). Fetches that a taken branch discards are still
   performed.
5. `Charge`, once.

**The fetch queue.** A fetch from the cache or from on-chip memory is 32
bits. On a longword boundary it yields two opcodes: one fetch, and a
second stage that produces no bus cycle and does not contend with a
memory access (`official`, hardware manual §7.4.2–7.4.3 as cited in
`sh2-deep-dive.md` §3.2). A word-aligned instruction does a real fetch.
Each queue entry records which it was, because the cost rules differ.

### 6.2 Who pays for what

Each state of an instruction is paid for exactly once, by one owner.

| time | owner | when |
|---|---|---|
| an external cycle, waits included | the composition | at grant. The core sets `now = end` and adds nothing |
| the instruction's issued internal states and hazard stalls | the core, through `charge` | once, at `Charge` |
| states the manual says overlap an external access (IF against MA) | nobody | they are a column of the cost table, subtracted before `charge` |

- A request's time is the core's `now` at that step. After an external
  cycle that is the cycle's `end`.

*Failing scenario (review 5).* A cache-through load is followed, in the
same slot, by a fetch that misses. Issuing both at the instruction's
start time puts two cycles of one master on the bus at once. Charging
the table's memory-access states and then also taking `end` pays for the
load twice. Now the fetch is requested at the load's `end`, and the
table's entry for an external access is zero.

- **Cost rules** (issued states, IF against MA, load-use, multiplier
  contention, acceptance time) are tables from the SH-2 spec. Several are
  `unknown` today: U-0026, U-0027, U-0028, U-0045.
- **Pre-decoded lines.** Each cache line has a derived array of decoded
  instructions. A fill, a write to the cache RAM or a state restore marks
  the affected predecode stale. The next instruction fetch from the line
  rebuilds it. Already fetched opcodes keep their decoded entries. Code run
  outside the cache is decoded through a 65,536-entry table.
- **Skipping LRU updates.** A fetch from the line of the previous fetch may
  skip the tag compare and the LRU update only while no other access has
  touched that cache entry since. A data access to the same entry clears
  the shortcut.
- **On-chip peripherals** are devices on the nominal clock, advanced to
  `now` when touched. Their next interrupt change is part of the bound of
  step 1.

### 6.3 The fold is not qualified without an independent reference

No SH-2 single-step vectors with timing exist (`sh2-deep-dive.md` §10.1).

**The stage reference.** A slow model that steps the five stages of the
programming manual §7 state by state. It is written from the SH-2 spec
and the manuals by an author of a different model family from the fold's,
who does not read the fold. It lives outside the core layer.

**The gate.** Until the reference exists and the comparison below passes,
the fold is **experimental**: P2 may build and time it, and nothing may
depend on its correctness. No composition ships it, no accuracy claim
cites it, and its timing is not an oracle for anything.

**What is compared**, at every instruction boundary of both models:

- architectural registers and `SR`;
- cache tags, data and LRU bits;
- at which boundary, and at what time, each interrupt is accepted;
- the timed external streams and the per-resource conflict streams of
  ADR-0002 §7.

*Failing scenario (review 5).* A cached `ADD` computes a wrong sum. It
touches no bus. The external stream of the fast core equals the
reference's until the wrong value reaches an address or a store, which
may be never within the test. Revision 1 compared event streams only.

**Required cases:** code that modifies an instruction in a cached line;
the other SH-2 writing to memory a cached line covers; a delayed branch
with its slot; a timer compare that falls inside a cache miss; `MAC` with
its two reads, cut and restored between them.

**Unknowns stay open.** Where hardware behaviour is `unknown`, the
reference and the fold both take a `Sh2Hypotheses` value, which is
machine identity, selecting among the candidate behaviours listed in the
unknown's file. The comparison runs under each. Agreement shows that the
fold equals the reference's reading under that hypothesis. It does not
choose one, and it cannot check the reading itself.

### 6.4 The pair loop

```rust
// top-core, module x32
pub struct Sh2Pair { pub cpu: [Sh7604; 2] }
impl Sh2Pair {
    pub fn run<B: PairBus>(&mut self, bus: &mut B, inputs: &[Sh2Inputs; 2],
                           limit: [Limit; 2]) -> [Stop; 2];
}
```

- It runs the CPU that is behind until its next phase is not allowed, then
  the other. A hand-over is an index flip.
- It is an implementation of ADR-0002 §3.5 for two masters. It may
  specialise control flow. It may not assume who influences whom: each
  bound it computes comes from the active resource table, so the exact
  table makes it step in global time order.
- The chip crate knows nothing of the pair.
- The 68000 and Z80 get the same treatment in the Mega Drive island.

---

## 7. Steps, samples and dormant states per core

This is the list ADR-0002 §14 asks for.

| core | step | stop points | samples | shortest step |
|---|---|---|---|---|
| 68000 | micro-op | before each bus cycle and its `finish`; before `POLL` | by sample contract (§3.5): one `POLL` per ordinary instruction; every clock while stopped | 2 clocks (`n`) |
| Z80 | M-cycle | before each bus cycle, its in-cycle sample and its `finish` | last T-state of every M-cycle, `FromEnd(1)` | 3 T, or 1 T if an internal run is its own cycle (§16, Q3) |
| SH-2 | instruction, split at external accesses | before the sample at `Idle`; before each external cycle and its `finish` | at `Idle` only | 1 state |

`grant < effect ≤ end` and the sample anchors are the composition's table,
validated at its construction (§5.2). The generator checks the rest.

**Dormant states.** Each needs the proof of ADR-0002 §5.1: no bus cycle
until an input changes, a fixed sampling grid, and a closed form shown
equal to stepping by a test.

| core | state | dormant? | closed form and wake |
|---|---|---|---|
| 68000 | `STOP` | yes | nothing changes but time; the grid is every clock; wake on a pending interrupt or reset. On the Mega Drive `STOP #$2700` wakes only on reset (crates/top-m68000/src/engine.rs §7.3) |
| 68000 | halted after a double fault | yes | wake on reset only (§6.2.4) |
| 68000 | held in reset | yes | — |
| 68000 | waiting for `/DTACK` | no | an open wait of the composition |
| 68000 | `RESET` instruction | no | 128 idle clocks and a line transaction |
| Z80 | reset, BUSACK, HALT in `$0000`–`$3FFF` | yes | as ADR-0002 §5.1 |
| Z80 | HALT elsewhere | no | each dummy fetch is a real cycle |
| SH-2 | `SLEEP` | yes | CPU state constant; peripherals run as devices; wake on interrupt or reset |
| SH-2 | standby | yes | peripherals stopped too; wake on NMI or reset |
| SH-2 | DIVU busy | no | a timed response of an on-chip device |

Hold engines (VDP DMA, the SH-2 DMAC, CDC DMA) and the SVP's DSP are
masters too. Their forms belong to their chip specs (§16, Q8).

---

## 8. Static composition

```rust
pub trait Composition: 'static {
    type Machine: Stateful;                       // chips, records, arbiters, lines
    fn table(kind: TableKind) -> &'static ResourceTable;   // Fast | Exact | Audit
}
pub struct Md; pub struct Md32x; pub struct MdCd; pub struct Md32xCd;

pub struct System<C: Composition> { /* machine: Synced<C::Machine>, identity, derived */ }
impl<C: Composition> System<C> {
    pub fn run_until<X: Exec>(&mut self, x: &mut X, target: Time) -> RunOutcome;
}

pub trait Exec { type Obs: Observer; const STEPPED: bool; fn table_kind(&self) -> TableKind; }
pub struct Play;                 // no observer, no step limit, the fast table as a constant
pub struct Inspect<O: Observer>  // observer, step limit honoured, table chosen per run
    { pub obs: O, pub table: TableKind, pub steps: u32, pub resume: ResumeSet }
```

- **Islands.** A machine is built from three islands, each a struct with
  its own hand-written loop: Mega Drive, Mega CD, 32X. An island's loop is
  generic over an extension parameter through which it reaches the others:
  `MdIsland::run<E: MdExt>`. For a plain Mega Drive `E` is a type whose
  methods are empty, so absent hardware costs nothing. Cross-island calls
  are static.
- **Type parameters are for three things:** the composition, `Exec`, and
  the island extension. Region, board revision, chip variant (YM2612 or
  YM3438, VDP revision) and mapper are identity data or an enum matched in
  decode.
- **Family crate (`top-md`).** Following the `#1113`/`#1120`/`#1121` family
  extraction pattern, `crates/top-md` owns the Mega Drive / Genesis units
  that need no kernel item: address decode (`decode`: target mapping, lane
  helpers, frozen `Pod` wire tags for `Target`, and PBC host decode), the
  console straps with the open TMSS firmware (`board`) and the Power Base
  Converter (`pbc`). Their unit tests run directly via
  `cargo test -p top-md --lib`. `top-core::md` forwards those items and
  retains `MdIsland`, `BoardState`, `System<Md>`, `Composition`, effects,
  and scheduler grants. `top-md` depends on foundation, chip and shared
  hardware crates, never on `top-core`, `top-session`, `top-runtime`, or
  `top-content`.
- **Two shipped copies of the hot code per composition.** `Inspect<O>` is
  one specialisation per concrete `O`. So a shipped binary instantiates
  `Inspect` with exactly one observer type: `Mux`, in `top-probe`, a
  struct holding the built-in observers of §9 with an enable flag each.
  Other observer types are for test crates. The code-size job counts the
  instantiations.

  *Amendment (2026-12-22).* `Mux` serves the Mega Drive. Every other
  family debugger ships its own observer, still exactly one per
  composition, so the two-copies budget holds. `INSPECT_OBSERVERS` in
  `tools/arch_lint.py` names each observer and the files that may use it.
- **No `dyn` in the core layer** except for items in an allowlist with a
  reason each. A lint is to enforce it (§17); it does not today. Expected
  entries: the frame, audio and effect sinks, called a few times per
  frame; and `LineSink` at `Target::change` and `Device::advance`, called
  once per line transition (§19, item 3). `CoreSession` (ADR-0006) is
  above the core layer.

  *Amendment (2026-12-22).* The allowlist also takes media providers
  (one call per disc frame, audio frame or data-port byte), debugger
  views and the callbacks of observed runs, none of which Play calls per
  bus cycle. A callback (`Fn`, `FnMut`) or a trait with a common name is
  allowed per file, in `DYN_SITES`. Entries marked #1919 do run on a hot
  path. They are debt, not permission.
- **`Play` and `Inspect` share the state type.** A session switches
  between them at any cut: attaching a debugger does not reload anything.
- **Exact mode** is `Inspect` with `TableKind::Exact` and `steps = 1`. It
  is the same loop and the same cores (ADR-0002 §7). Under `Play` the
  table is a constant and its lookups fold away.
- **Every state a run leaves is a canonical cut at a run target:** the
  target it was given, or an earlier target that a stop request set and
  the replay of §9.1 reached. The discovery pass of §9.1 is not such a
  state when it is not clean: it is provisional (ADR-0002 §7.1), nothing
  reads it, and the replay replaces it. There is no third kind.
- **Chip crates stay independent.** They depend on `top-time`,
  `top-state`, `top-bus`. `top-core` monomorphises them into each system,
  which is where cross-crate inlining happens.

  *Amendment (2026-12-24).* A crate declares its layer under
  `[package.metadata.top-arch]`: `library`, `chip`, `family` or `machine`.
  A `library` is shared, pure code below the chips: data formats, parsers,
  decoders, arithmetic. It owns no clock or time domain, implements no bus,
  takes no observer or tap, and names no chip, family or machine. It may
  define plain state types that a chip embeds in its own saved state. It is
  in the core layer, so §10 applies to it.

  A library may depend on the foundation crates (`top-time`, `top-state`,
  `top-bus`, `top-cheats`) and on other libraries, and on nothing else. A
  chip may depend on the foundation and on libraries. Families and machines
  may depend on libraries too. This replaces the shorter list above, and
  its restatements in ADR-0005 and ADR-0007.

  Chips still never depend on each other. A chip that contains another chip
  (a sound chip hosting a CPU core, a processor built on another
  processor's core) is not covered, on purpose: the family composes the
  two, or the shared part moves into a library. `tools/arch_lint.py`
  enforces the dependencies and the core-layer source rules; review checks
  the rest of the definition.

  *Amendment (2026-12-24, later the same day, #3112).* There is a fifth layer,
  `os`: a re-implemented operating environment. An `os` crate depends on the
  foundation and on libraries, and on another `os` crate only when it lists it
  under `contains`. It names no chip, family or machine, and only a machine may
  name it.

---

## 9. Observation and stopping

```rust
// top-bus
pub trait Bus {
    const OBSERVED: bool = false;
    fn probe(&mut self, _ev: &ProbeEvent) {}
    // … cycle, finish, until, charge
}
pub enum ProbeEvent {
    Insn   { master: MasterId, pc: u32, at: u64 },             // before the first phase of an instruction
    Before { master: MasterId, addr: u32, kind: CycleKind, at: u64 },             // before a request is first issued
    After  { master: MasterId, addr: u32, data: u32, kind: CycleKind, at: u64 },  // an effect has been applied
    Accept { master: MasterId, kind: InputKind, at: u64 },     // interrupt, reset, dormant, wake
}
pub trait Observer {
    const ENABLED: bool;
    fn event(&mut self, m: MasterId, ev: &Event);              // ADR-0002 §7 streams
    fn apply(&mut self, r: ResourceId, ev: &Apply);
    fn probe(&mut self, ev: &ProbeEvent, resumed: bool) -> Flow;   // Continue | Stop(reason)
}
```

- **Zero cost when disabled.** Every hook site in a core is
  `if B::OBSERVED { bus.probe(&..) }`, and in a composition
  `if X::Obs::ENABLED { .. }`. The event is built inside the `if`. Under
  `Play` both constants are false and the code is not generated. A lint
  is to reject a hook call outside such a guard (§17), and §12 checks the
  generated code.

  *Amendment (2026-12-22).* `X::STEPPED` is a guard too: it is also false
  under `Play`, and a composition stops on it at an instruction boundary.
  Under `||`, each side needs a guard. A function whose signature names
  `ProbeEvent` converts or forwards an event and is exempt. The guard
  belongs where the event is first built and where it reaches a hook.
- **A probe cannot change the machine.** It receives values. Writes go
  through host events and the integrity gate (ADR-0006 §1.6). A debugger
  reads memory and registers through side-effect-free peeks, never
  through a bus cycle.
- Shadow data an observer keeps (coverage, uninitialised-read maps) is
  the observer's, not machine state.

### 9.1 A stop is a request; the cut is made by replay

Revision 1: when an observer answered `Stop`, the bus lowered the calling
core's bound, the core returned, and "the loop first brings every other
master and device to the time of the phase that stopped".

*Failing scenario (review 4).* Masters A and B do not influence each
other, so the fast table lets A run ahead. A has executed a private phase
at 90 when B's instruction probe fires at 40. The cut at 40 is the state
after every phase before 40 and before any phase at or after it (ADR-0002
§7). A is past it and cannot be brought *forward* to it. The same is true
of a phase A executed at 40 itself, before B's probe at 40 was reached.

**Rule.** Lowering a bound is a local yield. It never makes a cut. The
cut is always the canonical cut at a run target, made as follows.

1. **Anchor.** An `Inspect` run with any probe armed that can answer
   `Stop` starts by saving a slot (ADR-0003 §4). A run that only traces
   saves nothing.
2. **Discovery.** The run proceeds in its normal order. When a probe
   answers `Stop`, the composition computes the request's cut time T and
   lowers the run target to it; the run continues until every frontier
   has reached T. An earlier request found on the way replaces it. Output
   and observer records produced by this pass are provisional.
3. **Replay.** If there was a request, the session loads the anchor and
   runs to target T with stop answers ignored. That run ends at the
   canonical cut at T by ADR-0002 §7, with nothing new to prove. The
   provisional output is discarded and replaced (ADR-0003 §10); observer
   records are matched by `(time, source, ordinal)` and not duplicated.
4. **Report.** Every request whose cut time is T, in the tie order of
   ADR-0002 §8.

The replay may be skipped when the discovery pass is clean at T
(ADR-0002 §7.1, rule 3): no master has executed a phase at or after T, no
change at or after T has been applied, and no device or dormant master
has been taken beyond T. A single core on the rig of §11 always
qualifies.

**The cut time of a request:**

| event | T | state at the cut |
|---|---|---|
| `Insn`, `Before` | the event's own edge | the instruction, or the access, has not started. A read-to-clear register is untouched |
| `After`, `Accept` | the first reference tick after the event's time | the effect is applied, once. The read's data is retained in its record; the register is cleared |

So a breakpoint is before, a watchpoint on a value is after, and they are
different cuts.

**Resuming.** The session passes the report back as `Inspect::resume`. A
probe event equal to an entry of it (same master, same kind, same edge) is
delivered with `resumed = true` and its `Stop` is ignored. Time only
moves forward, so the entry cannot match twice, and continuing from a
breakpoint executes the instruction under it.

**Cost.** One slot save per run while a stopping probe is armed, and one
load and a partial replay per stop. Single-stepping pays that per step:
microseconds on a Mega Drive, up to about a millisecond on 32X CD
(`estimate`, from ADR-0003 §11). `Play` is not affected and keeps its
batching.

**What sits on observation:** breakpoints, watchpoints, traces, the
code/data log, the lockstep streams, the hardware linter, and the vector
harness (§11).

---

## 10. Unsafe, floats and panics

- Every core-layer crate keeps `#![forbid(unsafe_code)]`. An interpreter
  needs none. No exception is requested.
- **Bounds checks stay.** Tables that are indexed on the SH-2's hot path
  have power-of-two sizes and masked indices, so the compiler removes the
  check. Elsewhere the check costs a predictable branch. `get_unchecked`
  is unavailable by construction.
- **No floats.** `clippy::float_arithmetic` is denied in core-layer
  crates. A lint in `arch_lint` that rejects `f32` and `f64` there is a
  follow-up (§17); it does not exist today.

  *Amendment (§10, test-only analytical oracles):* `f32` and `f64` are
  permitted in `#[cfg(test)]` code inside core-layer crates as analytical
  reference oracles (for example DFT, filter-response, or sine-reference
  checks in unit tests). Shipped core-layer code remains strictly
  float-free; `arch_lint` exempts only items and modules gated by
  `#[cfg(test)]` or `#![cfg(test)]`.
- **No panic is reachable from guest data.** Arithmetic that can wrap says
  so (`wrapping_*`); tests run with overflow checks on. Each core is fuzzed
  with random opcodes, memory and inputs on the rig; a panic is a bug. A
  table index loaded from a state is range-checked by the load (ADR-0003
  §2.2).
- **No allocation** in `run`. No recursion.
- **Dispatch** is a `match` on a dense enum. Tables of function pointers
  are not used on a hot path.
- Vectorisation is whatever the compiler does with safe code.

---

## 11. Single-step vectors and the test rig

**Where.** A crate `top-vectors`, with `std`, outside the core layer,
depending on the chip crates. Chip crates cannot carry the JSON
dependency: `arch_lint` counts dev-dependencies. The vector corpora are
not in the repository. They are fetched at a pinned commit and checked
against a manifest of hashes kept in `corpus/`.

```rust
pub struct Rig<M: Master + Stateful> { pub core: M, pub bus: TestBus }
pub struct TestBus { /* Stateful: arbiter, sparse memory, transaction record,
                        receiving records, cost remainder.
                        Not state: the log, the script, the stop flag */ }
impl Bus for TestBus { const OBSERVED: bool = true; /* … */ }
pub enum SplitPlan { Straight, EveryStopPoint(u64), Random(u64) }
pub fn run_vector<M: Master + Stateful>(v: &Vector, plan: SplitPlan) -> Verdict;
```

**The unit that is saved and restored is the rig, not the core.**

*Failing scenario (review 6).* A core is saved after the effect of a
read-to-clear access and before its `finish`. Revision 1 restored a fresh
core and kept the old bus: the record with the retained data was still
there, so a core that had failed to save its part would pass. Rebuilding
an empty bus instead loses the record, and the reissued request reads the
register a second time. Neither tests the contract.

- `TestBus` is a minimal composition and is `Stateful`: its arbiter, its
  memory, its transaction record with the retained data and status, its
  receiving records and its cost remainder are saved with the core and
  restored into a **fresh pair**. The comparison is with the
  uninterrupted run.
- The log is the oracle and is never restored. A transaction that
  happens twice appears in it twice.
- Memory is the vector's sparse map. **An unlisted address is a failure,
  except** where the corpus's own manifest marks a class of access as not
  recorded (a dummy read, a refresh address) or a trace field as "don't
  care". Those exceptions are data, per corpus, each with its reason.
- `charge` is the identity. `until` is unbounded, except as a split plan
  or a probe lowers it.

**How a vector ends.** Revision 1 ended every vector at the next `Insn`
probe. Some never reach one. A vector ends at the first of: the next
`Insn`; an `Accept` of a dormant state (`STOP`, a Z80 HALT, SH-2 `SLEEP`);
`Halted` after a double fault; for an exception entry, the `Insn` of the
handler's first instruction; or the vector's own clock limit, which is a
failure.

**Three runs per vector.** The results must be identical.

1. **Straight.**
2. **Every stop point.** A seeded script drives each cycle through a
   legal history, in time order, with bounded repeats: one-call `Done`;
   `Posted` up to three times, then `Granted`; `Granted`, then `Pending`
   up to three times; an open wait that a later change readies; a bus
   error at `finish`; a reset during `Posted` and during an open wait.
   Sample edges are cut before, on and after. At every return the
   harness encodes the rig (ADR-0003, positional), builds a fresh rig,
   decodes into it and continues. This checks resumability at each stop
   point, that an action runs once, that a sample is taken once, and
   that a reissue uses the same `seq`.
3. **Random bounds.** `until` is lowered at random edges. This is split
   invariance for a single core.

**Per CPU.**

| | 68000 | Z80 | SH-2 |
|---|---|---|---|
| corpus | `SingleStepTests/m68000@64b2531`, 127 files, generated from MAME | `SingleStepTests/z80@ebe1875`, 1,604 files, derived from ares | none public with timing |
| what a pass shows | agreement with that one oracle lineage: `single-source` | the same | — |
| setup | `IRD` and `IRC` from the vector's prefetch; `pc` is the opcode address + 4 (crates/top-m68000/src/lib.rs §11.1) | all of §1.1 of the spec, with the byte form of `q` (crates/top-z80/src/lib.rs T-1) | registers, fetch queue, hazards, the cache lines used |
| compared | registers, memory, and every transaction: kind, address, function code, strobes, value; total clocks | registers, memory, ports, and the `cycles` array, per T-state | registers, memory, cache state, external cycles with their clocks, total states |
| quarantine | `TAS`, `TRAPV`, as a data file with the reason (crates/top-m68000/src/lib.rs §11.1) | none | — |
| not covered | interrupts, `STOP` wake, wait states, bus arbitration, bus errors, multi-instruction prefetch (crates/top-m68000/src/lib.rs §11.3) | interrupts, HALT exit, BUSREQ (crates/top-z80/src/lib.rs T-3) | — |

- A passing public vector is agreement with one generator. Each suite
  inherits a single lineage, so it supports a `single-source` label and
  no more. A `consensus` label needs evidence that does not descend from
  that generator.
- **Z80 per-T rows are verified, not assumed.** The harness expands each
  M-cycle to T-state rows by a template per kind, taken from the spec.
  Specific checks against the corpus's actual rows: the refresh address
  and its 7-bit `R` mask and the data shown during refresh; the operand
  fetch of `DDCB` and `FDCB` forms, which is not an M1; and the position
  of the last T-state on cycles extended by automatic or inserted
  T-states.
- What the public vectors do not cover is written in the same schema and
  run by the same runner. Those vectors carry an `inputs` track (line
  levels by edge), a `waits` track (extra clocks per cycle) and a
  `status` track (bus errors).
- **SH-2 vectors are ours.** Sources: hand cases computed from the manuals;
  the stage-level reference of §6.3; and, for results only, the SH-4 set
  filtered as `sh2-deep-dive.md` §10.2 (a) describes. Each vector records
  its source and confidence. A vector generated by our own reference is
  tagged as agreeing with our reading, nothing more.
- **The harness is tested with two wrong cores first:** one that swaps the
  bus order of `JSR`, one that samples BUSREQ again after `Pending`. Both
  must fail, and the report must name the offending edge.
- A vector failure never bends the core to the vector. A disagreement
  between a vector and the spec goes to the spec's divergences.

---

## 12. Performance tracking

Each core is measured alone and in its composition by ADR-0002 §10. Same
manifest rules, same timing protocol: totals as two integers, median of
nine, a stated tolerance, one rerun.

**The rig of §11 is a correctness oracle and is not timed.** Its sparse
memory and its log would be most of the time. A core alone is timed on a
`BenchBus`: flat memory, no log, the `Play` policy.

**Workloads** are our own synthetic programs, in the repository: per CPU a
register-only loop, a memory copy, a mix weighted toward multiply, divide
and shifts (the operand-dependent loops), a run with wait states that
splits cycles, and an interrupt storm; for the SH-2 also a loop that
always hits the cache, one that always misses, a store loop, and the two
CPUs alternating on every access.

| metric | kind | gate |
|---|---|---|
| instructions, micro-ops, bus cycles, samples, stops by cause | deterministic | exact match with the baseline of the manifest; equal across architectures and build profiles |
| host instructions retired per guest step, where the runner exposes counters | near-deterministic | tracked; a gate once E15.1 has its noise |
| ns per 68000 micro-op | timing | budget 30.0 (`placeholder`) |
| ns per Z80 M-cycle | timing | budget 25.0 (`placeholder`) |
| ns per SH-2 instruction with all accesses hitting the cache | timing | budget 8.0 (`placeholder`) |
| ns per SH-2 external cycle in the pair loop | timing | budget 60.0 (`placeholder`) |
| host ns per emulated second, per workload, in the real composition | timing | tracked against the baseline of the same runner |
| end to end: 1× play, an eight-frame replay, on x86-64 and on ARM64 under sustained load | timing | p50, p99 and worst frame; feeds ADR-0003 §11's gate |
| code size of each system instantiation | deterministic per toolchain | tracked |

**What the budgets do and do not show** (`estimate`; the review's
arithmetic, checked):

- Two million 68000 micro-ops at 30 ns are 60 ms of host time per
  emulated second, per such CPU, before the second 68000, the Z80 and
  every device.
- Two SH-2s at 16 million instructions per second each and 8 ns are 256
  ms per emulated second, before any external access.
- So 1× play without a JIT stays plausible on the P1 host.
- At five advances per displayed frame (one retained, four speculative)
  that SH-2 term alone is 1.28 host seconds per displayed second. **The
  budgets do not qualify speculation on 32X, and they do not qualify
  modest ARM hardware.** ADR-0003 §11 allows a 32X CD advance 3.18 ms at
  that depth; the SH-2 pair alone needs 4.27 ms of a 16.67 ms frame at
  1×.
- The budgets are design targets, not measurements. P2 and P4 replace
  each with a measured baseline. A timing is never a statement about a
  device.

**Observation cost, measured so that it means something.**

- `Play` against a **hooks-removed build** (a test-only configuration in
  which every hook site is compiled out): the deterministic counters are
  equal, the host instructions per guest step and the code size are equal
  within the runner's noise, and the `Play` object contains no
  construction of a `ProbeEvent` and no call through an observer. This
  is the check that "zero cost when disabled" is true.
- `Play` against `PlayHooked`, a test-only policy with `Play`'s loop,
  table and step limit and a null observer: this difference is the cost
  of the hooks.
- `Play` against `Inspect<Mux>` with everything disabled: this is the
  cost of the `Inspect` *policy* (observer, step limit, table chosen at
  run time) together. Revision 1 called it "the cost of being
  observable"; it is not, because the loop and table policy change too.

P2 also measures this SH-2 form against an equivalent C++ kernel on
ARM64, the comparison ADR-0001 kept as a tripwire.

> **Retired 2026-12-23** ([issue #185](https://github.com/Tower-of-Power/topemu/issues/185)),
> decided by the architecture guardian. No ARM64 result was
> recorded. The Rust SH-2 core in `crates/top-sh7604` is the production core,
> so the P2 spike no longer informs a choice of language. Speed is tracked
> by instruction budgets and the performance census. The mention of the C++
> comparison in §17 is retired with it. The rest of §12 stands.

---

## 13. Acceptance tests

1. Generator checks pass (§5.2). A table edited by hand fails CI. A
   description with a read and write swapped, a `MOVEM` reversed, or a
   `POLL` moved across an idle is refused.
2. The harness rejects the two wrong cores of §11.
3. Public vectors pass in all three runs (§11), with the quarantine list
   and the corpus's declared exceptions the only exclusions.
4. The vectors the public sets lack: crates/top-m68000/src/lib.rs §11.3 items 1 to 9;
   crates/top-z80/src/lib.rs T-3 items 1 to 8. Among them, by name: a bus error reported at
   `finish`; a spurious `Iack`; a double fault during Group 0 stacking; an
   odd `MOVE.W` at 4 + 54 clocks; `JSR (An)`; level 7 pulsed while masked,
   then the mask lowered with the level held; a multiply interrupted in
   its trailing idles; trace with a pending interrupt; `MOVEM` with an
   empty and a full mask; a discarded `DBcc` fetch; `TRAPV` taken.
5. **In-cycle samples.** A cut before, on and after the sample edge; an
   effect earlier than the sample and one on the same edge; `Pending`
   returned three times; a one-call `Done`; a wait that moves the last
   T-state; an open wait. The sample is taken once, at the right edge.
6. **Edge identity.** A second NMI between acceptance and the grant of
   the first response cycle is taken after the first handler's first
   instruction. A `Posted` response cycle reissued three times accepts
   once.
7. **Dormancy.** Stepped against skipped, for every dormant row of §7:
   state hash, time and wake edge equal, with the wake on each side of a
   grid point and exactly on it.
8. **Reset** during `Posted`, during an open wait, and between grant and
   effect (ADR-0002 §11, test 8), per core.
9. **`Play` equals `Inspect`** with the fast table: state hashes at every
   cut, frames and audio.
10. **Stops** (§9.1). A leader at 90 and a breakpoint at 40: the reported
    state equals a run to target 40. Two masters with phases on one edge.
    Attach at a cut, then stop. A before-breakpoint and an after-
    watchpoint on one read-to-clear register: untouched in the first,
    cleared once in the second. Two same-edge writes to a watched
    address. Resume from a breakpoint makes progress.
11. **The pair loop** under the fast table against the exact table
    (lockstep), with the two CPUs alternating on every access.
12. **SH-2 fold** against the independent stage reference (§6.3), with
    its required cases, under each hypothesis.
13. **SH-2 restore inside an instruction**, at every `step` of `MAC`,
    `TAS`, `RTE`, `TRAPA` and exception entry: no register effect twice,
    no interrupt accepted outside `Idle`.
14. **Fuzz**: no panic, and the three runs agree on random programs.
15. **Determinism** across x86-64 and ARM64, debug and release.
16. **Lints**, once they exist (§17): no unguarded hook, no `dyn` off the
    allowlist, no float, no wildcard arm in an action match.
17. The §12 metrics from the first core onward.

P4 (Fable review §6, R5) is tests 1 to 5 and 7 for the 68000, with the
operand-dependent and wait-split workloads of §12 timed in a real
composition. It comes before any composition depends on the form.

---

## 14. Consequences and known risks

- Every instruction of the 68000 and the Z80 is written three times: as a
  sequence with its edges in the description, as actions in Rust, and as
  a row of the spec extract. The generator compares the first with the
  third; vectors check the second.
- The micro-op engine is perhaps half the speed of a run-to-completion
  interpreter (Fable review §2.5, `estimate`). At these clock rates that
  is a few per cent of a host core.
- **The SH-2 form may not be fast enough for speculation** (§12). If P2
  confirms the estimate, run-ahead on 32X is off, or the form is
  reopened. This ADR does not resolve that.
- The SH-2's accuracy rests on a fold that no public vector set can check.
  The stage reference is independent of the fold and shares our reading
  of the manual; hardware evidence is the only thing that can correct
  the reading. Until the reference exists the fold is experimental.
- Every Z80 M-cycle has a sample position of its own. A private cycle
  still takes one bus call.
- A debugger stop costs a slot load and a replay. Stepping one instruction
  at a time on 32X CD may be visibly slower than free running.
- Two shipped instantiations of four compositions is eight copies of the
  hot code. The size is unmeasured.
- Hand-written merged loops are where a scheduling bug would hide.
  Lockstep against the exact table checks them, because the exact table
  forces the same loop into global order; an error that both tables share
  stays invisible (ADR-0002 §12).
- Observation through the bus type means a core cannot be observed without
  a bus that opts in. That is intended.
- ADR-0002 r3 carries three of the four signature changes and its r4 the
  four semantic items (§2.5). Nothing this ADR asked of ADR-0002 is
  outstanding.

## 15. Alternatives considered

- **Run-to-completion interpreters with a cycle debt.** Rejected by
  ADR-0001 and ADR-0002: they cannot stop between bus cycles.
- **Generated code, one match arm per micro-step** (a state machine as
  source). Faster per step. Rejected for the 68000 and the Z80: the
  stop-point logic would be replicated in thousands of arms, the tables
  could not be checked against the spec as data, and a micro-position
  would have no stable name for files.
- **A general micro-language interpreted at run time**, with no
  hand-written actions. Rejected: it means writing microcode for two CPUs
  from specs that describe bus sequences, not register transfers. Control
  flow alone is now data (§5.1); register transfers stay Rust.
- **Tables built by `build.rs` or by `const fn`.** Rejected: output that is
  not checked in cannot be reviewed or scanned for similarity, and
  constant evaluation of a 65,536-entry decode is slow and reports errors
  badly.
- **Tables fully expanded per opcode and register.** Rejected for size,
  with no gain at 2 million micro-ops per second.
- **A clock-stepped SH-2 pipeline.** Rejected on cost (Astra's budget). It
  survives as the test-only reference.
- **An SH-2 without a fetch queue** (fetch, then execute, per instruction).
  Rejected: it emits bus cycles in an order the pipeline does not, and the
  other SH-2 can see the order.
- **Global phase order with a barrier before each phase, for every
  stoppable run.** It gives the exclusive cut directly. Rejected as the
  general rule: it makes every `Inspect` run with a breakpoint armed pay
  the exact table's speed all the time, to save a replay that happens
  only when a breakpoint fires. It remains what exact mode does.
- **Clearing an edge latch by a call from the core.** Rejected: one more
  bus method, and a call can be repeated across a restore. A count
  compared in core state cannot.
- **A system type generic over every chip variant.** Rejected: the copies
  multiply.
- **`dyn Bus` or `dyn Observer` in cores.** Rejected: an indirect call per
  bus cycle, and the disabled case would not be free.
- **A compile-time feature for hooks** (STACK.md rule 8). Rejected (Fable
  review §1.2 f): the debugger ships in the product. A hooks-removed
  configuration exists for one measurement only (§12).
- **A separate exact-mode scheduler.** Rejected in ADR-0002 §13.
- **`unsafe` for unchecked table indexing.** Rejected: no measurement asks
  for it.

## 16. Open questions

1. **Where `POLL` falls inside its microcycle.** The spec gives the
   microcycle (crates/top-m68000/src/engine.rs §6.3 and its new unknown 7). The first edge is
   a `placeholder`.
2. **The full `[IPL]` map.** Two classes are pinned down; whether any
   opcode samples again after its last prefetch is `unknown`
   (crates/top-m68000/src/engine.rs §6.3).
3. **Z80 M-cycle boundaries for internal T-states.** BUSREQ is sampled at
   the last T-state of each M-cycle, so the spec must say whether each
   internal run of §9.2 extends the previous cycle or is its own.
4. **How much of the SH-2 pipeline the fold can carry.** Fetch-ahead
   distance, discarded fetches, load-use (U-0026), `RTE` (U-0027),
   interrupts in a delay slot (U-0028), the IRL filter (U-0048). The SH-2
   spec decides; §6 has to be able to hold whatever it says.
5. **Does the SH-2 form survive P2?** At the placeholder budget it does
   not afford speculation (§12).
6. **Code size and build time** of eight instantiations. If too large,
   `Inspect` can drop to one composition-generic loop at a speed cost.
7. **A flat 64 K decode table or a two-level one** for the 68000 and the
   SH-2. P4 and P2 measure.
8. **Forms of the SVP's DSP and of the hold engines.** Not decided here.
9. **How finely a reset aborts work inside a step** (ADR-0002 §6). Per
   core, from the specs.
10. **Fault-time state of the 68000** (crates/top-m68000/src/lib.rs, new unknowns 4 and
    10). The form can express any answer; the tables wait for one.
11. **Who writes the stage reference.** It must be a different model
    family from the fold's author (§6.3). The routing is the
    orchestrator's.

Revision 1's question 5, whether the stage reference is required for v1,
is answered: it is required before the fold is qualified (§6.3).

## 17. Follow-ups outside this file

This ADR edits no other file except as its task directed (ADR-0002 r3,
§2.5). For the orchestrator:

- **ADR-0002:** the four semantic items of §2.5 are in its revision 4.
  Nothing is outstanding there.
- **`tools/arch_lint.py`**, none of which exists today: register
  `top-vectors` (depends on the chip crates; not core layer),
  `tools/tablegen` and the stage-reference crate; the `dyn` allowlist
  rule; the unguarded-hook rule; the float rule; no wildcard arm in an
  action `match`; no assignment to `upc` outside the engine; `Inspect`
  instantiated outside test crates only with `Mux`; the hooks-removed
  configuration enabled by no shipped manifest; the stage-reference
  crate and the fold not depending on each other.
- **Specs.** crates/top-m68000/src/lib.rs: the clock of each `POLL` sample; a
  machine-readable extract of its §6.1 table for the generator (§5.2).
  crates/top-z80/src/lib.rs: the M-cycle boundaries of internal T-states; the same
  extract. A `crates/top-sh7604/src/lib.rs` that fills §6: fetch queue, cost
  and overlap tables, sampling point, dormant states, and for each
  unknown the candidate behaviours a hypothesis selects.
- **Unknowns to file:** the SH-2 fetch-ahead distance and the bus order of
  discarded fetches, if the manuals do not settle them.
- **Prototypes.** P4: the 68000 form on the public vectors, as §13 says.
  P2: the SH-2 form, the pair loop, the budgets of §12 and the C++
  comparison; the stage reference in parallel, by another author.
- **`corpus/`:** hash manifests for the two public vector sets, and each
  set's list of unrecorded access classes and don't-care fields.
- **`docs/adr/README.md`:** move ADR-0004 to the index when accepted.

## 18. Review disposition

Every required change of `adr-0003-0004-review-astra.md` for this ADR is
applied. §19 lists where the remedy differs.

| # | required change | where | failing scenario it fixes |
|---|---|---|---|
| 1 | an in-cycle sample as a resumable phase; acceptance exactly once | §2.2, §2.3, §4 | Z80 grant 0, BUSREQ sample 3, completion 7: skipped by a one-call `Done`, repeated after `Pending`; a second NMI lost at the grant of the first response |
| 2 | generator checks executable and qualified | §3.5, §5.1, §5.2 | an action that redirects `upc`; a swapped read and write passing a totals check; `STOP` with no poll |
| 3 | explicit success, fault and latch transitions | §3.1, §3.2, §3.4 | `/BERR` reported after the action; `JSR (An)`; level 7 pulsed under mask 7 |
| 4 | speculative execution compatible with stopping | §8, §9.1 | a leader at 90 and a breakpoint at 40 |
| 5 | SH-2 timing ownership and the oracle | §6.1, §6.2, §6.3 | `MAC` restored before its first read completes; a load and a miss paid twice; a wrong cached `ADD` behind an identical stream |
| 6 | the test bus restores the whole transaction | §11 | a read-to-clear hidden by a reused bus or repeated by an empty one; a vector that never reaches the next instruction |
| 7 | speed and observation qualified with shipped policies | §8, §12 | 1.28 s of SH-2 time per displayed second at five advances; `Inspect<O>` copied per observer; a null `Inspect` taken for the cost of hooks |

The four ADR-0002 signature requests: §2.5.

Corrections applied: `arch_lint` enforces neither `dyn`, floats nor
guarded probes today, and the text no longer says it does (§8, §9, §10,
§17); a pass on a public suite is `single-source`, not `consensus`
(§11); composition tables are validated at construction (§5.2). The
optional suggestion, two wrong cores to test the harness, is adopted
(§11, §13 test 2).

## 19. Disagreements with review

The seven required changes are accepted as problems. In three places this
ADR keeps part of its position or answers with a different rule.

1. **A private cycle with an in-cycle sample still completes in one bus
   call** (review 1: "prevent inline retirement across an unconsumed
   sample"). What must not happen is the *micro-op* committing with the
   sample untaken, and it does not: `Done` retires the record, the core
   stays at `InCycle`, and the sample is a stop point of its own with a
   state. Evidence that this is safe: the receiving record resolves a
   sample by time (`s > changed_at`), and a cycle whose effect can change
   a line its own master samples is excluded from the one-call path by
   the table. Evidence that it matters: every Z80 M-cycle has such a
   sample, and most are to private RAM; the P1b finding that inline
   completion is what makes batching pay would otherwise be given up for
   the whole Z80.
2. **The fold may be built and timed before the stage reference exists**
   (review 5: "require the independent stage reference before enabling
   the folded path"). It may not be *qualified*, shipped or relied on
   before then, which is the substance of the requirement and is adopted
   in §6.3. But P2's first question is whether this form is fast enough
   to keep, and §12 says it may not be. Writing a five-stage reference
   for a form that P2 then discards is the more expensive order. The two
   are built in parallel, by different authors.
3. **`LineSink` stays `dyn`; my revision 1 request is withdrawn** (the
   review: "compatible optimisation, not a scheduling requirement").
   Agreed, with the reason revision 1 missed: a sink is called once per
   line *transition*, not once per bus cycle, so the indirect call is not
   on the path the `dyn` ban exists to protect. It goes on the allowlist
   with that reason. If P2 measures otherwise, a statically dispatched
   path can be added inside a composition without a contract change.

One position is chosen where the review offered two: stops are made by
checkpoint and replay, not by global phase order (§9.1, §15).

## Supersession

None.

## Revision history

- r1, 2026-11-29, fable-5.2: first proposal.
- r2, 2026-11-29, fable-5.2: applies `adr-0003-0004-review-astra.md`
  (accept with changes): samples as resumable phases with anchors; edge
  identity for acceptance; control flow, commit stages and sample
  contracts in the description, checked against a spec extract; explicit
  68000 fault transitions, prefetch flags and interrupt recognition; SH-2
  steps, time ownership and the qualification gate on an independent
  reference; stops by checkpoint and replay with before and after cuts;
  a rig that restores the whole transaction; budgets restated against
  speculation; observation cost measured against a hooks-removed build.
  Disagreements in §19. Status stays PROPOSED.
- r3, 2026-11-29, fable-5.2: consistency with ADR-0002 r4; no decision
  changed. §2.5: the four semantic items are no longer "still owed" and
  are mapped to ADR-0002 r4 §6, §7.1 and §3.6. §2.3 and §3.4: the
  receiving record is cited by its r4 names (`Received`, `edge_id`,
  `since`, `Filter::EqualSamples`). §8: "every return is a canonical cut"
  contradicted §9.1, whose discovery pass can leave a state that is not
  one; the bullet now excepts the provisional pass. §9.1: the condition
  for skipping the replay is ADR-0002's "clean at T", which also covers
  applied changes and advanced devices. §14 and §17: the note that
  ADR-0002 owed four items is removed. Inputs cite ADR-0002 r4. Status
  stays PROPOSED.
