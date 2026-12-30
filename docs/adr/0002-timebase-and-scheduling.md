<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0002 — Timebase and scheduling contract

- Status: **ACCEPTED** (revision 4), accepted by the owner on 2026-11-30
  with the Q20 answer (4x ceiling on bus-bound code is sufficient).
  Amended by [ADR-0007](0007-amendments-from-first-implementation.md)
  (proposed). Amendment proposed by
  [ADR-0008](0008-effect-lookahead.md).
  Amended by [ADR-0013](0013-debugger-stop-and-replay.md) (accepted r2) — §§3.5, 5, 7, 7.1: grant delivered at the grant edge.
  Clarified in place on 2026-12-03 — §4.1: when a released target readies a waiting cycle (dated note in that section).
  [ADR-0031](0031-wide-timebase-and-video-spans.md) proposes widening
  clock periods and phases to 64 bits.
  Amended by [ADR-0099](0099-runtime-clock-rate-changes.md) — §2.4: a clock that changes its rate at run time.
- Date: 2026-11-29
- Author: fable-5.2 (design sub-agent). Deciders: owner.
- Independent review (second architecture voice, per
  `docs/process/AGENT-ROUTING.md`):
  `docs/research/reviews/adr-0002-review-astra.md` (gpt-6.2-astra), verdict
  *accept with changes*. Revision 2 applies it. §15 maps each required change
  to the rule that answers it; §16 lists where this ADR keeps a different
  position.
- Second review that bears on this ADR:
  `docs/research/reviews/adr-0003-0004-review-astra.md`, its decision on
  the ADR-0002 changes that ADR-0004 asked for. Revision 3 applies the
  signatures and revision 4 the four semantic items. §1 maps each of the
  four to its rule.
- Replaces: `docs/architecture/STACK.md` core rule 3 (withdrawn by ADR-0001)
  and refines rule 2 ("one timeline").
- Inputs: ADR-0001; `docs/research/reviews/stack-review-fable.md` §2;
  `docs/research/reviews/stack-review-astra.md` (time/causality, budget);
  `prototypes/p1-scheduler/REPORT.md` and `src/` (P1 and P1b, merged in reference 100);
  `docs/research/sh2-deep-dive.md` §2.1, §4, §7; `crates/top-z80/src/lib.rs`
  §§7.3–7.5, 8, 10–14; U-0059. For revision 4: ADR-0003 r3 §10; ADR-0004
  r3 §2.3, §2.5, §3.4, §9.1; `crates/top-m68000/src/lib.rs` §6.3;
  `crates/top-z80/src/lib.rs` §7.2.

**Evidence tags.** Hardware claims carry the levels of
`docs/process/CLEAN-ROOM.md`: `official`, `consensus`, `single-source`,
`unknown`. Three more tags are used for things that are not established
hardware claims: `placeholder` (a design input chosen so the contract is
complete; a spec must replace it), `provisional` (a table row whose only
support is a lead without traceable sources) and `P1` (measured on our own
prototype, on stub masters). No `placeholder` or `provisional` value may be
copied into a spec.

---

## Scalar cartridge 32X Play amendment (2026-12-12)

Cartridge 32X Play checks the peer and MD deadlines at the end of each
charged SH step, dropping overshoot. An exclusive cut inside a step saves
the unpaid work. The cut itself makes no offer. The peer check comes first
when both are due. See the timing contract.

## 0. Decision in brief

1. **Time is an integer edge count per clock domain.** The Mega Drive domain's
   edge unit is the tick, 1/(3×MCLK). Edges of different domains are compared
   by exact integer cross-products. Nothing is ever rounded down onto another
   domain's grid. A foreign domain's ratio is fixed at power-on in v1.
2. **One ordering rule and one instant law.** An action on resource R at time
   t executes only when every other master that can touch R has a frontier
   ≥ t. A frontier is a lower bound, never a prediction. Inside one instant,
   samples see the state before it, the changes of that instant are applied
   together, and cycle starts see the state after it.
3. **Cores batch between phases.** A core runs up to a bound the composition
   gives it, stops before every observation, and performs bus cycles inline
   while the rule holds.
4. **A bus cycle is a transaction with a record**: posted, granted, effected,
   retired, with `grant < effect ≤ end`. Bus occupancy is ordered at grant.
   The target changes at effect, exactly once. The effect edge is a table
   entry, `placeholder` = end.
5. **A line is a level plus a small receiving record** (previous level,
   change time, a filter on the receiver's clock, a count of edges). The
   record is machine state. Only the source side writes it; a receiver
   accepts an edge by remembering its count.
6. **Exact mode is the same code with the table collapsed.** Lockstep compares
   per-master event streams, the order of application at every shared
   resource, and state at canonical cuts. Never frame hashes. There is one
   kind of cut, the run target. A debugger stop is a time; its state is
   made by a run to that target.
7. **Bus winners, same-instant write order, reset phases and synchroniser
   depths are configuration** (`TiePolicy`), part of machine identity, until
   U-0059 is measured. The order in which the host dispatches masters is not
   observable.
8. **Overclock scales what a master is charged for its own work**, with a
   floor of one clock per step. No clock in the table changes.
9. **Scheduler cost is a CI-tracked metric**: deterministic counters gated
   exactly for a pinned manifest, timings compared from unrounded totals
   with a stated tolerance. There is no target device.
10. **The host is a change source.** A host event is a change at its time,
    accepted only at a cut and never before it, so the run target is the
    host's frontier. At most a fixed number are pending.

---

## 1. Context

ADR-0001 withdrew "sync on externally visible access" and deferred the
replacement here, with one open divergence between the reviewers: one integer
timeline with the Mega CD crystal floored onto it (Fable) against per-domain
edge counts compared exactly (Astra). Prototype P1 was built to decide it.

P1 results that this ADR encodes (`P1`; stub masters, placeholder tables):

- The per-resource conservative rule held in every P1 test. Their coverage
  differs and is stated per test: the seeded fast-versus-exact lockstep,
  mid-transfer restore and determinism ran on all four compositions (MD,
  MD+32X, MD+Mega CD, all five CPUs); the Z80 phase sweep (phase 0..314) ran
  on MD only; the sub-CPU sweep (start 0..43 × four CD phases) ran on MD+Mega
  CD only; the injected grant error moved one MD-bus grant; rebase invariance
  ran on the full composition. Every swept phase was a whole tick.
- Flooring misorders. A sub-CPU edge at 12 + 39/44 ticks was called
  simultaneous with a 68000 action at tick 12, and a 68000 waiting on that
  edge was granted at tick 12 instead of tick 33. Exact comparison has neither
  fault. On one domain the two timebases produced identical logs.
- Cost of the scheduler itself on a Ryzen 5 PRO 4650GE: 5 ns per private step
  and 37 ns per contended bus action, both after integer division (§10). The
  generated compositions cost 46, 142, 107 and 176 ns per bus action; MD+32X
  lost its time to per-step private work and to 68000 actions that raise SH-2
  interrupts leaving the fast path.
- Not exercised: state-dependent touch sets (the stubs were open-loop), and
  whether a line write is visible between the writer's grant and its end. P1
  made a line write visible at the writer's grant and resumed a stalled
  master at the end of the releasing cycle. Those are two separate choices.

Constraints from elsewhere: `top-core` and below are `no_std`, integer-only and
clock-free (ADR-0001); every CPU core must be resumable mid-instruction
(ADR-0004 will fix the forms); no target devices (owner, 2026-11-29).

**What revision 2 changes.** The review found revision 1 unsound in these
places. Each is fixed where it lived:

| revision 1 | failure | fixed in |
|---|---|---|
| the map a core sees is frozen for a batch | a Z80 shifts its bank register and reads the bank window before returning | §3.4 |
| the first step of a `run` is always allowed; inputs frozen at entry | BUSREQ changes inside a Z80 M-cycle that samples it at its end | §5 |
| a halted master skips to its horizon in O(1) | wake chains pass a sleeping master; Z80 HALT loses R | §3.5, §5.1 |
| a single-bus target commits in one piece; a line is a plain level | an off-bus sampler sees a future effect; a cut loses a pending delivery | §4.1, §6 |
| `Yield` means both "nothing changed" and "bus reserved" | a restore repeats a read-to-clear or charges twice | §4.3, §7 |
| scheduler rank decides a same-edge bus winner | bus priority disagrees with rank | §4.4 |
| lockstep compares per-source streams | two same-instant writes in either order, then a clear | §7 |
| an overclocked step may cost zero clocks | end collapses to grant while the effect is a clock later | §9 |
| a ratio change re-origins the epoch mid-run | the old edge is not representable under the new denominator | §2.4 |
| timing gates on rounded figures | 5.9 ns reported as 5 | §10 |

**What revision 4 changes.** Four rules that
`adr-0003-0004-review-astra.md` asks of this ADR beyond the signatures of
revision 3 ("an explicit acceptance handshake or equivalent edge-identity
rule, the 68000 receiver's equal-sample filter, exclusive debugger cuts
and host-event bounds"). ADR-0004 r2 §2.5 listed them as owed.

| revision 3 | failure | fixed in | used by |
|---|---|---|---|
| an edge-sensitive input sets a boolean latch, and "the core clears it on acceptance" | a second edge on the instant of the accepting sample is erased by the clear; a clear tied to a bus cycle repeats with a `Posted` reissue | §6 (`edge_id`; the receiver never writes its record) | ADR-0004 §2.3, §4; ADR-0003 §3 |
| the only filter between a line and a core is a chain of d stages | a 68000 `/IPL` code present for one clock is passed to the core d clocks later and an interrupt is taken for a level nothing asserts | §6 (`Filter::EqualSamples`) | ADR-0004 §3.4 |
| the canonical cut is defined for a run target; nothing says what a debugger stop is | a master that ran ahead to 90 cannot be shown at a breakpoint at 40; the state shown depends on the table and on batching | §7.1 | ADR-0004 §8, §9.1; ADR-0003 §5.4, §7, §10 |
| host input is not a source in the loop and bounds nobody | a pad change stamped 50 is seen at 20 or missed at 60, depending on how the host split the run; the 65th queued event is dropped | §3.6, with §3.1, §3.5 and §5 | ADR-0003 §10; ADR-0004 §2.5 |

---

## 2. Timebase

### 2.1 Domains and edge units

A **domain** is a set of clocks derived from one oscillator. Each domain has
one **edge unit**, chosen so that every clock in the domain is a whole number
of edges. A timestamp is `Time { domain, edge }` with `edge` an absolute `u64`
count since power-on. `Time` is not `Ord`: ordering goes through the timebase.

| domain | edge unit | why that unit |
|---|---|---|
| MD (reference) | tick = 1/(3×MCLK) | the SH-2 clock is 3/7 of MCLK, so MCLK itself is too coarse |
| CD | one edge of the Mega CD oscillator | every CD-side clock is assumed to divide from it (`placeholder`) |
| Drive (D) | one nominal 16.9344 MHz block-clock cycle | see the 2026-12-04 amendment below |

A `u64` of ticks lasts about 3,600 years, so absolute counts never wrap.

Sampling points and strobes inside a clock period are offsets in edge units.
Whether the tick resolves every offset a spec will need is `unknown`: a
clock of 7 MCLK periods has no half-period on the tick grid (10.5 ticks). If
a spec needs one, the edge unit is refined before any state format is frozen
(§14).

### 2.2 Clock table

Dividers inside a domain are the only numbers that affect ordering within
it. Absolute frequencies matter only to cross-domain ratios and to
host-facing rates (audio resampling, pacing).

| clock | domain | edges per clock period | level | source |
|---|---|---:|---|---|
| MCLK | MD | 3 | definition | — |
| 68000 (`Vclk` period = 7 `Mck` periods) | MD | 21 | `official`, stated as periods | MAR-32 p.54, as transcribed in `sh2-deep-dive.md` §2.1 |
| SH-2 (`Sclk` period = `Vclk` period / 3) | MD | 7 | `official`, stated as periods | same |
| Z80 (MCLK/15) | MD | 45 | `consensus` | `crates/top-z80/src/lib.rs` §10, claim B-01: three implementations at pinned revisions (GPGX `2499cd3`, ares `1875ec6`, jgenesis `c00da91`). The Sega manual's "4 MHz" is a rounded nominal figure and does not establish the divider |
| YM2612 internal clock | MD | 126 | `provisional` | lead only: `stack-review-fable.md` §2.3 asserts it without traceable implementations. 126 = 6 × 21 would be one internal step per six input clocks if the chip's input is the 68000 clock; which internal operation advances at that rate is not established in this repository. The YM2612 spec must name it with sources, or replace the row |
| VDP dot, H40 / H32 | MD | 24 / 30 | `provisional` | same lead. These are nominal periods during active display; an H40 line is not uniform (U-0002). Not used for ordering: the VDP is a device and its slot schedule is its own |
| sub-68000 | CD | 4 | `placeholder` | 12.5 MHz appears in a desk note and the roadmap; the 50 MHz ÷ 4 derivation is a lead. The cited material holds no board measurement |

| frequency | value | level |
|---|---|---|
| MCLK, NTSC | 53.693175 MHz as printed | `official`, MAR-32 p.54 |
| MCLK, NTSC, rational used by P1 | 590,625,000/11 Hz (15 × 315/88 MHz) | `placeholder`; 6.82 Hz (0.13 ppm) above the printed value |
| MCLK, PAL | 53.203424 MHz as printed | `official`, MAR-32 p.54 |
| Mega CD oscillator | 50 MHz | `placeholder` (lead, no board measurement) |

With the NTSC rational and a 50 MHz oscillator, one CD edge is **567/176
ticks** (one sub-CPU clock is 567/44 ticks, the P1 ratio), and the two grids
coincide every 567 ticks = 176 CD edges = 3.52 µs. With the printed PAL value
the ratio is 4,987,821/1,562,500. Both are consequences of placeholders.

The table is data, selected per region and board. The ratio of each foreign
domain is **configuration**: real consoles have two independent crystals. A
debug control may offset it at power-on (§2.4); software that works at only
one ratio or phase is a hardware-lint finding.

### 2.3 Cross-domain comparison

Each foreign domain `d` carries an **epoch**, which is machine state:

```rust
pub struct Epoch {
    pub ref_origin: u64,   // MD tick at which this epoch starts
    pub edge_origin: u64,  // edge of `d` at which it starts
    pub num: u64,          // ticks per edge of `d` = num/den, reduced
    pub den: u64,          //   both < 2^31, so every product below fits u128
    pub phase: u64,        // offset of `edge_origin`, in units of 1/den tick; < num
}
```

In units of 1/den tick past the origin, MD tick `T` is `(T − ref_origin)·den`
and edge `k` of `d` is `(k − edge_origin)·num + phase`. Comparison is on those
two `u128` values. Two foreign domains compare by first expressing both in
ticks past a common origin and then cross-multiplying their denominators
(2^64 · 2^31 · 2^31 < 2^128). Rules:

- Same-domain comparison and alignment are plain `u64` arithmetic and never
  touch the epoch (`P1`: MD and MD+32X never called the cross-domain path).
- A master waiting on a foreign edge takes the **first edge of its own clock
  at or after** it (ceiling). No operation floors a deadline; `to_ref_floor`
  exists for display and bucketing only.
- "At or after" is for cycle starts. A line sample needs "strictly after"
  (§3.2, §6); `align_after` is that form.
- Equality across domains is real equality (a coincidence) and is resolved by
  the instant law (§3.2), with `TiePolicy` (§8) where the law leaves a choice.
- `phase` is the reset phase of the domain. It is `unknown` (U-0059) and
  defaults to 0. P1 swept whole-tick phases only; sub-tick phases are new.

```rust
pub trait Timebase {
    fn cmp(&self, a: Time, b: Time) -> core::cmp::Ordering;      // exact
    fn align_up(&self, clock: &ClockDef, at: Time) -> u64;       // first edge of `clock` ≥ at
    fn align_after(&self, clock: &ClockDef, at: Time) -> u64;    // first edge of `clock` > at
    fn to_ref_floor(&self, t: Time) -> u64;                      // never used for ordering
}
pub struct ClockDef { pub domain: DomainId, pub period: u32, pub phase: u32, pub cost: Ratio }
```

### 2.4 Rebase and ratio changes

Rebase is **not** needed for range: 2^64 × 567 < 2^74 (`P1`). It is defined so
that nobody invents a different one.

- A rebase advances an epoch by `k` whole coincidence periods:
  `ref_origin += num·k`, `edge_origin += den·k`, `phase` unchanged. Every
  comparison is unchanged (`P1`: 1,500 events, logs equal with and without).
- No live timestamp may sit behind an origin. Live means: every present
  master's `now` (dormant ones included), every used bus's occupancy, every
  transaction record (§4.3), every receiving record (§6), every device's
  reached time, every pending host event (§3.6). A never-used bus and an
  idle hold engine do not pin the origin. Comparing behind the origin is a
  checked bug.
- A rebase trigger must be a pure function of machine state, so that a run is
  identical however the host splits it. v1 ships with rebase off.
- Logs, hashes and savestate files carry absolute edge counts and the epoch.

**Ratio and phase are set at power-on only.** Revision 1 promised a mid-run
change that opened a new epoch at the next unscheduled edge of `d` and kept
that edge's exact time. That promise is withdrawn.

*Failing scenario (review 8).* The old ratio puts the next edge at 1/2 tick.
The new ratio has reduced denominator 3. `ref_origin` is an integer tick and
`phase` counts thirds, so 1/2 is not representable and the edge moves. A
transaction or a synchroniser stage stamped under the old ratio would also
need the old mapping after the change.

Rules:

- v1: `num`, `den` and `phase` of every epoch are part of machine identity
  and change only at power-on. The debug ratio offset is a power-on option.
- A later amendment may add a mid-run change. It must meet three conditions:
  the change happens at a coincidence (an instant that is both an integer MD
  tick and an edge of `d`, so the new epoch starts with `phase = 0`); no live
  record carries an edge of `d` across it, or every live record carries its
  epoch identity; and the width bound of §2.3 is re-proved for whatever
  representation it uses. None of that is designed here.

---

## 3. Masters, devices, resources and the rule

### 3.1 Definitions

- A **master** starts bus cycles: main 68000, Z80, sub-68000, each SH-2, the
  SVP DSP, and each hold engine (VDP DMA, SH-2 DMAC, CDC DMA) while armed.
- A **device** is passive and lazy: it is advanced to the time of whoever
  touches it. `advance(a→c)` must equal `advance(a→b)` then `advance(b→c)`,
  including every output transition it reports on the way (§6). It publishes
  `next_output_change()`: a lower bound on when any line it drives can change
  if nobody writes to it first.
- A **resource** is anything two masters can both touch: a physical bus, a
  memory or register block, a device, a set of input lines, a set of map
  bits. A master that only *samples a device's outputs* is a toucher of that
  device. So is every master that can write anything that moves its next
  output change.
- A **phase** is an edge at which a master observes or changes anything
  another master can change or observe:

  | phase | what happens | class inside an instant (§3.2) |
  |---|---|---|
  | sample | the core reads its input lines | sample |
  | start | a bus cycle begins: decode, arbitration, the target's `respond` | start |
  | effect | the target is sampled, then changed; the lines and map bits it drives change | sample, then change |

  Validity conditions, checked on every table and core: `grant < effect ≤
  end`; a sample inside a cycle lies strictly after its grant; a core samples
  at most once per edge; a step that contains no bus cycle lasts at least one
  clock. So at any one instant a master has at most one effect, one sample
  and one start, and its effects strictly increase in time.
- A **stop point** is a place where a core can return with plain serialisable
  state. There is one before every phase: before a sample, before `cycle`
  (a start) and before `finish` (the result of an effect). A **step** is the
  work from one stop point to the next (ADR-0004 fixes the list per core). A
  step is **private** if its phase is a sample or an access that decode calls
  private; otherwise it is **shared**.
- The composition keeps one **record** per master. Its state gives the
  master's **own bound**: the earliest edge of its next phase if no input
  changes.

  | state | own bound | can an influencer move its next phase? |
  |---|---|---|
  | Running: at a stop point, no transaction | `now`, the edge of its next phase | no: an input change is seen at that phase or later |
  | Posted: request published, not granted | `earliest(req)` under committed state | yes: a reset cancels it, a map change redirects it (§3.4, §4.3) |
  | Granted, effect scheduled | its next in-cycle sample if one precedes the effect, else `effect` | no: irrevocable (§4.3) |
  | Granted, open: the target is not ready | none | yes: whoever readies the target; a reset |
  | Dormant: quiescent (§5.1) | none | yes: its wake set |

- The **frontier** of a master is a lower bound on the time of its next
  phase:

      F(X) = min( own(X),
                  F(Y) for every master and device Y that can move X's next phase,
                  F(H) if a host event can move X's next phase (§3.6),
                  the next stage transition in X's receiving records (§6) )
      F(D) = min( next_output_change(D), F(W) for every master W that can write to D,
                  F(H) if a host event can change D )
      F(H) = min( the time of the earliest pending host event, the run target T )

  solved as one closure over the static influence graph. Masters that sleep
  on each other therefore take the bound of the group's external sources:
  pending stage transitions, device deadlines, the host and the masters
  outside the group. "Can move X's next phase" is the last column above:
  for a Posted master its influencers (§3.3), for an open wait the touchers
  of the target and the master's reset sources, for a Dormant master the
  writers of the lines that can wake it. The host is among them whenever a
  host-event kind targets one of those things (§3.6).

  **Frontiers never decrease.** That is an invariant, asserted in debug
  builds. It holds although a Posted master's own bound can drop (a redirect
  can find a free bus): the drop needs a change by an influencer Y, which
  happens at or after F(Y); the new bound is at or after that change; and
  F(X) was already ≤ F(Y). The same argument covers the host, with Y = H:
  an event accepted after a run to T carries a time at or after T (§3.6,
  rule 1), and F(H) was at most T during that run.

  *Failing scenario (review 1).* An SH-2 waits for a cartridge-bus grant no
  earlier than 100. A reset or a map change at 50 can cancel or redirect it.
  Revision 1 published 100 and peers passed 50. Now F is at most the
  frontier of whoever can issue that reset or map change.

### 3.2 The rule and the instant law

> **Ordering rule.** A phase of master X on resource R at time t executes
> only when every other master that can touch R has a frontier ≥ t.
>
> **Instant law.** Phases at one instant t take effect in three classes,
> whatever order the host runs them in:
> 1. **samples** see the state before t;
> 2. **changes** at t are applied together, in tie order (§8);
> 3. **starts** see the state after the changes of t.
>
> A master always sees its own earlier effects.

The instant law is how clocked logic behaves: a register that captures at an
edge shows its new value after the edge, and a sampler on the same edge sees
the old one. It is a law of the contract and not a `TiePolicy` entry (§16).
Where a spec shows a change that is visible earlier, the effect offset moves
by an edge unit; the tick is about 6.2 ns.

What the two statements mean in each case of equality:

- **E1. Effects on one resource at one instant are resolved together.** An
  effect scheduled at t on R is applied when every other toucher of R has a
  frontier ≥ t. If other touchers have an effect on R scheduled at exactly
  t, all of them take their data sample from the state before t, and then
  their changes are applied in tie order, after the host events of that
  instant (§3.6, rule 5). No toucher can add an effect on R at t later: a
  master that is not yet granted has `effect > grant ≥ t`, and the host
  adds no event during a run.
- **E2. A start at t sees every change at t.** A cycle is not granted at t,
  and no private access is decoded at t, while an effect scheduled at
  exactly t on anything it reads (the bus's occupancy, the map bits of its
  decode, its target) is unapplied. A bus released at t can be granted at t.
  A cycle that starts at t on the target a previous cycle changed at t gets
  a `respond` computed from the changed state.
- **E3. A line sample at t never sees a change at t.** The receiving record
  (§6) keeps the previous level for exactly that case.
- **E4. Arbitration at t collects every request that could be granted at t**
  before it chooses (§4.4).
- **E5. A derived bound is exclusive.** A Dormant or open-wait master has no
  phase at or before the instant of the change that wakes it: its first
  phase is a sample strictly later (§6). So a dormant frontier at equality
  promises silence *through* that instant, and no other master waits for a
  dormant one at a tie.

Consequences, none of them special-cased:

- A source with the least bound can always act (§3.5). The reference
  scheduler picks it; any loop that satisfies the rule and the law conforms.
- A device is never advanced past the frontier of any of its touchers, so its
  accesses and the changes on each line set arrive in non-decreasing time.
- A master that only drives another leads it in private work by any
  distance. Each of its shared actions waits for the follower to reach that
  time, and the follower catches up in one batch. Two masters on one bus
  alternate per bus cycle.

### 3.3 The resource table

One table per composition, hand-written in `top-core`, generated from the
specs' bus and register maps. For every resource it lists the **touchers**;
for every master it lists the **influencers**: every master and device that
can change one of its input lines or one of the map bits its address decode
reads, and every master that can write to such a device. The P1 table
(`prototypes/p1-scheduler/src/ids.rs`) is the starting shape and is
`placeholder` throughout.

The table is validated when a composition is built: every sampler of a
device's outputs is a toucher of that device; every writer of a map bit is an
influencer of every master whose decode reads it; every master that can move
a device's next output change is a toucher of it; every host-event kind
lists its targets (§3.6); every line has a filter kind and an edge rule
(§6); `TiePolicy.rank` is a permutation.

### 3.4 Live touch sets

P1's table was static and its stubs open-loop. The contract for real code:

1. **No prediction.** A core never says what it will touch next. It reports
   only the edge of its next phase. A master whose next resource depends on a
   value it has not read yet has the time of that read as its bound.
2. **Capability sets are static in v1.** Touchers and influencers are
   supersets fixed per composition. Narrowing them by machine state is an
   optimisation that needs its own lockstep evidence and is out of v1. An
   external write to an ownership or mode bit does not break a static set, as
   long as the writer and the decoder are both in it.
3. **Decode is live and belongs to the start.** `decode(master, address,
   map)` is a pure function that returns a target and whether the access is
   private. `map` is every bit that changes any master's decode: bank
   registers, ownership and mode bits, enables, write protects. It is
   evaluated when the cycle starts, from the map after the changes of that
   instant (E2). A target is private to X only while the map makes it
   unreachable by every other master.
4. **A waiting request is re-decoded.** A Posted request holds a provisional
   decode, used to pick its arbiters. If a map bit that X's decode reads
   changes before the grant, the composition decodes again, withdraws the
   request from the old arbiters and posts it to the new ones; its earliest
   grant is then at or after the instant of the change. This default is
   `placeholder` (`ReevaluateAtGrant`). A spec may declare a bus
   `LatchAtRequest`: the request keeps its first decode and only its
   arbitration is repeated. In neither case does a grant bound computed
   under the old map survive: §3.1 already bounds a Posted master by its
   influencers.

   *Failing scenario (review 3).* An SH-2 or the sub-CPU requests at 8,
   ownership changes at 10, the grant would be at 12. Revision 1 did not say
   which map the cycle used. What a non-owner then sees is a spec item
   (U-0021 for Word RAM); the contract only requires that it goes through
   decode.
5. **Map bits are a resource.** A write to a map bit that another master's
   decode reads is a shared action whose touchers include that master, and
   its writer is one of that master's influencers. The scheduler therefore
   guarantees that no *other* master changes X's map before X's bound (§5).
6. **A master's own map effect is visible to its own next decode.** The
   effect bumps the map-epoch counter when it is applied, and X's next
   decode uses the new map. The batch does not end and nothing is frozen.

   *Failing scenario (review 3, the decisive one).* A Z80 runs from RAM,
   completes a bank selection with a write to `$6000` and reads `$8000`,
   where the old and the new target hold different bytes. Every write
   shifts the bank register (crates/top-z80/src/lib.rs §12, B-03). Exact mode decoded the
   read with the new bank; revision 1 required fast mode to use the map as
   it stood at entry.
7. **Derived decode caches** (page pointers, pre-decoded lines) are not
   state. They are invalidated by the map-epoch counter. The counter is
   derived too and is not state: the map bits are, and a load invalidates
   every cache (ADR-0003 §8, where it is `DerivedGen`).
8. **A write that reschedules a device invalidates bounds.** If an effect
   moves a device's `next_output_change` earlier than the value last
   published, the composition lowers the bound of the running master before
   its next phase (`Bus::until`, §4.2) and recomputes the frontier closure
   for the others. The writer is a toucher of the device (§3.1), so no
   other master has a phase past the write.

   *Failing scenario (review 3).* A master writes a timer's reload register.
   The timer's interrupt was published as far away and is now ten clocks
   off; the batch runs through it.

### 3.5 Progress

The reference loop, normative for meaning and not for shape (compositions
are hand-written static loops; a merged 68000/Z80 loop and a merged SH-2
pair loop are expected):

    loop {
        t = the least bound among all sources: the own bound of every master,
            every device output change, every stage transition, every pending
            host event, the run target T
        if t ≥ T { advance every device to T; skip every dormant master to T; break }
        take any source at t that is ready:
            a host event at t                                                → apply it, first at t (§3.6)
            an effect scheduled at t whose resource has all touchers at ≥ t  → resolve it (E1)
            a device output change or a stage transition at t                → apply it (§6)
            a Running master whose next phase is at t                        → run it
            a bus whose requests at t are all collected                      → arbitrate and grant (§4.4)
    }

The order in which ready sources are taken is not observable.
`TiePolicy.rank` is read only inside E1 and by arbiters.

Why a source at the least bound t is always ready or made ready:

1. Every frontier is ≥ t, so the ordering rule blocks nothing at t. Only the
   instant law can make a phase at t wait, and only for another phase at t.
2. The phases at t are finite: each master has at most one effect, one
   sample and one start there (§3.1).
3. The waits among them have no cycle. An effect waits only for effects on
   the same resource at t, and those are resolved together. A sample waits
   for nothing. A start waits for effects at t (E2) and for the discovery of
   other starts on its buses (E4). Discovering a master means running it
   once, which by 1 is possible; it then posts, samples, or moves past t.
   Two masters cannot each wait for the other's discovery: a master inside a
   transaction is not a contender anywhere else.
4. A Dormant or open-wait master is never waited for at t (E5).
5. A host event at t is a change that waits for nothing at t. There are
   finitely many of them (§3.6, rule 7) and none is added during a run.

So every iteration completes a phase or raises t. When no master is a
source, devices, stage transitions and host events still are, which is the
all-asleep case; when nothing remains before T the loop ends at T. The
floor of §9 keeps condition 2 true at every cost ratio.

### 3.6 Host events

Added in revision 4. A **host event** is a change to the machine that
comes from outside it: a pad level, a reset or power button, a media swap,
an option, a cost ratio, a cheat, a debugger write. ADR-0003 §10 owns the
queue: its acceptance counter, its place in state and what a refused
`submit` returns. This section is what the scheduler needs to know about
it. Revision 3 did not mention the host.

1. **Accepted only at a cut, and never before it.** The queue accepts an
   event only while no run is in progress. The event carries a `Time` at
   or after the cut the machine stands at; one without a time takes the
   time of that cut. An event with an earlier time is refused. So nothing
   the host does lies in any master's past.
2. **The host is a source with a frontier.** During a run to target T,
   `F(H) = min(earliest pending event, T)`. It is a lower bound for the
   reason every frontier is: by rule 1 the next event the host can add
   carries a time no earlier than the cut this run ends at, which is T.
   F(H) enters the closure of §3.1. An implementation may use, for a
   master X, the earliest pending event that can move X in place of the
   earliest of all: a later lower bound is still a lower bound.
3. **A pending event at t is a change at t**, under the instant law. A
   sample at t sees the state before it and a start at t sees the state
   after it (E2, E3). It is a source in the loop of §3.5 and is applied
   under the ordering rule, when every master it bounds has a frontier
   ≥ t.
4. **Its targets are in the resource table.** Each event kind lists what
   it changes: line sets, devices, map bits, storage objects, a master's
   own configuration. The host counts as a toucher of each target and as
   an influencer of every master that has a target among its input lines
   or its decode's map bits. A pending event at t is a **change bound**
   (§5) at t for each of those masters: they execute phases at edges
   before t and none at or after t until it is applied. This holds for
   storage that decode calls private to one master, so a private access
   needs no check beyond the bound it already compares. The table is
   validated when a composition is built: every kind has an entry.
5. **First inside an instant.** On each resource, the host events of an
   instant are applied before every other change of that instant: before
   any master's effect, any device output change and any stage
   transition. Among themselves they apply in acceptance order (ADR-0003
   §10). This order is not in `TiePolicy` and is not a hardware claim. It
   is ADR-0003's definition and part of the behaviour epoch.
6. **Delivery follows the target.** A level on a sampled line is seen at
   the receiver's first sample strictly after t, through its receiving
   record. A reset is an asynchronous line (§6). A cost-ratio change takes
   effect at the first stop point of that master, with no transaction
   open, whose phase is at or after t (§9), and is recorded as an `Input`
   event there. A write to storage is one change at t.
7. **At most `N_HOST` events are pending.** The capacity is machine
   identity (§8); ADR-0003 §3 gives it as 64, `placeholder`. A full queue
   refuses and drops nothing. An event leaves the queue only when it is
   applied, and a cut at T comes before every change at T (§7), so the
   run that applies an event at t has a target after t. That is how a
   host makes room: it runs to a target after the earliest pending event.
   More than `N_HOST` events at one instant cannot be queued, and
   ADR-0003 §10 makes that an error the session reports.
8. **A dormant master is bounded by the host like by any wake source.** A
   pending event on a line of its wake set gives it a derived, exclusive
   bound (E5).
9. **Applied events are in the streams.** Each appears in the application
   stream of every resource it changes, with the host as `source` (§7).
   Events accepted and not yet applied are state.

*Failing scenarios.* (a) A pad change stamped 50 is queued and the run
target is 100. The 68000 reads the pad port at 20 and at 60. Revision 3
gives the event no place in the loop. A scheduler that applies queued
events when the run starts shows the press at 20, thirty edges early. One
that applies them at the cut misses it at 60. A host that splits the run
at 50 gets a third answer, which breaks split invariance (§5, guarantee
5). Now the event is a change at 50 and a change bound at 50 for every
toucher of the port: the read at 20 sees the old level and the read at 60
the new one, however the run is split. (b) A reset stamped 50 is pending.
An SH-2 is Posted with an earliest grant of 100. A peer reads 100 as its
frontier and applies an effect at 60 on a resource both touch. The reset
cancels the request at 50, and the SH-2's next phase, its first fetch
after the reset, can come before 60. This is review 1's scenario of §3.1
with the host as the influencer; F(H) = 50 now bounds the SH-2. (c) Every
master is Dormant
and only the reset button can wake them. Revision 3 derives no finite
frontier, and an event accepted for 105 after a cut at 100 lowers it: the
invariant that frontiers never decrease fails. With F(H) = T it was never
above 100. (d) A movie submits 70 events for one frame. A queue without a
stated bound grows the state past the size fixed at power-on, or drops
the 65th and the movie no longer replays (ADR-0003 §10).

---

## 4. Bus cycles and the arbiter

### 4.1 Grant, effect, end

Every shared bus cycle has three edges, `request ≤ grant < effect ≤ end`:

- **grant**: the cycle starts; the bus(es) are occupied from here to `end`.
  Decode and the target's `respond` belong to this edge.
- **effect**: the target is sampled and changed. A write is applied, a
  read's data and side effects are taken, and any line or map bit the target
  drives changes here. One effect per beat.
- **end**: the bus is released and the master continues.

**The effect is ordered on its own, whatever the number of ports.** An
effect at time e is applied only when every other toucher of the target, and
of every line set and map bit it changes, has a frontier ≥ e (E1). Touchers
include masters that only sample the target's outputs. Revision 1 called
this check vacuous for a target behind a single bus. That was wrong.

*Failing scenario (review 4).* A control register behind one bus is granted
at 0 with its effect at 8. Another CPU samples the register's output line at
4 and never uses that bus. Applying the write at grant shows it a level from
the future.

A cycle completes **inline**, in one call, only when every one of its phases
is legal at the call: the grant under §4.4, and the effect under E1 with
`effect` before the run target (§7). Otherwise it stays in its record
(§4.3).

**Decision on P1's open question.** A line or register write is invisible to
another master until `effect`. A master sampling at or before `effect` sees
the old value. P1 published at grant; `grant < effect` makes that
inexpressible. The offset of `effect` inside a cycle is a table entry per
bus, cycle type and target, from the spec. Until a spec gives it: `effect =
end` (`placeholder`), because a write strobe late in the cycle is the less
surprising assumption.

Wait states and `end` are computed from the target's state at `grant`
(`placeholder`). A target may instead answer **open**: it is not ready and
cannot say when, because it waits for another master (a FIFO). Then the bus
is held, no `end` is invented, and the master is in an open wait. When a
change at time r readies the target, the effect is scheduled at the first
edge of the master's clock strictly after r plus the table offset.

> **Clarification (2026-12-03), decided by the orchestrator under the
> owner's delegation.** The sentence above covers readiness that the
> waiting master detects by sampling a change the target makes at r: a
> FIFO slot that frees, or a /DTACK or WAIT level that changes. Under E3
> a sample on the edge at r sees the state before r. With a zero table
> offset the effect is therefore the first edge of the master's clock
> after r. The MD VDP FIFO works this way.
>
> The cartridge arbiter in ADR-0012 also has a target-side start. The
> waiting CPU already holds its initiator bus under the original grant.
> After settling the cartridge release and collecting contenders at r,
> the arbiter can start the winner's cartridge beat on its first clock
> edge at or after r (E2, §2.3). The table offset counts from that edge.
> The reservation is an action of the arbiter. The waiting CPU still
> promises silence through r under E5: every CPU phase of the resumed
> cycle, including any in-cycle sample and the effect, falls after r.
> A line sample at r still sees the pre-release state under E3.
>
> *Scenario.* In this model, a 68000 cartridge read ends at r on a
> 68000 edge, which is also an SH-2 edge (21 ticks = 3 × 7, §2.2).
> Compare two runs with the same 8-SH-clock offset and one SH-2
> contender. With a read already waiting at r, at-or-after completes
> it at r + 8 SH clocks and strictly-after would complete it at
> r + 9. With a read first posted at r, E2 permits a start at r
> and completion at r + 8. This compares latency across runs.
> Contenders in the same run still go through cartridge arbitration.
>
> The exact start edge on the 32X adapter remains a hardware question.
> The model follows this contract while the hardware edge is tracked in [U-0332](../unknowns/U-0332-x32-cartridge-handover-edge.md).

A cycle may occupy several buses (a bridge). It is **one reservation**: it
occupies all of them or none. Its grant is the latest of the earliest
grants, aligned up to the master's clock; all buses are released at the same
`end` (`placeholder`, from P1; the spec of each bridge decides).

### 4.2 Signatures

`top-bus`. Signatures only; one `Arbiter` per physical bus.

```rust
pub struct CycleReq { pub master: MasterId, pub seq: u32,      // seq: one per cycle, the retry token
                      pub kind: CycleKind, pub addr: u32,
                      pub size: Size, pub data: u32, pub request: Time }
pub enum SampleAt   { None, At(u64), Open }                     // r3: an in-cycle sample of the master
pub struct Timing   { pub grant: u64, pub sample: SampleAt,     // Open: its edge depends on an open `end`
                      pub effect: Option<u64>,                  // None: open wait
                      pub end: Option<u64> }                    // master's domain
pub struct Cycle    { pub grant: u64, pub sample: SampleAt,     // None, or At: a sample the core still owes
                      pub effect: u64, pub end: u64,
                      pub data: u32, pub status: CycleStatus }  // ok, bus error, open bus

pub trait Arbiter {
    /// Earliest edge this request could be granted, given committed state. Pure.
    /// For one decoded target it only moves later as other cycles commit.
    fn earliest(&self, req: &CycleReq) -> Time;
    /// Winner between two requests whose `earliest` is equal. Pure.
    /// Bus priority table, current holder, then `TiePolicy.rank`.
    fn wins(&self, a: &CycleReq, b: &CycleReq, tie: &TiePolicy) -> bool;
    /// Occupy the bus from `grant`. `ready` is the target's earliest completion,
    /// `None` for an open wait. Returns `end`, `None` while held open.
    /// Refresh, stretch and handover costs live here, as tables.
    fn commit(&mut self, req: &CycleReq, grant: Time, ready: Option<Time>) -> Option<Time>;
    /// A hold engine, or an open wait, takes or returns the bus.
    fn hold(&mut self, by: MasterId, from: Time);
    fn release(&mut self, by: MasterId, at: Time);
}

pub enum Response { Timed { effect: Time, ready: Time }, Open }

pub trait Target {   // a device or memory behind a bus
    /// Timing of this access, from the state after the changes of `grant`. Pure.
    fn respond(&self, req: &CycleReq, grant: Time) -> Response;
    /// Data and status as seen by this access, from the state before `effect`. Pure.
    fn sample(&self, req: &CycleReq, effect: Time) -> (u32, CycleStatus);
    /// The state change of this access: the write, or a read's side effects. Called once.
    fn change(&mut self, req: &CycleReq, effect: Time, out: &mut dyn LineSink);
}

pub trait LineSink { fn drive(&mut self, line: LineId, level: u8, at: Time); }

pub trait Device: Target {
    /// Associative. Reports every output transition before `to`, in time order.
    fn advance(&mut self, to: Time, out: &mut dyn LineSink);
    fn next_output_change(&self) -> Time;            // lower bound
}
```

`sample` and `change` are separate so that E1 can take every data sample of
an instant before any change of it.

Cores do not see `Arbiter` or `Target`. They see the composition's bus:

```rust
pub enum Access {
    Done(Cycle),       // complete: private, or shared with every phase legal now. Record is idle.
    Granted(Timing),   // the bus is occupied from `grant`; the target is unchanged. Call `finish`.
    Posted,            // published. Nothing occupied, nothing applied, nothing charged.
}
pub enum Finish { Done(Cycle), Pending }

pub trait Bus {
    /// Start one access for the calling master, or return where its record stands.
    /// Calling again with the same `seq` never starts a second cycle.
    fn cycle(&mut self, req: &CycleReq) -> Access;
    /// The result of the effect, once it has been applied. Retires the record.
    fn finish(&mut self, master: MasterId, seq: u32) -> Finish;
    /// The calling master's bound (§5). A bus call may lower it; nothing else does.
    fn until(&self) -> u64;
    /// r3. Internal work of the calling master: `nominal` clocks in, scaled clocks out (§9).
    fn charge(&mut self, nominal: u16) -> u32;
    /// r3. An optional observation hook; the default does nothing (ADR-0004 §9).
    const OBSERVED: bool = false;
    fn probe(&mut self, _ev: &ProbeEvent) {}
}
```

**Revision 3 additions.** These are the signature changes ADR-0004 asked
for, as disposed by `adr-0003-0004-review-astra.md`. Nothing else in this
ADR changed in revision 3.

- **`charge`** is the operation §9 already defines; revision 2 had no
  method for it. `nominal` is a `u16`. With p, q < 2^16 and `rem` < q, the
  product `n·p + rem` is below 2^32 and is computed in `u64`; the quotient
  fits the `u32` returned. `charge(0)` returns the floor, 1. A longer run
  is charged in parts. A core never charges a bus cycle: the composition
  debits it once, at grant.
- **`OBSERVED` and `probe`** are optional. `ProbeEvent` is defined in
  ADR-0004 §9. An implementation may answer a probe by lowering `until`
  to the caller's `now`, so that the caller yields at its next stop
  point. That is a **local yield**. It does not stop any other master, it
  does not undo an effect, and it does not make a canonical cut: the
  only cut is the run target of §7. Revision 4 states the rules a stop
  must meet in §7.1; the protocol built on them is ADR-0004 §9.1.
- **`sample`** carries the timing of an in-cycle sample (§3.1) to the
  core before the cycle completes.
  - The cycle-kind table anchors each in-cycle sample as n clocks after
    `grant`, or as n clocks before the cycle's actual `end`. The second
    moves with every wait; it is `Open` while `end` is open. The first is
    legal only at or before the point where that kind inserts waits.
    Offsets are scaled by the `scale` function of §9. A composition
    validates its table when it is built.
  - The record (§4.3) latches the sample's edge at grant with the other
    timing, and holds whether the core has consumed it. Both are machine
    state. A core calls `finish` only after taking the sample, so the
    first `finish` of a `seq` marks it consumed.
  - `cycle` returns `Access::Done` for a kind with an in-cycle sample
    only if the cycle's effect changes no line in the calling master's
    input set. `Cycle.sample` is then the edge of a sample the core still
    owes, as a phase of its own under its bound. Otherwise it returns
    `Granted`.
  - While a master's own effect at e is unapplied, no in-cycle sample of
    that master at an edge after e is allowed. A sample and an effect on
    one edge follow the instant law (§3.2): the sample sees the state
    before.
- **`LineSink` is unchanged.** ADR-0004 r1 asked for a generic parameter
  on `Target::change` and `Device::advance`; the review found it an
  optimisation and not a scheduling requirement, and ADR-0004 r2 withdrew
  the request. `&mut dyn LineSink` stays the contract. A composition may
  add a statically dispatched path where a measurement justifies it.

### 4.3 The transaction record

One record per master (one per beat for a hold engine). It is machine state.

| state | bus | target | the core gets | reissue after a restore |
|---|---|---|---|---|
| Idle | — | — | — | — |
| Posted | free | unchanged | `Access::Posted` | `cycle` with the same `seq` returns the current state; nothing was charged |
| Granted | occupied from `grant` | unchanged | `Access::Granted`, then `Finish::Pending` | same; the latched values are used, nothing is recomputed |
| Effected | occupied to `end` | sampled and changed, once | `Finish::Done` | the retained data and status are returned; the target is not touched again |

`Finish::Done` returns the record to Idle. A core commits the result before
its next stop point, so no cut can fall between the two.

**Latched at grant**: the decoded target, the address, size and write data,
`grant`, `effect`, `end` (or open), and the clocks charged for the cycle
(§9), debited once. **Retained at effect**: read data and status, until
`Finish::Done`.

**Revocable until grant.**

- *Posted* is revocable without trace: a reset of its master cancels it, a
  map change redirects it (§3.4).
- *Granted, open* can be cancelled only by a reset of its master. The bus is
  released at the first edge of the master's clock strictly after the reset
  change, and the target is unchanged.
- *Granted with a scheduled effect* is irrevocable. Occupancy through `end`
  stands and the effect is applied, even if the master is reset in between;
  the result is then discarded. This is `placeholder`: what a real bus and
  target do when the cycle's master is reset between grant and effect is an
  unknown to file (§14). A spec may suppress the effect. It may not shorten
  committed occupancy, because other masters' bounds rest on it.

*Failing scenarios (review 5).* Grant 2, effect 8, end 10, cut at 5:
revision 1's `Yield` said both "nothing changed" and "the bus is reserved",
and an inline step from 2 to 10 wrote the target past the cut. Now the cut
holds a Granted record, an occupied bus and the old target. A core restored
mid-cycle reissues with the same `seq`: a read-to-clear register is read
once, and the cycle is charged once.

### 4.4 Arbitration at one instant

- A request is granted at t only when every other toucher of every bus it
  needs is in one of these positions: its frontier is > t; it is inside a
  transaction (it cannot start another before `end`); it is Dormant or in an
  open wait (E5); or it is Posted on that bus with `earliest` = t, which
  makes it a **contender**. A Running toucher whose next phase is at t is
  run first. Posting changes nothing, so this discovery has no side effect.
- Among contenders `Arbiter::wins` decides: the bus priority table where a
  spec gives one, else the current holder, else `TiePolicy.rank`. The order
  in which the scheduler happened to run the masters plays no part.
- A request for several buses is granted only if it wins on every one. If
  the winners differ per bus, the request that wins on the first of those
  buses in the composition's bus order (`TiePolicy.bus_order`,
  `placeholder`) is granted and the others wait. Nothing is occupied
  partially.
- Losers stay Posted. Their `earliest` is recomputed from the new occupancy.

*Failing scenario (review 1).* Two CPUs both reach tick 10 and both discover
a request for one bus. Rank says A; the bus's own priority says B. Revision
1 granted whichever the scheduler ran first, because a frontier of 10 does
not say whether a CPU will request at 10.

---

## 5. Cores: batching to a bound

The **bound** of master X is the first of its own edges at which a phase is
not allowed:

    a phase of X at edge e is allowed iff
        e is before the run target T (§7), and
        e ≤ b for every start bound b among X's influencers, and
        e < b for every change bound b among them

A **start bound** is the frontier of an influencer that is Running or
Posted: whatever it changes next, it changes strictly after that edge,
because `grant < effect`. A **change bound** is a scheduled effect, a device
output change, a stage transition (§6), a pending host event that bounds X
(§3.6, rule 4), or the derived bound of a Dormant or open-wait influencer.
On a tie between the two kinds the bound is a change bound. Before a master
runs, the devices that drive its inputs are advanced to its `now`, which
the rule allows.

```rust
pub struct Limit { pub until: u64, pub steps: u32 }   // until: X's own edges, exclusive
pub enum Stop { Bound, Blocked, Dormant }             // Blocked: Posted or `finish` pending

pub trait Master {
    type Inputs;                           // one `Received` per input line of this CPU (§6)
    fn now(&self) -> u64;                  // local edge of its next phase
    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Self::Inputs, limit: Limit) -> Stop;
    fn skip_to(&mut self, edge: u64);      // dormant states only, closed form (§5.1)
}
```

What a core must guarantee:

1. **Stop before every phase.** A sample that was taken is core state and is
   not taken again. `cycle` returning `Posted` and `finish` returning
   `Pending` change nothing in the core; it returns `Blocked` and calls
   again with the same `seq`.
2. **Resumable at every stop point**, including mid-instruction, with plain
   serialisable state. Every stop point is a legal savestate point.
3. **Bound discipline.** A phase at edge e executes only if e < `until`. The
   core re-reads `bus.until()` after every bus call. Work between phases is
   not bounded: a step that starts before the bound may end after it. There
   is no first-step exception.
4. **Observe only at phases.** The core reads lines only from `inputs`, and
   only at the sampling points its spec defines; each is a stop point.
   `inputs` holds what a sample reads from each line (§6: the level, and
   for the lines that have them the edge count and the edge since which
   the level has stood) at every edge before `until`. Decode goes through
   the bus, at the start of the access.

   *Failing scenario (review 3).* A Z80 M-cycle starts before the 68000
   changes BUSREQ and samples BUSREQ at the rising edge of its last T-state
   (crates/top-z80/src/engine.rs §7.5, A-24). With frozen entry levels and a first step that is
   always allowed, the sample saw the old level. Now the sample is its own
   phase: it is refused at the bound, the change is applied, and the core
   resumes with the level that edge really sees. The same holds for INT,
   sampled at instruction boundaries and at the last T-state of each HALT
   dummy cycle (crates/top-z80/src/engine.rs §7.3, §7.4).
5. **Split invariance.** `run` to B1 then to B2 is indistinguishable from
   `run` to B2. Bounds and the run target are bounds, not events.
6. **Dormancy is declared and proved** (§5.1).
7. **Time only through `charge`** (§9).

How this meets the P1b findings: the scheduler is not called per private
step (the per-step cost is one compare against the bound), and a bus cycle
that is legal now, a line write included, completes inline instead of on a
general path.

### 5.1 Dormant masters

Revision 1 let any core that "cannot step" jump to its horizon in O(1). That
is sound only for a state with no observable activity.

A core state is **dormant** only if its spec proves all of this: until an
input changes, the master starts no bus cycle; its sampling points lie on a
fixed grid; and its architectural state after n clocks is a closed form
(`skip_to`), shown equal to n stepped clocks by a test. Then `run` returns
`Dormant` and:

- The master leaves the set of sources. Its frontier is derived from its
  wake set and is exclusive (E5).
- When a change on a wake-capable line becomes visible at one of its grid
  samples, the composition skips it to that sample and runs it. The sample
  is strictly after the change.
- At every cut (§7) a dormant master is skipped to its last grid point
  before the cut, so the hashed state is canonical.

Every other state that looks halted is a Running master that executes its
steps.

Classification of the Mega Drive Z80, from `crates/top-z80/src/lib.rs`:

| state | dormant? | why |
|---|---|---|
| held in reset | yes | nothing executes; buses tri-stated (§13.2) |
| bus granted (BUSACK) | yes | nothing executes, R does not increment, refresh stops, interrupts are not accepted (§7.5, §8) |
| HALT, PC in `$0000`–`$3FFF` | yes, by closed form | each dummy M1 is 4 T and adds 1 to R bits 6–0; exit is sampled at each dummy M1's last T-state; the fetch reads private RAM and discards it (§7.4, §8, §11). `skip_to` adds the count to R and lands on the sampling grid |
| HALT, PC anywhere else | no | each dummy M1 fetches through the normal decode (§11); in the bank window or at `$7Fxx` it is a 68000-bus cycle that stalls the Z80 and steals 68000 time (§14.3) |

ADR-0004 lists the dormant states of every other core (68000 STOP, SH-2
SLEEP and standby) with the same proof obligation.

*Failing scenarios (review 2).* (a) A can wake B at 10; B can act on C's
resource at 11. With B dropped from the check, C commits at 12 first. B's
frontier is now bounded by A's, so C waits until A has passed 10 or woken B.
(b) C and halted B are tied at 10 and rank puts B first; nothing dispatches
B and C waits forever. A dormant bound is exclusive and is never a source,
so C proceeds. (c) Every CPU sleeps until a timer at 20: the loop of §3.5
picks the device. (d) A halted Z80 skipped to the horizon loses R and, with
PC in the bank window, bus cycles.

---

## 6. Lines and interrupts

A line is a level. Each (line, receiver) pair has a **receiving record**,
which is machine state. It has a source side, a filter and a received side.
Revision 4 replaces the boolean latch of revisions 2 and 3 with an edge
count, and adds one filter kind.

```rust
pub enum Filter   { Direct, Stages(u8), EqualSamples }   // board table, per (line, receiver)
pub enum EdgeRule { None, Into(u8) }                     // board table: a change of the received level to this value counts

pub struct Receiving {
    pub level: u8, pub prev: u8, pub changed_at: Time,   // source side: the driven level, the one before, when it changed
    pub taps: [u8; N_TAP], pub tap_edge: u64,            // filter: what the receiver's clock has sampled, and through which edge
    pub seen: u8, pub seen_at: u64,                      // received level, and the receiver edge at which it was taken
    pub was: u8,  pub was_at: u64,                       // the received level before that one, and its edge
    pub edge_id: u64,                                    // r4: qualifying edges of the received level so far
}
pub struct Received { pub level: u8, pub since: u64, pub edge_id: u64 }   // what one sample reads from one record
```

- **Changes.** A line changes at the `effect` of a cycle, at a device
  output transition reported through `LineSink`, or by a host event (§3.6).
  The change is applied under the ordering rule: the receiver's frontier is
  ≥ its time. It sets `prev ← level` (unless `changed_at` already equals
  this instant), `level`, and `changed_at`. Two sources changing one line
  at one instant apply in tie order.
- **The received level** is what a sample reads. The filter says when it
  follows the source. The kind is a board-table entry, so it is machine
  identity (§8).

  | kind | the received level | where it applies |
  |---|---|---|
  | `Direct` | is the source level. `taps`, `seen` and `was` are unused and zero | the default; revision 3's depth 0 |
  | `Stages(d)`, d ≥ 1 | d flip-flops on the receiver's clock. At each of its edges the first takes what a `Direct` sample at that edge would read and the others shift. The received level is the last | depth from `TiePolicy.crossing_delay`. Which lines have one is U-0059; the structure is `placeholder` |
  | `EqualSamples` | at each edge g of the receiver's clock, let x be what a `Direct` sample at g would read. If x equals the value taken at the edge before, the received level becomes x. Then the tap takes x. A value that differs from the one before it leaves the received level alone | the `/IPL2–0` pins of a 68000, as one three-bit line: crates/top-m68000/src/engine.rs §6.3, `consensus` of two implementations, not measured on a board |

- **Samples.** A sample at s reads the latest received level taken
  strictly before s (E3). Under `Direct` that is `level` if s >
  `changed_at`, else `prev`. Under a clocked filter it is `seen` if s >
  `seen_at`, else `was`, and `since` is `seen_at` or `was_at` to match: the
  receiver edge at which that level was taken. Under `Direct`, `since` is
  0; no rule reads it there. Sampling happens at the core's sampling
  points; a pulse on a `Direct` line that begins and ends between two of
  them is missed, as on hardware.
- **A filter runs on the receiver's clock, not on the core.** Its edges are
  every edge of the receiver's `ClockDef`, whatever the core is doing:
  executing, inside a bus cycle, Dormant, or held in reset (`placeholder`).
  A cost ratio does not move them (§9). Its samples are not phases of the
  master and add no stop point. The record evaluates them lazily, before
  every source change and every sample: after a source change at t the
  received level can change only at one of the first d edges strictly
  after t under `Stages(d)`, and only at the first or second under
  `EqualSamples`. A tap sample on the instant of a source change reads the
  level before it (E3). A pulse shorter than one receiving clock never
  enters a `Stages` chain, and a value that does not stand across two
  consecutive edges never passes `EqualSamples`. Where the pins are
  sampled inside the clock period is a table offset, `placeholder` 0.
- **Stage transitions.** The edge at which the received level of a clocked
  filter will next change is a stage transition: a change bound for the
  receiver and a source in the loop of §3.5. It moves `was ← seen`,
  `was_at ← seen_at`, then `seen` and `seen_at`. A source change at t can
  move a pending transition only to an edge after t, so the receiver's
  frontier does not decrease.
- **The edge count.** A line its spec marks edge-sensitive has an
  `EdgeRule`. At each instant at which the received level changes, from a
  to b, `edge_id` goes up by one if a ≠ v and b = v for `Into(v)`. Under
  `Direct` the change of an instant is from `prev` to the final `level`, so
  two source changes at one instant count once or not at all, in either
  tie order. A sample that reads the earlier received level reads the
  earlier count: `edge_id` less one if the change at that instant
  qualified. The count does not wrap: it goes up no more often than the
  source side changes, and §2.1 bounds that.
- **The receiver never writes its record.** There is no clear. A core
  accepts an edge by keeping the count it read: ADR-0004 §2.3 holds
  `accepted` in core state, an edge is pending while the count read
  differs from it, and a reset of the core sets `accepted` to the count it
  reads. So a record changes only through its source side and its
  receiver's clock, and a restore, a reissued `Posted` request or a
  repeated `finish` cannot acknowledge anything twice.
- **Asynchronous lines.** Reset, and any other line a spec declares, is not
  sampled. It acts on the receiver at its first stop point strictly after
  the change, and cancels a Posted request or an open wait at the first edge
  of the receiver's clock strictly after it (§4.3). How finely a reset
  aborts work inside a step is a spec item.
- **Devices.** `advance` reports every output transition it passes, with its
  time and in order. A final level is not enough.
- **At power-on** `prev`, the taps, `seen` and `was` hold the line's
  inactive level and `edge_id` is 0 (`placeholder`; the reset state of
  each filter is U-0059).

*Failing scenarios (review 4).* (a) A source transition at 8 is due at the
receiver's edge 12 and the run is cut at 10: the cut holds the old receiving
level in `seen` and the new one on the source side or in a tap. Revision 1
had one level and no place for the second. (b) A line is asserted and released before the
receiver next runs. A level-only snapshot showed nothing; the count keeps
the edge.

*Failing scenarios (revision 4).* (c) *The latch.* An edge-sensitive input,
such as a Z80's NMI (crates/top-z80/src/engine.rs §7.2), has an edge at 4. The core's sample at
8 reads the latch and accepts. A second edge falls on 8. By E3 the sample
at 8 does not see it. Revision 3 then has the core clear the latch, at 8 or
later, and the edge of 8 goes with it: one NMI is lost. A clear tied to the
grant of the first response cycle (ADR-0004 r1) loses every edge before
that grant, and a `Posted` reissue of that cycle clears again. With the
count, the sample at 8 reads 1 and the core keeps 1; its next sample reads
2. (d) *The filter.* A 68000 has clock edges at 0, 21, 42, 63 and 84. Its
`/IPL` code is 0, becomes 6 at 30 and 0 again at 50: a source cleared one
clock after it asserts, or two pins that move a clock apart. The edge at
42 samples 6 and the edge at 63 samples 0. `Direct` shows the 6 to a
`POLL` at 42. Under `Stages(2)` the received level is 6 from 63 to 84 and
a `POLL` at 84 reads it; with a mask below 6 the core takes a level-6
interrupt and runs an acknowledge cycle for a level nothing asserts. No
depth of `Stages` removes that; it only moves it. Under `EqualSamples` the
samples at 42 and 63 differ, those at 63 and 84 are both 0, and the
received level never leaves 0. A 6 that stands is received at 63, the
second edge that samples it, and is read by any sample after 63. Making
the two pin samples phases of the core would also work, at the price of a
stop point on every clock of every 68000. ADR-0004 §3.4 keeps one `POLL`
per instruction and reads the filter's result.

Further rules:

- Acceptance latency is the core's business (for the SH-2, Table 5.8 of the
  hardware manual, `official`, `sh2-deep-dive.md` §4.3). Acknowledge cycles
  are ordinary bus cycles.
- Bus request, reset and halt are lines. A master released by a change at t
  resumes at its first sample strictly after t. With `effect = end` this
  gives P1's resume timestamp, except when the release falls exactly on the
  released master's sampling edge, where P1 resumed on that edge and this
  contract resumes one sample later. It does not give P1's visibility, which
  was at the writer's grant.
- A pin a CPU drives itself (a RESET instruction, a halt output) is a
  transaction on the line set it drives, with `grant < effect` like any
  other.

---

## 7. Exact mode and the lockstep contract

**Exact mode** is the same scheduler, cores, devices and arbiters with three
table changes: every step also touches one `Global` resource; every master's
influencers are all masters and all devices; `Limit.steps` is 1. So every
phase of every master executes in global time order. Private steps still do
not go through a physical arbiter (`P1`: doing so would move occupancy and
the logs would differ). How a build selects the mode is ADR-0004's decision
(Fable §1.2 f proposes a second instantiation of the system loop, so that the
hot path has no mode branch).

**What lockstep gives.** Evidence, on the paths a suite exercises, that the
resource table is complete, that what decode calls private is private, and
that batching is split-invariant. It is not a proof of completeness. It says
nothing about the chips, which both modes share, and nothing about an error
both modes share (§12).

**The canonical cut.** A run target T is exclusive. The state at the cut is
the state after every phase with a time before T and before any phase at or
after T:

- Every master has executed exactly the steps whose phase is before T. The
  private remainder of the last one runs to its next stop point, so `now`
  may lie after T. `now` is the next CPU edge and is distinct from the last
  processed phase.
- Every record is as it stands. Grant 2, effect 8, end 10 and T = 5 give a
  Granted record, an occupied bus and an unchanged target. A cycle completes
  inline only if its effect is before T.
- Every device is advanced to T: transitions before T are reported, none at
  T. Dormant masters are skipped to their last grid point before T.
- Every host event with a time before T is applied. Those at or after T
  are pending and are part of the state (§3.6).
- A phase exactly at T belongs to the next run.

**What is compared.**

1. **Per-master event streams.** Fast mode emits events out of global time
   order (a leader runs ahead), so there is no single log. Each master has
   its own stream, in its own order:

   ```rust
   pub enum Event {
       Cycle { seq: u32, target: TargetId, kind: CycleKind, addr: u32, data: u32,
               status: CycleStatus, request: u64, grant: u64, effect: u64, end: u64 },
       Seen  { line: LineId, level: u8, edge_id: u64, at: u64 },   // first sample that reads a new level or a new count (§6)
       Input { kind: InputKind, at: u64 },                    // accept, dormant, wake, reset, cost change
   }
   ```

   Private steps emit nothing.
2. **Per-resource application streams.** Every resource with two or more
   touchers has its own stream, in the order things were applied to it:

   ```rust
   pub struct Apply { pub source: SourceId, pub class: Class,   // Sample | Change | Start
                      pub at: Time, pub order: u8,              // position inside the instant
                      pub addr: u32, pub written: u32, pub sampled: u32, pub status: CycleStatus }
   ```

   Streams of different resources are not ordered against each other, so
   independent resources stay independent. A `source` is a master, a
   device, a stage transition or the host (§3.6).

   *Failing scenario (review 6).* Two masters write A and B to one
   dual-port latch at the same effect time. A later write clears it before
   the hash. Each master's `Cycle` events and the final state are the same
   for either order, and a plain latch emits no line event. A read between
   the two writes would have told the executions apart. The latch's stream
   now holds both changes in applied order and the mismatch is reported at
   the second write.
3. **State hash at canonical cuts**, records and receiving records included.
4. **Audit lockstep.** In an audit build `Apply` is emitted by the storage
   object itself, below decode, for every storage object, those classified
   private included. A private object whose stream names two masters is a
   table error without any comparison. The mutant-table test (§11) runs in
   audit mode: otherwise both modes use the same mutated decode and suppress
   the same events.
5. **A hand-computed trace.** P2 starts from a short scripted trace with a
   bank change, a pending effect and a run cut, whose resource order and
   cut state are written out by hand. It is the one expected result that
   does not come from the shared code.
6. **Never frame hashes alone**: a wrong grant followed by an overwrite
   leaves the frame intact.

Streams are compared element by element. The report is the mismatch with the
earliest exact time across streams, with the differing fields and the seed.
Hashing is streaming FNV-1a per stream, combined in stream order.

### 7.1 Stops: the only cut is a run target

Added in revision 4. Revision 3 defines the cut for a target the host
chose in advance. A breakpoint, a watchpoint and a single step choose
their place during the run. These rules say what they get.

1. **There is one kind of cut.** A state of the machine may be saved,
   hashed, compared, shown or continued from only at the canonical cut of
   a run target. A bound, a step limit, a `Blocked` return, a lowered
   `until` and a probe are not cuts (§4.2).
2. **A stop request is a time, never a state.** Whatever asks for a stop
   yields a cut time T:

   | the request is raised | T | at the cut |
   |---|---|---|
   | before a phase at edge e of a master: an instruction about to start, an access about to be issued | e, in that master's domain | the phase has not executed |
   | after an effect or an acceptance at time a | the first MD tick strictly after a | the effect is applied, once; its record holds the result |

   Which probe raises which kind is ADR-0004 §9.1.
3. **Nothing moves a master backwards.** The contract has no operation
   that produces the cut at T from a state in which something at or after
   T has happened. *Something has happened at or after T* when a master
   has executed a phase at an edge at or after T, a change at or after T
   has been applied (an effect, a device output change, a stage
   transition, a host event), a device has been advanced beyond T, or a
   dormant master has been skipped beyond its last grid point before T. A
   pass in which none of this is true is **clean at T**.
4. **The run target may be lowered during a run**, to the least cut time
   requested so far. The loop of §3.5 then continues until its least bound
   is at or after the new target. By then every phase before it has
   executed, so every request with an earlier cut time has been raised,
   and each lowers the target again.
   - If the pass is clean at the final target T, the loop ends as §3.5
     says and the state is the canonical cut at T.
   - If not, the pass is **provisional**. The machine is not at a cut. The
     only operations defined on it are a load and a power-on. Its streams,
     its counters, its output and its effects are discarded with it.
5. **The cut after a provisional pass is made by a run.** A state saved at
   an earlier cut is loaded and run to target T, with stop requests not
   honoured. That is an ordinary run to a target, so its end is the
   canonical cut at T and nothing new has to be proved. The scheduler
   keeps no checkpoint of its own: which state is loaded, and when it was
   saved, is ADR-0004 §9.1 (the anchor) and ADR-0003 §4 (the slot).
6. **T does not depend on the table or on batching.** Every conforming run
   from one cut with the same host events executes the same phases before
   any target (§5, guarantee 5), and a request is raised at a phase. So
   the least cut time is the same under the fast and the exact table and
   under any dispatch order.
7. **The exact table does not make every pass clean.** Two masters can
   have a phase at one instant, and the one that is not stopping may have
   executed its phase first. The condition is rule 3, in every mode.
8. **A provisional pass is in no manifest.** The counters of §10 are those
   of runs that end at a cut.

*Failing scenarios.* (a) Masters A and B do not influence each other, so
the fast table lets A run ahead. A has executed a private phase at 90 when
B's breakpoint is raised at 40 (review 4 of ADR-0004, its §9.1). The cut
at 40 has A before every phase at or after 40. A cannot be brought forward
to it, and nothing can take it back. (b) A and B both have a phase at 40
and A's ran first: the same, in exact mode too. (c) A debugger shows the
state where the probe fired. Under the exact table A stands near 40, under
the fast table at 90. A save taken there hashes differently in the two
modes, no reverse step can land on it again, and a read-to-clear register
A read at 70 is shown cleared at a "time" of 40. With rule 1 that state is
never shown.

---

## 8. Same-instant tie policy

Hardware arbiters have priority, grant history and synchroniser delays that
no spec in this repository states (U-0059). So these are configuration,
recorded as decisions under uncertainty, not as facts:

```rust
pub struct TiePolicy {
    pub rank: [u8; N_MASTER],            // a permutation; the last resort inside a resource's rule
    pub bus: [BusTie; N_BUS],            // Table(spec) | HolderThenRank | Rank
    pub bus_order: [u8; N_BUS],          // which bus decides when a multi-bus request wins on some only
    pub write: [WriteTie; N_RESOURCE],   // order of same-instant changes: Rank | Table(spec)
    pub domain_phase: [u64; N_DOMAIN],   // Epoch::phase at reset
    pub clock_phase: [u32; N_MASTER],    // first edge of each master's clock
    pub crossing_delay: [u8; N_CROSSING],// depth d of each `Stages` filter (§6), receiving-clock edges
}
```

Defaults: rank ascending by master id (68000, Z80, sub-68000, SH-2 master,
SH-2 slave, hold engines); `HolderThenRank` on every bus (the current holder
wins a tie, P1's DMA stand-in); `Rank` for writes; buses in id order; all
phases and delays 0.

- **Not in the policy:** the instant law. That samples see the state before
  an instant and starts the state after it is fixed (§3.2, §16). Nor that
  host events come first among the changes of an instant (§3.6, rule 5).
- `rank` no longer orders "simultaneous independent actions": the dispatch
  order is unobservable (§3.5). It is read where a resource's own rule runs
  out.
- Machine identity is `TiePolicy` together with the resolved board tables
  (clocks, effect offsets, resources, arbiter tables, the filter and edge
  rule of each line, the targets of each host-event kind), the host-event
  capacity, every epoch's ratio and phase, and every cost ratio (§9). The
  fingerprint of all of it is in the session fingerprint, in savestates (a
  mismatch is refused, as in P1), in movies and in netplay handshakes.
- Where a spec gives a real bus priority or write winner it replaces the
  default as a `Table` entry with its citation.
- The scheduler must be correct under any policy: the lockstep suite runs
  under at least ascending and descending rank.
- A run whose streams change when the policy flips depends on a tie. That is
  reportable by the hardware linter.

---

## 9. Overclock

Overclock scales the **cost a master is charged for its own work**. It does
not change any clock.

- `ClockDef.cost` is a ratio p/q with 1 ≤ p, q < 2^16, default 1/1. The
  remainder `rem`, 0 ≤ `rem` < q, is state.
- A core never adds clocks to its time directly. `charge(n)` for n nominal
  clocks computes `total = n·p + rem`. If `total ≥ q` it returns `total / q`
  clocks and keeps `rem = total mod q`. Otherwise it returns **1** and sets
  `rem = 0`. So every step costs at least one clock; the floor forgives the
  shortfall, and it caps the speed-up at one clock per step.
- **A bus cycle is charged once, at grant**, and the result is latched in
  its record (§4.3). A Posted request has charged nothing; a reissue or a
  restore charges nothing more. With nominal intrinsic length L, effect
  offset o (1 ≤ o ≤ L) and in-cycle sample offsets, all in clocks:

      S        = charge(L)                               scaled intrinsic length, ≥ 1
      scale(x) = max(1, ⌊x·S / L⌋)                       one function, no second accumulator
      effect   = max(grant + scale(o), ready_effect)     waits are not scaled
      end      = max(effect + (S − scale(o)), ready)

  `ready_effect` and `ready` come from the target and the arbiter in
  unscaled time. In-cycle samples use the same `scale`, which is monotone, so
  their order relative to the effect is kept; a sample and an effect that
  land on one edge follow the instant law.
- So `grant < effect ≤ end` holds at every ratio, each master's phases still
  strictly increase, and §3.5 needs no separate argument for overclock.

  *Failing scenario (review 7).* L = 2, o = 1, cost 1/4. Revision 1 allowed
  the step to cost zero clocks, so `end` collapsed onto `grant` while the
  unscaled effect stayed one clock later. Now `total` = 2 < 4 gives S = 1,
  `scale(1)` = 1, and `effect = end = grant + 1`.
- Scaled: the master's internal cycles and the intrinsic length of its own
  bus cycles. Not scaled: any wait imposed from outside (bus busy, target
  not ready, refresh, DMA hold), any device, every other master. A master's
  on-chip timers and peripherals are devices on the nominal clock: a timer
  compare that falls between a grant and a stretched end fires on its
  nominal edge.
- The master stays on its clock grid.
- At 1/1 the floor never binds and the arithmetic is the unscaled path. That
  the result is bit-identical to a build without the feature is an
  acceptance test (§11, test 14). It has not been run: P1 had no overclock.
- The ratio is machine identity. It changes at power-on, or at a stop point
  of that master with no transaction open, as a recorded `Input` event; the
  change sets `rem = 0`. A change during a run is asked for by a host
  event and lands as §3.6, rule 6, says. Ratio and remainder are in
  savestates. Which ratios an integrity mode allows is ADR-0005's decision.

---

## 10. Performance budget

There are no target devices. The budget is a pair of CI-tracked metric sets
for the scheduler and arbiters alone, on fixed synthetic workloads per
composition (the P1 bench is the seed) and later on test ROMs.

Every measurement belongs to a **manifest**: workload and seed, composition,
mode, `TiePolicy` and table fingerprint, the split schedule (the list of run
targets), build profile, target triple and, for timings, the runner (CPU
model, governor, pinned core).

| metric | kind | gate |
|---|---|---|
| phases by kind, grants, effects resolved, posts, cross-domain compares | deterministic, independent of the split schedule | exact match with the committed baseline of the manifest; also equal across split schedules, architectures and build profiles |
| scheduler entries (calls to `run`), steps per batch, inline cycles | deterministic, depends on the split schedule | exact match for the manifest's schedule. Extra debugger cuts add entries with identical guest state; that is why the schedule is pinned. A manifest arms no stopping probe, and a provisional pass (§7.1) is counted nowhere |
| stops by cause | same | same |
| ns per contended bus action, scripted two-master loop | timing | budget 40.0 (`P1`: 37 after integer division) |
| ns per private step, scripted single-master drain | timing | budget 5.0 (`P1`: 5 after integer division, see below) |
| host ns per emulated second, generated composition | timing | tracked against the baseline for the same runner; it includes the generators and is not a scheduler share |

A deterministic baseline changes only in the same PR as its cause, with the
reason.

**Stop causes** are mutually exclusive; the first that applies in this order
is counted: `Target` (the run target), `Bound` (an influencer's bound),
`PostedBusy` (the bus is occupied), `PostedTie` (same-instant discovery,
§4.4), `EffectWait` (a toucher is behind the effect), `OpenWait` (the target
is not ready), `Dormant`, `StepLimit` (exact mode). `Target`, `Bound`,
`Dormant` and `StepLimit` stops are entries. Only the four in the middle are
yields.

**Timing protocol.**

- A timing is recorded as two integers, total nanoseconds and event count.
  No quotient is stored or compared rounded. P1b printed `⌊total / count⌋`:
  its 5 lies in [5.0, 6.0) and its 37 in [37.0, 38.0). Whether the 5.0
  budget is met is therefore not known until P2 records totals.

  *Failing scenario (review 9).* A runner at 5.9 ns per private step
  reported 5 and crossed to 6 under background load.
- Statistic: the median of 9 timed runs after one warm-up, compared as exact
  rationals by cross-multiplication.
- Regression: the median exceeds the baseline median by more than the
  tolerance. The tolerance is 5% (`placeholder`) until E15.1 has measured the
  runner's noise over at least 20 baseline runs; after that it is the larger
  of 5% and three times the measured median absolute deviation.
- Rerun: one automatic rerun of the timing job. It fails only if both runs
  exceed.
- Timing failures are advisory until E15.1 has pinned the runner and its
  tolerance. Deterministic gates are blocking from the first real core.

`P1` baselines for the last row, stubs included: 0.097 s (MD), 0.75 s
(MD+32X), 0.26 s (MD+Mega CD), 0.99 s (all five CPUs) per emulated second.
The last figure means the full composition's scheduling and stub generators
together took about one real-time second on that host before any CPU core
existed. It cannot establish the scheduler's own share; the scripted rows
are published for that. §5 is the design response; it is unmeasured until
P2. A timing result is never a statement about a device.

---

## 11. What P1 did not prove, and the tests that must exist

P1 gave evidence for the rule on open-loop stubs with a static table. It did
not prove:

| # | not proven by P1 | why |
|---|---|---|
| 1 | live decode and map changes (§3.4) | open-loop generators cannot reclassify an access |
| 2 | the effect edge and the transaction record (§4) | P1 published writes at grant and had no pending state |
| 3 | batching inside a core, inline legal cycles, split invariance (§5) | P1 drained stub hits; its log was in global order |
| 4 | dormant masters and wake propagation (§5.1) | P1 dropped halted masters |
| 5 | the instant law and same-instant arbitration (§3.2, §4.4) | ties broke by master id |
| 6 | real arbiter tables: refresh, DMA, SH-2 handover, banked Z80 under DMA | placeholders; U-0005, U-0006, U-0043, U-0049 |
| 7 | sub-tick phase, a non-nominal ratio, a third domain | whole-tick phases, one ratio, two domains |
| 8 | real devices and `next_output_change`; receiving records (§6) | one square-wave stub; lines were bits in a data word |
| 9 | interrupt sampling, acceptance, acknowledge | same |
| 10 | overclock (§9) | absent |
| 11 | order of application at a shared resource (§7) | one log, in global order |
| 12 | cost with real cores | every number includes a stub generator |
| 13 | edge counts and the equal-samples filter (§6) | lines were bits in a data word; no filter, no edge-sensitive input |
| 14 | stops, lowered targets and provisional passes (§7.1) | every run target was chosen in advance |
| 15 | host events (§3.6) | absent |

Tests the real cores and compositions must add, in this order. Each runs
fast against exact on every composition it applies to. A scripted test also
states its expected result by hand.

0. **Hand-computed trace** (§7, item 5): a bank change, a pending effect and
   a run cut; then the same trace under varied batching, rank and phase.
1. **Closed-loop lockstep (live touch sets).** Programs whose next resource
   depends on a value read: a flag poll that branches to a different bus;
   Word RAM hand-over; Z80 bank switched into 68000 space mid-run; PRG-RAM
   bus request and release; 32X adapter enable and ROM-view changes; SH-2
   cache enable, purge and cache-through. Phase-swept across the lcm of the
   clocks involved, on both sides of each collision, with sub-tick phases on
   compositions that have a second domain.
2. **Decode boundaries.** A Z80 bank write followed by a window read in one
   batch, with a run split before, on and after the write's effect. An
   ownership change between a waiting request and its grant, under
   `ReevaluateAtGrant` and `LatchAtRequest`. A device rescheduled (a timer
   reload) by the running master and by another master.
3. **Sample points.** BUSREQ changing inside a Z80 M-cycle, on each side of
   the last-T sample and exactly on it. A sample inside a cycle whose effect
   is still pending. A run split at each of those edges.
4. **Mutant table**, in audit mode. Mark one shared target private, remove
   one influencer, remove one toucher of a device, one at a time. Lockstep
   must fail and name the first event. A suite that still passes has no
   teeth.
5. **Effect-edge sweep.** A sampler at every edge of `[grant, end]` of a
   writer's cycle, for `effect` at grant + 1, mid-cycle and end. A
   single-bus control register sampled by a master that never uses that
   bus.
6. **Same instant.** Two masters that discover a request on one bus at one
   edge, with the bus priority opposite to rank. Bridge requests whose
   winners differ on two buses. A release and a grant at one edge. An effect
   and the next start on the same target at one edge. A read and a write of
   one location at one instant. Two writes to a dual-port latch at one
   instant followed by a clear, with the order reversed by injection: the
   mismatch must be at the write.
7. **Dormancy and wake.** Z80 HALT from RAM, stepped against skipped: R,
   time and exit edge. HALT with PC in the bank window: not dormant, every
   dummy M1 on the 68000 bus. BUSACK: R frozen. A three-master wake chain (A
   wakes B at 10, B acts on C's resource at 11, C wants 12) under both
   ranks. Every master asleep until a timer at 20. A mutually dormant pair
   with one external wake.
8. **Lines.** A synchroniser with a cut between the source change and its
   arrival. Two transitions between two receiver samples, on a level-sampled
   and on an edge-counted line. A pulse shorter than the receiving clock. A
   reset during a Posted wait, during an open wait, and between grant and
   effect. Revision 4 adds: a second edge on the instant of the accepting
   sample, and one between acceptance and the first response grant, each
   taken once; two source changes at one instant under both tie orders
   give one count; the `/IPL` trace of §6 (d) under `EqualSamples`, with
   the code held one clock and held two, and a cut and a restore between
   the two samples; the filter clocked while its master is Dormant and
   inside a bus cycle, lazy against stepped edge by edge.
9. **Transactions and cuts.** For a scripted cycle with grant 2, effect 8,
   end 10: a cut before, on and after each of the three edges, the state at
   each compared with a hand expectation, and the continuation from each
   equal to the uninterrupted run. Restore into a fresh instance. A
   read-to-clear target read exactly once. The charge debited once. The same
   mid-instruction, mid-DMA and in an open wait.
10. **Split invariance.** Random bounds and random run targets give
    identical streams, state hashes and split-independent counters.
11. **Tie policy both ways.** Lockstep holds under ascending and descending
    rank; a scripted same-instant case shows the winner moves.
12. **Injected errors localise.** One grant's `end` moved by one clock (kept
    from P1), one `effect` moved, one `next_output_change` reported late,
    one missing bound invalidation after a device reschedule, one swapped
    application order. Each is reported as the first mismatch.
13. **Device properties.** Advance associativity, reported transitions
    included; `next_output_change` never later than the real next change.
14. **Overclock.** 1/1 bit-identical to a build without the feature. The
    L = 2, o = 1 case at a fast ratio. Other ratios hold lockstep. Ratio,
    remainder and an open transaction through a restore. A timer compare
    inside a stretched cycle fires on its nominal edge. A ratio change
    clears the remainder.
15. **Epoch invariance.** Rebase on against off (kept from P1); sub-tick
    phases; a non-nominal power-on ratio.
16. **Determinism.** Identical streams and hashes across x86-64 and ARM64,
    debug and release, traced and untraced.
17. **The §10 metrics**, from the first real core onward.
18. **Stops** (§7.1). A leader at 90 and a request at 40: the pass is
    provisional, and the state after the replay equals an ordinary run to
    40. Two masters with a phase on the stopping edge, under the exact
    table. A request found while the target is being lowered replaces it.
    A before-request and an after-request on one read-to-clear access:
    untouched in the first cut, cleared once in the second. The cut time
    found is equal under the fast and the exact table and under random
    bounds. A single master is clean and needs no replay.
19. **Host events** (§3.6). The pad trace of §3.6 (a) with the run unsplit
    and split before, on and after 50: equal streams. A reset event
    pending against a Posted master and against a Dormant one. An event
    and a master's effect on one resource at one instant: the event
    first. Two events at one instant in acceptance order. An event stamped
    before the cut is refused. A full queue refuses, and a run to a target
    after the earliest event makes room. A cost-ratio event that arrives
    inside a transaction lands at the first stop point after it. Frontiers
    never decrease across a run boundary at which an event is accepted.

---

## 12. Consequences and known risks

- Every CPU core must stop before each sample, each `cycle` and each
  `finish`, and resume there. This is the cost ADR-0004 has to pay; nothing
  here works without it. It is more stop points than revision 1 asked for.
- The leader/follower structure is not declared anywhere. It falls out of the
  influencer table. If a spec finds a line an SH-2 or the sub-CPU drives into
  the main 68000, the table gains an entry and that pair alternates more
  often; the contract does not change.
- The static capability sets over-serialise where ownership could prove more.
  Under leader/follower this costs a compare, not a yield. If P2 shows
  otherwise, narrowing is a later ADR with its own evidence.
- `effect = end` is a guess that changes observable interrupt and flag timing
  by up to one bus cycle. It is the largest `placeholder` in this document.
- The instant law removes a degree of freedom on purpose. It moves one
  timestamp against P1 (a release exactly on the released master's sampling
  edge, §6).
- Same-instant resolution (E1, E2, E4) is the most intricate part of the
  contract and both modes share it. Lockstep cannot see an error in it. The
  hand-computed trace and the scripted tests of §11 are the only checks.
- Transaction records and receiving records add machine state and a second
  check on every effect. Unmeasured.
- A stop that is not clean costs a load and a second run to the cut
  (§7.1). The scheduler pays nothing for this in a run that arms no stop;
  ADR-0004 §9.1 has the cost of one that does.
- Every master a host event bounds stops at that event's time. Events are
  few per frame, so this is a batch split and not a rate. Unmeasured.
- The `/IPL` filter is evaluated at source changes and at samples, not per
  clock. That rests on the closed form of §6, which test 8 checks against
  edge-by-edge stepping.
- The overclock floor caps the speed-up of bus-bound code at one clock per
  bus cycle (§16, item 1).
- Exact mode cannot detect an error shared by both modes: a wrong arbiter
  table, a wrong effect offset, a wrong tie. Only hardware evidence can.
- Follower islands remain a deterministic function of the leader's access
  stream, so worker threads stay possible later. Not in v1.

## 13. Alternatives considered

- **One integer timeline with the CD domain floored onto it** (Fable §2.3).
  Rejected on correctness: P1's false tie and early grant. It was not faster.
- **A global tick at the least common multiple of all crystals.** Rejected:
  the ratio is configuration, so no such grid exists.
- **Two scheduler implementations** (fast and exact). Rejected: they would
  have to agree, and the test would check the pair instead of the table.
- **Speculate and roll back** (optimistic ordering). Rejected: snapshot cost
  on every mis-speculation, and nothing in the rule needs it.
- **Clock-step every master.** Rejected on cost (Astra's budget: 30 host
  cycles per guest clock alone is 2.09 G cycles per emulated second).
- **Writes visible at grant** (P1) or **at end as a fixed law.** Rejected in
  favour of an explicit effect edge, because the strobe position is a
  hardware fact that differs per bus and must be able to enter as data.
- **A plain level per line** (revision 1). Rejected by the review: it cannot
  hold a pending delivery across a cut or an edge between two samples.
- **A queue of timestamped transitions per line.** Rejected: the ordering
  rule bounds what can be pending to one change and the synchroniser
  stages, so a fixed-size record is enough (§16, item 3).
- **A boolean edge latch that the receiver clears** (revisions 2 and 3).
  Rejected in revision 4: the record then has a second writer, and the
  clear races the next edge (§6, scenario c).
- **The `/IPL` filter as two flip-flop stages, or as two samples taken by
  the core.** Rejected: the first passes a one-clock code and the second
  puts a stop point on every clock (§6, scenario d).
- **A stop where the probe fires**, with the other masters "brought to"
  that time. Rejected: a master that is ahead cannot be brought back
  (§7.1).
- **Global phase order whenever a stop is armed.** It makes most passes
  clean and still not all (§7.1, rule 7), and it costs the exact table's
  speed for the whole run. ADR-0004 §15 rejects it as the general rule;
  it remains what exact mode does.
- **Host events applied only at cuts.** Rejected: an event stamped inside
  a frame would move to a frame boundary, or the result would depend on
  how the host split the run (§3.6, scenario a).
- **An unbounded host-event queue.** Rejected: the size of a state is
  fixed at power-on (ADR-0003 §5.4).
- **The map frozen for a batch** (revision 1). Rejected: a master changes
  its own map.
- **Halted masters leave the ordering check** (P1), or **skip to the horizon
  whatever they are doing** (revision 1). Rejected, see §5.1.
- **Scheduler rank decides same-edge winners** (revision 1). Rejected: a
  frontier does not say who will request; §4.4.
- **A configurable same-instant sample/change winner.** Rejected: two
  masters that each see the other's same-instant change have no consistent
  order (§16, item 4).
- **Per-resource or per-phase frontiers.** Not needed in v1: one frontier
  per master plus the bound kinds of §5 carry every case in §3.5.
- **Overclock by shortening the clock period.** Rejected: on-chip timers and
  PWM would speed up with it (Fable §2.3).
- **Zero-cost steps under overclock** (revision 1). Rejected, §9.
- **A mid-run ratio change by re-origin** (revision 1). Withdrawn, §2.4.
- **Per-device frame-time targets.** Withdrawn by the owner (2026-11-29).

## 14. Follow-ups outside this file

This ADR edits no other file, with one exception: revision 4's task had
the cross-references of ADR-0003 and ADR-0004 aligned with it, and each
of those files records what changed in its own revision history. For the
orchestrator:

**New unknowns to file.** Filed 2026-11-29.

- Effect edge per bus and target — [U-0120](../unknowns/U-0120-all-bus-effect-edge.md)
- Mega CD oscillator frequency and the sub-CPU divider — [U-0121](../unknowns/U-0121-mcd-oscillator-and-subcpu-divider.md)
- Reset of a master between grant and effect — [U-0123](../unknowns/U-0123-all-reset-between-grant-and-effect.md)
- Decode latched at request, or followed while the request waits — recorded on [U-0021](../unknowns/U-0021-mcd-gate-array-wordram-asic-timing.md)
- Which targets answer open, and what readies them — the 32X DREQ slice is on [U-0056](../unknowns/U-0056-x32-dreq-fifo-dmac-failure-conditions.md)
- Duty cycle of the ÷7 and ÷15 clocks, and whether every sample lies on the tick grid — [U-0122](../unknowns/U-0122-all-tick-half-period-div7-div15.md)
- Which same-instant write wins on each dual-port storage — [U-0124](../unknowns/U-0124-all-same-instant-write-winner.md)
- Synchroniser depth, pulse filtering, reset state, and bridge priority — extended [U-0059](../unknowns/U-0059-all-same-edge-grants-reset-phase.md). The 68000 E-clock phase at reset release is on that same entry.
- Cross-references already in the text: U-0059 from §8, U-0025 from §2.1, U-0005 from §5 (Z80 bus-grant phase, crates/top-z80/src/lib.rs B-05).

**Raised by revision 4.** Filed 2026-11-29.

- `/IPL` filter state at reset — extended [U-0059](../unknowns/U-0059-all-same-edge-grants-reset-phase.md)
- Where in the clock period the `/IPL` pins are sampled — [U-0126](../unknowns/U-0126-m68k-ipl-sample-edge.md)
- Whether any other receiver needs an equal-samples filter — [U-0127](../unknowns/U-0127-receiver-equal-samples-other-chips.md)


**Specs.**

- The MD specs must give traceable sources for the YM2612 prescaler and the
  nominal dot-clock dividers (both `provisional` here), and choose between
  the printed and the rational NTSC MCLK. The Z80 divider is now cited
  (crates/top-z80/src/lib.rs §10, B-01).
- Every CPU spec must state its sampling points as offsets inside a cycle,
  and every bus spec its effect offset, open responses and decode latch.

**Other ADRs.**

- ADR-0003 must include in state: epochs, transaction records, receiving
  records, cost ratios and remainders, dormant flags, `TiePolicy` and the
  table fingerprint. Since revision 4 a receiving record is the struct of
  §6, and pending host events are state (§3.6); ADR-0003 §3 has both.
- ADR-0004 must define, per core: the stop points before every sample,
  `cycle` and `finish`; the validity conditions of §3.1; its dormant states,
  each with a closed form and its equivalence test (§5.1).
- ADR-0005 decides which cost ratios an integrity mode allows.

**Owner question.** The overclock floor (§9) caps bus-bound speed-up at one
clock per bus cycle. If a larger factor is a product requirement, §9 and the
progress argument of §3.5 have to be reopened together.

**Tests required by revision 2** (all in §11): 0, 2, 3, 6, 7 and 8 are new;
1, 4, 5, 9, 10, 12, 13, 14 and 15 are widened. P2 starts with test 0.

**Tests required by revision 4:** 18 and 19 are new; 8 is widened.

**Housekeeping.** `docs/adr/README.md`: move ADR-0002 from *Planned* to the
index when this is accepted.

## 15. Review disposition

Every required change of `adr-0002-review-astra.md` is applied. §16 lists
the four points where the remedy differs from the one the review proposed.

| # | required change | where | failing scenario it fixes |
|---|---|---|---|
| 1 | frontiers cover every phase; progress on equality | §3.1 (states, frontier), §3.2 (E1–E5), §3.5, §4.3, §4.4 | a waiting SH-2 reset or redirected at 50 while its grant bound says 100; two CPUs discovering a request at tick 10 with bus priority against rank |
| 2 | quiescence and wake propagation | §3.1, §3.5, §5.1 | A wakes B at 10 and B acts at 11 before C's 12; C tied with a halted B waits forever; every CPU asleep until 20; Z80 HALT loses R and bus cycles |
| 3 | samples, decodes and invalidations inside a batch | §3.4 items 3–8, §5 guarantees 3–4 | Z80 bank write then `$8000` read; request at 8, ownership change at 10, grant at 12; BUSREQ sampled at the end of an M-cycle; a rescheduled timer |
| 4 | effect and delivery independent of port count | §4.1, §6 | a register with effect at 8 sampled off-bus at 4; a transition at 8 due at edge 12 cut at 10; two transitions erasing an edge; a target waiting on a FIFO |
| 5 | exactly-once transaction and canonical cut | §4.2, §4.3, §7 | grant 2, effect 8, end 10 cut at 5; a read-to-clear repeated after restore; a cycle charged twice |
| 6 | order at conflict resources | §7 items 2 and 4 | A and B written to one latch at one instant, then cleared |
| 7 | cost scaling at phase boundaries | §9 | L = 2, o = 1 at a fast ratio: end on grant, effect a clock later |
| 8 | epoch changes | §2.4 | an edge at 1/2 tick under a new denominator of 3 |
| 9 | reproducible CI gates | §10 | 5.9 ns reported as 5; debugger cuts changing entry counts; generator time counted as scheduler share |

Corrections applied: P1 test coverage per composition and whole-tick phases
only (§1); clocks stated as periods, the Z80 divider cited to crates/top-z80/src/lib.rs B-01,
the YM2612 and dot-clock rows marked `provisional`, no board measurement
behind 50 MHz ÷ 4, the 6.82 Hz figure (§2.2); `effect = end` reproduces only
P1's resume timestamp (§6); 1/1 equivalence is an acceptance test, not a
result (§9); "proves" replaced by "gives evidence on exercised paths" (§7).
The optional suggestion is adopted as test 0.

## 16. Disagreements with review

The review's nine required changes are all accepted as problems. In four
places this ADR answers with a different rule from the one the review
proposes, or keeps part of its earlier position.

1. **Zero-length cycles are removed, not specified** (review 7 asks which
   phase wins a zero-length cycle and for a proof of progress through
   consecutive same-edge steps). §9 puts a floor of one clock on every step
   and requires `grant < effect`. Evidence: the review's own counterexample
   needs `end` to reach `grant`; the progress argument of §3.5 rests on each
   master having finitely many phases at an instant, which a chain of
   zero-cost steps breaks; and no physical bus completes a cycle in zero
   time, so no spec can supply the winner the review asks for. The price is
   a cap on bus-bound speed-up, raised as an owner question in §14.
2. **Z80 HALT keeps an O(1) skip when PC is in private RAM** (review 2 says
   skipping loses architectural state and potentially bus activity). R is
   kept by closed form. Refresh is not modelled as bus activity: the Z80's
   RAM is static and its refresh output is unused on this board (crates/top-z80/src/lib.rs
   §14.1, `consensus`), and a dummy M1 from `$0000`–`$3FFF` reads private
   RAM and discards the byte (crates/top-z80/src/engine.rs §7.4, §11). Where a dummy M1 is a
   real bus cycle, the state is not dormant (§5.1). The review allows "a
   proven bulk equivalent"; test 7 is that proof.
3. **Lines get a fixed-size receiving record, not a queue of pending
   deliveries** (review 4 asks for receiving latches or pending deliveries).
   Evidence: a change at t is applied only once the receiver's frontier is
   ≥ t, so every earlier sample is already taken; at most the change at
   exactly the receiver's next sample edge is undecided, and one previous
   level covers it. A filter adds its taps and one earlier received
   level, by the same argument (§6, revision 4). The record is the
   review's "equivalent synchronizer"; revision 1's rejection of
   *unbounded* timestamped transitions stands, its plain level does not.
4. **The same-instant order of a sample and a change is a law, not a
   `TiePolicy` entry** (review 2 and 4 ask to define what a bound at
   equality promises and to model delivery ties). §3.2 fixes it. Evidence:
   if the winner were configurable per line, two masters that each sample
   the other's same-instant change could both be set to see it, and no
   order of execution satisfies both; with the law, a dormant bound is
   exclusive (E5) and the review's rank deadlock cannot be configured back
   in. A spec that shows earlier visibility moves the effect offset, which
   stays data.

One position is kept that the review did not contest but that its item 6
bears on: exact mode stays the same code as fast mode (§13). The risk the
review names, that both paths use the same decode to suppress logging, is
answered by audit streams emitted below decode and by the hand-computed
trace (§7), not by a second implementation.

## Supersession

None.

## Revision history

- r1, 2026-11-29, fable-5.2: first proposal, from P1 and P1b.
- r2, 2026-11-29, fable-5.2: applies `adr-0002-review-astra.md` (accept with
  changes): phases and stop points at every observation; master records and
  a frontier closure; the instant law and same-instant arbitration; decode
  at start, own map effects visible at once; dormancy by proof; transaction
  records with exactly-once effects and a canonical cut; receiving records
  for lines; per-resource application streams and audit lockstep; overclock
  floor and phase scaling; ratio changes at power-on only; unrounded timing
  gates; evidence corrections. Disagreements in §16. Status stays PROPOSED.
- r3, 2026-11-29, fable-5.2: signature additions only, in §4.2, from
  ADR-0004 r2 §2.5 as disposed by `adr-0003-0004-review-astra.md`:
  `Bus::charge` (added, `u16` in, `u32` out); `Bus::OBSERVED` and
  `Bus::probe` (optional hook, a local yield that makes no cut);
  `SampleAt` in `Timing` and `Cycle` with its anchor, record and inline
  rules; `LineSink` left as `dyn`. No other section changed. Four semantic
  items that ADR-0004 r2 §2.5 lists as still owed (an edge count in the
  receiving record, an equal-samples filter, the debugger cut, host-event
  bounds) are not applied here. Status stays PROPOSED.
- r4, 2026-11-29, fable-5.2: the four semantic items of
  `adr-0003-0004-review-astra.md` that ADR-0004 r2 §2.5 listed as owed.
  (1) §6: `Receiving` carries `edge_id`, a count of qualifying edges of
  the received level, in place of the boolean latch; the receiver never
  writes its record; `Event::Seen` carries the count. (2) §6: `Filter`
  with `Direct`, `Stages(d)` and the new `EqualSamples`, for the 68000's
  `/IPL`; the record gains the received level, the one before and their
  edges; `Master::Inputs` is one `Received` per line (§5). (3) §7.1: the
  only cut is a run target; a stop request is a time; a pass that is not
  clean at it is provisional and the cut is made by a run from an earlier
  cut. (4) §3.6: host events are changes from a source whose frontier is
  the run target, with fixed capacity; they enter the frontier closure
  (§3.1), the loop (§3.5), the change bounds (§5), the live timestamps
  (§2.4), the cut (§7) and machine identity (§8). Tests 18 and 19 are
  new and 8 is widened (§11). One consistency fix that is not among the
  four: §3.4 item 7 now says the map-epoch counter is derived and not
  state, as ADR-0003 §8 and §17 asked. Cross-references in ADR-0003 and
  ADR-0004 were aligned in the same change. Status stays PROPOSED.
- 2026-12-03, orchestrator under the owner's delegation (spec side, from
  the fable-5.2 review of prior discussion): dated clarification in §4.1. Readiness
  that is the release of a target to the waiting cycle starts that beat at
  the first edge at or after r (E2, §2.3), and the table offset counts
  from that edge. Readiness detected by a sample keeps "strictly after".
  The hardware edge is filed as U-0332. No other text changed.

### 2026-12-04 — Independent Mega CD drive domain (5c)

The orchestrator decided the D domain under the owner's delegation in the
Mega CD composition. Its epoch follows §§2.3–2.4.
Each edge spans 46,875/4,928 MD ticks on NTSC, 1,662,607/176,400 on PAL,
and 15,625/5,292 nominal 50 MHz CD edges on either board. A stereo sample
period is 384 edges and a single-speed sector is 225,792. Record SSF in
the DAC control state. Only a mechanism profile with evidence for a speed
change may schedule sectors 112,896 edges apart. Physical clock source and
relative phase remain U-0025 and U-0121. The 384 Fs DAC input option is
official, and its assignment to the mechanism is single-source.
[Drive scheduling evidence](../../crates/top-mcd/src/cdd.rs)
