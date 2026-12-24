<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0007 — Amendments from the first implementation

- Status: **ACCEPTED** (revision 5.2). Accepted on 2026-11-30 by the
  orchestrator under the owner's delegation, at revision 4, with one
  reservation: the four open findings of the second re-check (C8 ×2 on
  reset deferral and release before committed occupancy ends, Z3 on the
  M1 grant edge for a one-clock T2 pulse, D2 on equality/binding-only
  dispatch) were to be resolved by a revision 5 before step L3, changing
  §5 and §12.2 only. Revision 5 resolves the four and **lifts the
  reservation**: L3 and L5 land against this text, and every step of
  §14.1 may proceed. What changed is in the revision 5 disposition.
  Revision 5.2 closes the one issue the confirmation check (R-ADR7c)
  found in revision 5: a dismissal is reported to the composition as an
  acceptance is (§5, scenario m). It changes §5 and test 5 of §13 only.
  An amendment of §3 is proposed by [ADR-0008](0008-effect-lookahead.md).
  Amended by [ADR-0013](0013-debugger-stop-and-replay.md) (accepted r2) — §5 and the reference 138 disposition: required grant-edge reissue.
  Clarified on 2026-12-03 (prior discussion, prior discussion), decided by the
  orchestrator under the owner's delegation: §5 part 6 names who clears
  a composition's reset-held state, and `Bus` gains `exit_reset`.
- Date: 2026-11-30
- Author: fable-5.2 (design sub-agent, task ADR7; final word on API
  design). Deciders: owner, delegated to the orchestrator.
- Amends, when accepted: ADR-0002 r4 (§3.1, §4.2, §4.3, §5, §6, §8, §10),
  ADR-0003 r3 (§2.2, §2.3, §2.4, §3, §3.1, §4, §5, §6.2, §13), ADR-0004 r3
  (§2.1–§2.4, §3, §3.1–§3.4, §4, §5.2, §5.3, §7, §8, §9, §9.1, §11, §13)
  and ADR-0006 r2 (§1.2, §1.6). ADR-0001 and ADR-0005 are not amended.
- Inputs: prior discussion with its two comments; prior discussion;
  `docs/research/reviews/1a-contracts-review-fable.md` (R1a);
  `docs/research/reviews/adr-0005-review-fable.md` (R-ADR5);
  `docs/research/reviews/2b-z80-core-review-opus.md` (R2b);
  `docs/research/reviews/adr-0007-review-astra.md` (R-ADR7, on revision
  1, R-ADR7b, on revision 3, and R-ADR7c, on revision 5); the Z80 engine of prior discussion as merged (squash `9159969`); prior discussion at
  `b653ac4` and `a52dbe7` (68000 engine); the crates `top-time`,
  `top-bus`, `top-state`, `top-vectors`, `top-m68000`, `top-z80` and
  `tools/tablegen` on main at `12ef4b2`; `crates/top-m68000/src/lib.rs` §1.2,
  §3.1, §6.2.3, §6.3, §7.1, §7.2; `crates/top-z80/src/lib.rs` §1.2, §7.4,
  §7.5, §8, §9, §14.3; U-0012, U-0059, U-0123, U-0240.

**Evidence tags.** As in ADR-0002: `official`, `consensus`,
`single-source`, `unknown` for hardware claims, each cited to the spec that
carries it; `placeholder` for a value chosen so the contract is complete,
which a spec must replace. Nothing here is measured. No code was changed
for this ADR; §14 lists what must change.

**How to read this.** An accepted ADR changes only through a new ADR
(`docs/adr/README.md`, rule 4). This ADR replaces the quoted passages of
ADR-0002, ADR-0003, ADR-0004 and ADR-0006 and nothing else in them. Once
it is accepted, where its text and an amended passage disagree, this text
binds. The amended ADRs stay accepted; their status lines point here. Each
item below has an id, the decision, the scenario that fails without it,
the exact text, and the code it touches.

---

## 0. Decision in brief

Ids: **C** is R1a's A1–A8, **P** is R-ADR5's A1–A5, **Z** is R2b's three
deviations, **M** is prior discussion's four deviations, **D** is prior discussion.

| id | proposal | decision | section |
|---|---|---|---|
| C1 | `CycleReq` gains `fc`, `refresh`, `extra_clocks`; address and data conventions; the list of cycle kinds | **accept, extended**: one more kind, `Pin`, which is routed and never decoded or arbitrated, and the `Iack` address | §2 |
| C2 | units of edges and of `charge` | **accept** | §2 |
| C3 | `Receiving` generic in its taps; `Stages(0)` invalid; next transition; sample by the receiver's edge | **accept** | §8 |
| C4 | `TiePolicy` in `top-bus` is a borrowed view | **accept, provisional** until E2.1 | §8 |
| C5 | ADR-0003 signatures as built | **accept** | §9 |
| C6 | `MemBlock` reads and writes that report refusal; "no `Default`" binds chip scalars only | **accept, with the rule restated** and the reach of its lint defined | §9 |
| C7 | `ProbeEvent::AddressError`, `InputKind::Halted`, `Flow<R>`, `VectorMaster`, oracle row kinds in `top-vectors` | **accept**; the adapter keeps its `Config: Clone` bound | §10 |
| C8 | how an asynchronous reset reaches a core: a `Received` in `Inputs` | **modify**: the pin is captured on the receiver's clock and read as a start (`AsyncIn`); the core decides; the composition disposes of the transaction, the holds and the pins when the core calls `Bus::abandon` | §5 |
| P1 | `LayerSink` as observation on a device's render call | **accept** | §10 |
| P2 | a frame is the field interval; `FrameRef`; the mode's switch; hacks at default | **accept**, with ADR-0005's `Verify` exception carried over | §11 |
| P3 | mixer history is state; audio board profile is identity | **accept** | §9 |
| P4 | a fourth foundation crate `top-av` | **reject** | §11 |
| P5 | off-screen target and a named pipeline in `GfxBackend` | **defer**: no text changes now | §11 |
| Z1 | `Bus::z80_decode`, or the reviewer's option B | **reject the method; modify option B**: the phases of a cycle run in edge order, the result is due from the effect, and a fetch whose length depends on its byte is a record plus an extension the core charges | §3 |
| Z2 | data-dependent effects at retirement | **accept, with an infallible commit** | §4 |
| Z3 | explicit `reset_at` | **modify**: folded into C8 as `AsyncIn::since`; a normal reset against a special one is the core's decision | §5 |
| M1 | a `Retire` probe ends a vector | **accept, renamed `InsnEnd`**, for every core; a `Dormant` accept ends nothing | §7.1 |
| M2 | class B polls do not shift the queue | **accept** | §7.2 |
| M3 | `Limit.steps` budgets stop phases | **accept, made the rule for every core**: one unit per stop point passed, and an inline `Done` is one | §6 |
| M4 | `TAS` write-back, `RESET` routing and autovector waits belong to the composition | **accept, with two conditions**: the `RESET` pin is a transaction, not a getter; the E-clock origin moves with the wait. The CPU's own pulse masks its reset input in the core | §7.3, §5 |
| D1 | `actions.lock` does not seal action bodies | **modify ADR-0003 §6.2**: a behaviour digest per CPU, checked against the lock of the trusted base; `behaviour_rev` in every continuation key, the SH-2's included | §12 |
| D2 | wildcard arms below the action match | **modify ADR-0004 §5.3**: a selector is an enum, and every dispatch on one names every variant | §12 |

Not ADR questions, left in their issues: §16.

---

## 1. Context

Steps 1a, 2a and 2b of `todo.md` wrote the first code against ADR-0002,
ADR-0003 and ADR-0004: the four contract crates and the rig (merged), a
Z80 engine (prior discussion, merged since revision 1 of this ADR) and a 68000
engine (prior discussion, merged at `6ddd0a7`). Three reviews and the two PRs
found places where the code had to differ from an ADR's text to
work at all, places where two readings were possible and the two cores
took different ones, and three guarantees that the text promises and the
mechanism does not give.

The ADR-0005 review left five proposals for other ADRs.

Three findings are more than wording, and they shaped the rest:

1. **A blocked or dormant master cannot learn of a reset through a
   sample.** Its `now` is behind the change, and a sample at an edge
   before the change reads the level before it. Both engines worked
   around this in their own way, and both then decide from their own
   position whether their transaction was revoked. The record can say
   otherwise. And an assertion is not yet a reset: a Z80 classifies it
   by which clock edges saw it, and a 68000 ignores it during its own
   `RESET` pulse (§5).
2. **A Z80 opcode fetch does not know its own length until it has read
   its byte**, and ADR-0004 puts the cycle's one sample on its last
   T-state. prior discussion solved it with a bus method that previews the byte.
   The preview can disagree with the read (§3).
3. **`actions.lock` seals a one-line arm.** What the action does lives in
   functions the lock never reads, in both cores (§12).

---

## 2. The bus request (C1, C2)

**Decision.** C1 and C2 are accepted as merged in `top-bus`, with two
additions: the kind `Pin` (needed by M4, §7.3) and the address of an
`Iack`. A `Pin` is a transaction of its master and not a bus cycle: it
is routed, and it is never decoded, arbitrated or counted as
occupancy.

*Failing scenarios (R1a, findings 1 to 5).* (a) ADR-0002 r4's `CycleReq`
has no function code. A posted 68000 request then loses the supervisor
bit, and decode cannot tell a program read from a data read. (b) It does
not say whether `addr` is the byte address or the pin view. The rig used
the pin view (aligned address, byte on its lane) and a core written from
the ADR produces the byte address: every byte access to an odd address
mismatched. (c) It does not say what unit `until` and `charge` are in. A
core that adds the clocks `charge` returns to an edge count is wrong for
every clock whose period is not one edge: a Z80 would advance 1 tick per
T-state in place of 45. (d) A six-T-state opcode fetch cannot be asked
for without overriding the composition's table of nominal lengths. (e) *A
`Pin` sent through the bus* (R-ADR7, C1). Pin 1 is an odd `addr`, so
`strobes` reports the lower data strobe of a byte access that does not
exist. The merged `TestBus` makes its one bus busy for every
transaction, so the fetch that follows a `RESET` pulse edge waits behind
it, and on a real board a second master would wait for a bus nobody is
using.

**ADR-0002 §4.2 — replace the `CycleReq` declaration, and add
`CycleKind`:**

```rust
pub enum CycleKind { Read, Write, Fetch, IoRead, IoWrite, Iack, RmwRead, RmwWrite, Pin }

pub struct CycleReq { pub master: MasterId, pub seq: u32,      // seq: one per cycle, the retry token
                      pub kind: CycleKind, pub addr: u32,
                      pub size: Size, pub data: u32, pub request: Time,
                      pub fc: u8,                               // 68000 FC2–0, 0..8; zero for a master without one
                      pub refresh: Option<u16>,                 // what a Z80 drives in the refresh half of a fetch
                      pub extra_clocks: u16 }                   // clocks the micro-program adds to the kind's nominal length
```

**ADR-0002 §4.2 — add after the declarations:**

> - **Only kinds that can reach `Bus::cycle` exist.** Internal time goes
>   through `charge`. A 68000 address error starts no cycle (ADR-0004
>   §3.1). A Z80 refresh is half of a `Fetch` and rides on it as
>   `refresh`. The row kinds of a test oracle are the oracle's and live in
>   `top-vectors`.
> - **`addr` is the address of the first byte accessed**, not the pin
>   view: a 68000 byte access to an odd address carries the odd address.
>   **`data` is the value in the low `size` bytes**, in a request and in a
>   result, whatever lane carries it. Byte strobes follow from `size` and
>   `addr` and are not stored (`CycleReq::strobes`).
> - **`extra_clocks`** is what the master's own micro-program adds to the
>   nominal length the composition's table gives the kind (ADR-0004 §4). It
>   is known before the cycle starts. It is charged and scaled with the
>   cycle: in §9, L is the nominal length plus `extra_clocks`. A wait is
>   never requested here, and neither is a length that depends on the
>   cycle's own data (ADR-0004 §4).
> - **`Iack`.** `addr` is what the CPU drives. For a 68000 that is
>   `$FFFFF0 | level << 1` (crates/top-m68000/src/engine.rs §6.2.3, interrupt sequence, step
>   1).
>   The vector, if any, is the cycle's data, and its length is the
>   composition's (ADR-0004 §3.1).
> - **`RmwRead`, `RmwWrite`** are the two halves of an indivisible
>   read-modify-write. The arbiter holds the bus between them (ADR-0004
>   §3.3).
> - **`Pin`** is how a master changes one of its own output pins, which §6
>   already makes a transaction. `addr` is the pin, numbered by the chip
>   crate; `data` is the level; `size` is `Byte`; `fc` is 0 and
>   `refresh` is `None`. It has the record and the three edges of any
>   transaction, and nothing else of a bus cycle:
>   - **No decode.** `addr` is not an address. No map bit is read, no
>     target is selected, no memory is touched, and `strobes` returns
>     `(false, false)`.
>   - **No arbitration and no occupancy.** No arbiter sees it. Its grant
>     is its request edge, and it is `Posted` only when the master's
>     bound refuses the start. It neither waits for a bus nor makes one
>     busy: a composition keeps what a `Pin` holds apart from the
>     occupancy of every bus.
>   - **Its resource is the line set the board table routes the pin
>     to**, and its touchers are the receivers of those lines. The
>     effect is a change of those lines, applied under E1 like the line
>     changes of any effect. In the streams of §7 it is an `Event::Cycle`
>     of the master, whose `target` is the route's id, and an `Apply` of
>     class `Change` on the line resource.
>   - **Length.** The kind has no nominal length of its own. Its length
>     is `extra_clocks`, at least 1: the idle clocks of the micro-op
>     that carries it, charged and scaled as a cycle's. Its effect
>     offset is a table entry per pin, `placeholder` = `end`.
>   - A master has one record, so a `Pin` and a bus cycle of one master
>     never overlap. What a reset does to a `Pin` in flight is §4.3.
> - **Units.** `Limit.until`, `Bus::until`, `Master::now` and every edge of
>   `Timing` and `Cycle` are absolute edge counts of the calling master's
>   domain, on that master's own clock grid. `charge` takes and returns
>   clocks. A core advances by the clocks returned times its
>   `ClockDef.period`.

**ADR-0004 §2.4 — replace the second bullet:**

> - For internal work the core calls `bus.charge(n)` with nominal clocks
>   and advances `now` by the clocks returned times its clock's period. `n`
>   is a `u16`; a longer run is charged in parts.

**Code.** `crates/top-bus/src/lib.rs`: add `CycleKind::Pin = 8` (enum,
`pod_enum!`, `is_write` unchanged); `CycleReq::strobes` returns `(false,
false)` for it. `crates/top-vectors/src/test_bus.rs`: a `Pin` is logged
apart from the bus effects and leaves `free_at` alone (§7.3). Everything
else in C1 and C2 is as merged.

---

## 3. One cycle, in edge order (Z1)

**Decision.** `Bus::z80_decode` is rejected: no CPU-specific method joins
`Bus`, and no bus previews data. The reviewer's option B is adopted in a
modified form, as three rules:

1. **The phases of one cycle execute in edge order.** If the cycle's
   effect is at or before its in-cycle sample, the core takes the result
   first and the sample afterwards.
2. **An M-cycle whose length depends on the byte it reads is a bus record
   followed by an extension the core charges.** The record covers the
   T-states with bus activity. The core decodes the byte, charges the
   extension as internal time and moves the sample with the M-cycle's
   end.
3. **The result is due from the effect.** `finish` answers `Done` once
   the effect has been applied. The cycle's `end` does not delay it and
   neither does the caller's bound. Rule 1 needs this: a result that
   comes before the sample comes before the `end` too.

Option B as proposed placed the sample "after the record retires" without
saying where the effect is. With the `placeholder` effect at `end`, the
sample of a four-T fetch (one clock before `end`) is then taken after an
effect that is later than it: other masters may by then have changed the
sampled line twice since the sample's edge, and the receiving record
keeps one previous level. Rule 1 with its validity condition (effect at
or before the sample) is what makes rule 2 sound.

*Failing scenarios for `z80_decode` (prior discussion; R2b, D1).* (a) *The preview
is not the read.* The opcode is fetched from a device register whose
value depends on time, and the device passes an output change between the
cycle's grant and its effect (a status flag sets). The preview at grant
selects a 4 T fetch and latches `end`; the effect delivers a byte whose
entry has a 6 T fetch. The engine runs a 6 T instruction in a 4 T cycle,
or the composition must make the device's future visible at grant, which
ADR-0002 §4.1 forbids. (b) *The default is silently wrong.* The method
has to sit on `Bus`, because `Master::run<B: Bus>` cannot ask for a
sub-trait, and its default forwards to `cycle`. A composition that forgets
to override runs every opcode with a 4 T fetch and no error. (c)
*Occupancy.* The record covers the extension T-states, which have no bus
activity: refresh ends at T4 (crates/top-z80/src/lib.rs §8, A-25, `official` and
`consensus`). A fetch through the bank window is a 68000-bus cycle
(crates/top-z80/src/lib.rs §14.3, as ADR-0002 §5.1 cites it), so an opcode with a 6 T
fetch keeps that bus two Z80 clocks longer than the cycle on it lasts,
and the 68000 is granted late.

*Failing scenario for rule 2 without rule 1.* Fetch granted at 0 with
T-states of 45 ticks: sample at 135 (T4 rising), `end` = effect = 180.
BUSREQ is asserted at 140 and released at 170. The core receives the byte
after 180 and takes "the sample at 135" then. The receiving record holds
level 0, previous 1, changed at 170. The sample reads the previous level,
1, and the Z80 grants a bus request that was not asserted at 135.

*Failing scenario for a result held to the end* (R-ADR7, Z1). Grant 0,
effect 2, sample 3, end 4, run target 3. The effect is applied at 2, and
the master's next phase is the result, at 2. The merged
`TestBus::finish` answers `Pending` while its bus is busy at or beyond
the bound. The master is a source at 2 that is run and refused for ever:
the loop of ADR-0002 §3.5 never raises its least bound and the cut at 3
is not reached. With the result delivered at 2, the core takes it, the
sample at 3 is refused by the bound, and the cut holds a core with a
result and an owed sample, an Idle record and a bus occupied to 4.

*Failing scenario for consumption inferred from the effect* (R-ADR7,
Z1). A kind has a `FromGrant(1)` sample and is granted into an open
wait: sample edge 1, no effect edge yet. The core samples at 1 and calls
`finish`, which is `Pending`. Revision 2 marked a sample consumed only
when its edge was before the effect's. There is no effect edge, so
nothing is marked. After a restore the reissued `cycle` reports `sample:
At(1)` again, and the scheduler takes 1 as the master's own bound though
the sample was taken. The merged `Transaction::resolve_open` has the
mirror fault: given the latched edge of a sample that is already marked,
it refuses to ready the wait, because it compares that edge with the
consumed view of the timing.

**ADR-0002 §4.2, revision 3 additions, the bullet on `sample` — replace
its second sub-bullet** ("The record (§4.3) latches the sample's edge …
marks it consumed") **with:**

> - The record (§4.3) latches the sample's edge at grant with the other
>   timing. **The phases of one cycle execute in edge order**, by the
>   edges as they are realized. With the in-cycle sample at s and the
>   effect at e:
>   - **The sample comes first** when s < e, and when the effect is not
>     scheduled yet: an open wait whose sample is anchored to the grant.
>   - **The result comes first** when e ≤ s. The core calls `finish`
>     with the sample still owed. `Finish::Done` carries `Cycle.sample =
>     At(s)`, exactly as a one-call `Access::Done` does, and the sample
>     is then a phase of the core's own, under its bound.
>   - While the sample is `Open` the effect is unscheduled too. The core
>     is `Blocked` and reissues `cycle` (ADR-0004 §2.3).
> - **`finish` records consumption, by one rule.** A `finish` for a
>   `seq` whose record has a sample edge s, and no effect edge at or
>   before s, marks that sample consumed, whatever it returns. A
>   `finish` when e ≤ s marks nothing. The mark is cleared only by the
>   record's return to Idle: readying an open wait keeps the edge of a
>   grant-anchored sample and its mark, and a reissued `cycle` reports
>   `sample: None` for a consumed sample. Edge and mark are machine
>   state.
> - **The realized order is checked when it is fixed**: at grant for a
>   closed timing, and when an open wait is readied, on the edges after
>   scaling (§9), readiness and alignment. Two results are composition
>   faults, refused with nothing substituted: a consumed sample at or
>   after the effect being scheduled, and a data-timed kind (ADR-0004
>   §4) whose sample is before its effect. A sample and an effect on one
>   edge follow the instant law whichever is taken first: the receiving
>   record gives the sample the state before that edge (§6).
> - **The result is due from the effect.** Once the effect has been
>   applied, `finish` returns `Done`. Neither the cycle's `end` nor the
>   caller's bound delays it: the bound gates the core's call and not
>   the answer. The record returns to Idle and the bus stays occupied to
>   `end`, because occupancy was committed to the arbiter at grant
>   (§4.1). `Access::Done` follows the same rule: a cycle completes
>   inline when its grant and its effect are legal at the call, whether
>   or not its `end` is before the bound (§4.1; §5, guarantee 3).
> - A master whose record is Effected, and which has not yet taken the
>   result, has the effect's edge as its own bound, and the composition
>   that applied the effect treats it as a source at that edge (§3.1,
>   the table as replaced by ADR-0007 §5).

**ADR-0004 §2.2 — add after the table:**

> - **`InCycle` and `Finish` run in edge order** (ADR-0002 §4.2). When the
>   timing the bus returned has the effect at or before the sample, the
>   engine takes the result first and the sample second. Each is still a
>   stop point with its own edge, each happens once, and the commit comes
>   after both.
> - **`now()` at `Finish` is the effect's edge** once the bus has
>   reported it, and the grant while the wait is open. The engine calls
>   `finish` when that edge is before the bound, not when `end` is. The
>   commit then sets `now` to `end`, which may lie at or after the bound
>   (ADR-0002 §5, guarantee 3).

**ADR-0004 §2.3 — replace the bullet “`finish` acknowledges the sample” with:**

> `finish` acknowledges a sample that precedes the effect, or that was
> taken while the effect was unscheduled (ADR-0002 §4.2). For
> effect-first timing the result carries the outstanding sample, which
> the core retains and takes under its bound (§2.2).

**ADR-0004 §4 — replace the paragraph "The micro-op is the M-cycle. …
Each record may carry extra T-states that extend the cycle." with:**

> **The micro-op is the M-cycle.** Kinds are the alphabet of crates/top-z80/src/lib.rs
> §9.1: opcode fetch, operand fetch, memory read, memory write, I/O read
> and write, internal operation, and the three interrupt responses. An
> M-cycle longer than its kind's nominal length is one of two things:
>
> - **The extension is known before the cycle starts** (a 4 T read, a 5 T
>   write-back, the automatic T-states the micro-program names). It is
>   requested as `extra_clocks`, and the record covers it.
> - **The extension depends on the byte the cycle reads**: every opcode
>   fetch, and the interrupt acknowledge of mode 0. Such a cycle is
>   **data-timed**:
>   1. `Start`: the request has `extra_clocks` = 0. The record covers the
>      T-states with bus activity (4 for a fetch, 6 for an acknowledge
>      with its two automatic waits) and any wait.
>   2. The result: from `Access::Done`, or from `finish` once the effect
>      has been applied. The byte is latched and decoded.
>   3. The extension x of the decoded entry. If x > 0 the engine calls
>      `bus.charge(x)` once. The M-cycle ends at the record's `end` plus
>      the clocks returned times the master’s clock period. The bus is
>      free from `end`.
>   4. `InCycle`: the M-cycle's one sample, at the edge the bus reported
>      moved by the same amount, so it keeps its distance from the
>      M-cycle's end.
>   5. Commit: `now` is the M-cycle's end.
>
>   Steps 2 and 3 are one step with no stop point between them, so the
>   extension is charged once. The latched byte, the M-cycle's end and
>   the sample's state and edge are machine state.
> - **A data-timed cycle needs its byte before its sample.** The kinds a
>   core declares data-timed (`Fetch` and `Iack` for the Z80) must have
>   their effect at or before their sample in the composition's table.
>   The composition validates that at construction (§5.2), and again on
>   the realized edges of every such cycle (ADR-0002 §4.2): by ADR-0002
>   §9 the `end` is never earlier than the effect plus the scaled rest
>   of the cycle, so a wait keeps the order, and the check catches a
>   cost ratio that does not. The offset is provisional: two nominal
>   clocks before the unextended end (`placeholder`). This is T3 rising
>   for an unstretched 4 T M1, not for a 6 T acknowledge. crates/top-z80/src/engine.rs §9.2
>   cites an opcode load in the second half of T2. It does not establish
>   a common offset for both kinds (§16).
> - A core that receives, for a data-timed kind, a timing with the sample
>   before the effect, or no sample at all, has found a composition
>   fault. It asserts in debug builds and does not substitute an edge of
>   its own.

**ADR-0004 §4, first rule — replace** "Wait states and the automatic
T-states of I/O and acknowledge cycles lengthen the cycle and move the
sample with its end." **with:**

> Wait states, the automatic T-states of I/O and acknowledge cycles and
> the extension of a data-timed cycle lengthen the M-cycle and move the
> sample with its end.

**ADR-0004 §5.2 — add to the generator's checks:**

> 8. For the Z80, an M-cycle whose extension differs between the entries
>    reachable from it must have a kind the core declares data-timed. For
>    any other cycle the extension must be the same on every path through
>    it, and it is emitted as `extra_clocks`. (The opcode read of the
>    `DDCB` and `FDCB` forms is a `Read`: its extension must be a
>    constant, or the generator refuses.)

**ADR-0004 §5.2, last paragraph — add to the list the composition
validates:** "the effect of every data-timed kind at or before its
sample".

**crates/top-z80/src/engine.rs §9.2 — to be revised in the step that removes the method
(§14.1, L2b).** Its last paragraph makes `Bus::z80_decode` a project
contract that "a production Z80 composition implements". That paragraph
is withdrawn with the method. The hardware claim beside it stands and is
what the data-timed form rests on: the opcode byte is on the bus by the
end of T2. This ADR edits no spec.

**Code.** `crates/top-bus/src/lib.rs`: no `z80_decode`; the doc of
`Bus::finish` states the order rule and that the result is due from the
effect. `crates/top-bus/src/record.rs`: `mark_sample_taken` follows the
consumption rule, so `retire` reports a sample that is still owed;
`resolve_open` keeps a consumed mark and checks the realized order.
`crates/top-vectors/src/test_bus.rs`: drop `z80_decode`; `finish`
returns `Done` from the effect and no longer waits for `free_at` to pass
the bound; `cycle` completes inline on the effect, not on the `end`;
place the effect of `Fetch` and `Iack` of the Z80 corpus at or before
the sample. `crates/top-z80/src/engine.rs`, `state.rs`: the data-timed
order, a position for "result taken, sample owed", the M-cycle end as
state, `finish` called at the effect's edge, a debug assertion in place
of the silent `end − period` fallback (R2b finding 10).
`crates/top-z80/tests/fuzz.rs`: its bus loses `z80_decode`.
`tools/tablegen`: check 8; the Z80 description no longer needs a
duration resolver.

---

## 4. Completion at commit (Z2)

**Decision.** Accepted. An action has two halves. ADR-0004 §2.2 allowed
one, before the cycle.

*Failing scenarios.* (a) `POP`'s high byte, or any instruction whose last
cycle is a read that lands in a register: the action runs before the
cycle, so the value is not there yet. A further micro-op to store it
would last zero T-states, which §5.2 check 3 forbids. (b) The first
micro-op of a decoded entry is the fetch that selects the entry, so its
action cannot run before it. (c) R2b finding 9: the engine consumes
`finish` and advances `seq`, then looks up the next micro-op and can
return `Blocked` from that lookup. A save taken there holds a core that
is past its transaction and not past its micro-op; on resume it calls
`finish` with the next `seq`.

**ADR-0004 §2.2 — replace the commit row of the table:**

> | | **commit**, by status. Success: `now = end` (for a data-timed cycle, the M-cycle's end, §4); latch the data by the micro-op's kind; run the micro-op's **completion** if it has one; `seq += 1`; the next micro-op is the description's edge for the stored `Cond`. Fault: the fault transition of the core (§3) | no |

**ADR-0004 §2.2 — replace the first bullet under the table and add
three:**

> - **An action has two halves, both optional.** The **preparation** runs
>   exactly once, on the way from `Pre` to `Start`. A core resumed at
>   `Start`, `InCycle` or `Finish` rebuilds the same request from its
>   latches and reissues it with the same `seq`, as ADR-0002 §4.3
>   requires. The **completion** runs exactly once, inside the commit. It
>   sees the data the cycle returned. Like the preparation it writes
>   latches and registers and may return a `Cond`; it never reads
>   `inputs`, never calls the bus and never assigns `upc`. If it returns
>   a `Cond`, that replaces the stored one.
> - A completion may be data: a route that the preparation stored and the
>   engine applies ("this word is the high half of the operand", "write
>   this register when the cycle commits"). The rules are the same.
> - **When a fetch selects its own decoded entry** (Z80), its
>   preparation is empty and its completion runs at the fetch's commit.
> - **Nothing in a commit can fail or stop.** Once the result and every required sample
>   are available and commit begins, there is no return. A result taken
>   before the sample is retained across legal stops under §3. Every lookup the commit needs is made
>   before `finish` is called, or cannot fail by construction of the
>   generated tables and is checked by a test over them.

Both halves are one action: one name, one `rev`, one set of declared
`Cond` values, one digest (ADR-0003 §6.2).

**Code.** `crates/top-z80/src/engine.rs`: `retire` does its
table lookups before `bus.finish`, or uses infallible ones; no lookup failure
after the result. `crates/top-m68000/src/engine.rs` (prior discussion) already
commits without a return; its `Store` and `commit_reg` routes are the
data form above and need no change.

---

## 5. Asynchronous inputs (C8, Z3)

**Decision.** Modified, changed again in revision 3 and completed in
revision 5. R1a's A8 proposed a `Received` for the reset line in
`Master::Inputs`, read at every stop point. R2b's D3 added an explicit
`reset_at`. The decision has six parts:

1. **The pin is captured on the receiver's clock.** An asynchronous line
   has a receiving record with one stage on the receiver's clock. What it
   captured is read as an `AsyncIn`, **as a start and not as a sample**,
   so a master whose `now` is behind the change sees it.
2. **The core decides.** Whether a captured assertion is a reset, and at
   which edge, is the chip's rule. It needs the pin's history, which the
   record gives, and the core's own position, which only the core has.
3. **The composition disposes.** A core that accepts a reset calls
   `Bus::abandon`. The composition owns the record, the arbiter and the
   lines: it revokes the transaction, releases what the master held,
   returns its pins to their reset level, and answers with the edge from
   which the master is free.
4. **The composition schedules.** A capture makes its receiver a source,
   whatever state the receiver is in. A master that cannot reach the
   capture by a phase of its own is offered edges of its clock, and
   every run settles the edges before its limit, so an offer at which
   the core decides nothing still moves the loop on (revision 5). The
   offers end when the core reports its decision, an accept or a
   dismissal, and each is reported by a call (revision 5.2).
5. **The core is never behind its record when it decides.** A core that
   was granted while it was not running takes that receipt before it
   reads the capture. It learns that there is one by a query that can
   start nothing (revision 5).
6. **A master held in reset leaves at the later of two edges**: the one
   from which it is free and the one that captured the release. Nothing
   moves a master back to a release it was not free to take
   (revision 5). *Clarification of 2026-12-03 (prior discussion):* any
   composition state tracking whether the master is held in reset is
   cleared in the exit phase at W, before any later phase of that
   master, including when reset acceptance and exit are performed in
   one run. The core reports that phase through `Bus::exit_reset(master,
   W)`. Before this, the MD board cleared its wait when the scheduler
   next entered the CPU, so the saved state at cuts inside
   (W, next entry] depended on how the host batched the run (reference 251).

Revision 2 had the composition revoke at the assertion, before anybody
had decided that the assertion was a reset. Scenarios (e) to (i) are why
that is withdrawn. Scenarios (j) to (l) are what revision 4 still
admitted, and parts 4 to 6 as they now stand are what forbids them.
Scenario (m) is what revision 5 still admitted. No method is added to
`Master`. Three are added to `Bus`: `abandon`, in revision 5 the query
`granted`, and in revision 5.2 `dismiss`.

*Failing scenarios.*

(a) *A `Received` does not reach a master that is behind.* A Z80 is
`Blocked` on a posted request since edge 10. Reset is asserted at 50. The
core's `now` is still 10. A sample at 10 reads the level before 50 and,
by ADR-0002 §6, the edge count before 50. The core sees no reset and
reissues its request.

(b) *The core cannot know what was revoked.* An SH-2 or a 68000 is
`Blocked` on a posted request. The arbiter grants it at 30, with its
effect at 38 and `end` at 40, while the core is not running; the core
would learn of the grant at its next `cycle` call. Reset is asserted at
35. The record is granted with a scheduled effect, so it is irrevocable
and stays. Both engines of prior discussion and prior discussion decide from their own
position: "I am at `Start`, so nothing was granted". They enter reset and
never call `finish`. The record stays Effected for ever, and the first
fetch after reset, issued with the `seq` the engine reuses (R2b finding
8), is answered with the stale result. The same happens to an open wait
that was readied before the reset and after the core last ran.

(c) *Acting when first seen breaks the cut.* A core that updates its
state the first time it is run with the reset visible makes the state at
a cut depend on whether the scheduler happened to run it between the
change and the cut. Two conforming schedules then hash differently.

(d) *A pulse.* Reset is asserted at 50 and released at 55 while the
master is dormant. A level sees nothing. `changed_at` holds 55, so an
edge derived from it is late by the pulse.

(e) *An assertion is not yet a reset* (R-ADR7, Z3). A Z80 is in the M1
of `LD (BC),A` behind a `DD` prefix, in an open wait. `/RESET` is low at
the rising edge of T2 and high again before T3. That is a special reset:
the instruction completes, its write included, the next opcode is fetched
and ignored, `PC` is cleared, and `I`, `R`, the interrupt flip-flops and
the mode stay (crates/top-z80/src/state.rs §1.2, `hw-measured`). Revision 2 revokes at the
assertion: the open fetch is cancelled, its bus released, the
continuation discarded and `seq` advanced. The write never happens. The
merged engine passes this case today
(`special_reset_finishes_the_store_and_ignores_the_next_opcode`, with its
prefix, open-wait and HALT variants), so revision 2 would have removed
behaviour that works. On the same CPU a pulse that no rising clock edge
sees does nothing (same section). Revision 2 counted it as an assertion
and reset the CPU.

(f) *The 68000's own pulse* (R-ADR7, M4). A 68000 executes `RESET`: it
asserts its pin, idles 124 clocks and releases it. An external reset
that arrives during the pulse is ignored (crates/top-m68000/src/engine.rs §7.2, `official`).
With revocation at the assertion the composition has already discarded
the continuation that holds the release. The routed lines stay asserted
and the Mega CD's peripherals are held in reset for good. The rule that
says "ignore it" is in the core; the destruction had happened in the
composition before the core was asked.

(g) *A stranded hold* (R-ADR7, C8). `TAS` has read its byte: the
`RmwRead` has retired, the record is Idle, and the arbiter holds the bus
for the write half (ADR-0004 §3.3). The CPU is reset before `RmwWrite`
is issued. Revision 2's four steps deal with the record, which is Idle.
Nothing releases the hold, and a Z80 waiting for that bus waits for
ever.

(h) *A pin in flight* (R-ADR7, M4). A reset is accepted between the
grant of a `Pin` cycle and its effect. Handled as a bus cycle, the
record is abandoned and its effect applied: the line is asserted by a
CPU that is in reset and will never issue the release.

(i) *The handshake and the limit* (R-ADR7, C8). Revision 2 had the
composition bound the master by max(`now`, `at`) "while an assertion is
not acted on". The fact it needs, `reset_seen`, is private core state,
and a probe is optional and absent in `Play`. It also called that edge
the master's bound: a master run with `until` equal to it may not
execute a phase at it, so the reset would never act.

Scenarios (j) to (l) are those of the second re-check. Revision 4
admits each, and the text below as revised in revision 5 forbids it.
Their edges are in clocks of the master.

(j) *An offer that nothing discharges* (R-ADR7b, finding 1). A Z80 is in
an open wait on an M1 fetch granted at 100, so T2 is 101. `/RESET` is
captured at 101. Its release is already on the source side and will be
captured at 102. Revision 4 offers the master "the next edge of its
clock from `since`", which is 101, and the stage transition at 102
bounds that run. The core's decision edge is 102, so it changes nothing.
The record and the accepted count do not change either, because a core
may rightly withhold `abandon`. The loop of ADR-0002 §3.5 takes its
least source again from the same `since` and the same master: 101, for
ever. No phase completes and no bound rises, which §3.5 proves cannot
happen. The two obvious repairs fail too. A loop that drops a source
whose run changed nothing never offers 102: with the pin held, the reset
that should be accepted there waits for a target nothing else will
ready. A loop that remembers "101 was offered" holds a value that must
survive a save between 101 and 102, and revision 4 calls these runs "not
state" without saying what a restored loop offers first.

(k) *A release the master is not free to take* (R-ADR7b, finding 2). A
master's cycle is granted with its effect at 38 and its `end` at 40. A
reset is accepted at 35: `abandon` returns 40 and the core's `now` is
40. The release is captured at 37. Revision 4 has the master leave reset
"at the edge that captures the release". A composition that wakes it at
37 either moves `now` back, and the first fetch after reset is requested
inside occupancy that other masters' bounds rest on, or runs a core
whose `now` is 40 with a limit of 38, which returns at once. The release
was the wake and it is spent: nothing makes the master a source again,
and it stays in reset with its pin released. If the pin is asserted
again at 39, revision 4 has two rules for one master, an exit at 37 and
offers from 39, and no order between them.

(l) *A grant the core has not heard of* (R-ADR7b, finding 3). A Z80
publishes an M1 fetch through the bank window while the 68000 bus is
busy, and returns `Blocked` at `Start`. The arbiter grants the fetch at
100, into an open wait, while the core is not running. `/RESET` is
captured at 101 and released at 102: the pulse of scenario (e). The core
is offered 101 and reads the capture before its retry, as it must. Its
T2 is "kept from that cycle's grant", and it was never told of a grant,
so d is `since`. It accepts: the fetch is cancelled and `PC`, `I`, `R`
and the interrupt state are cleared. Had its own `cycle` call returned
the same grant, the same pulse would be a special reset, and the
instruction and its write would stand. Which of the two happens depends
on whether a scheduler ran the core between 100 and 101, which no rule
requires or forbids. Retrying before deciding is not the repair: a
reissued `cycle` may grant a request that is still Posted, with an
effect that §4.3 makes irrevocable, and a write lands that the reset was
to cancel without trace. The stale position moves the decision too:
A = max(`now`, d) is taken from the request edge, where a core that
holds the receipt takes it from the edge of the cycle's next phase.

Scenario (m) is the one the confirmation check found in revision 5
itself. Revision 5.2 forbids it.

(m) *A dismissal the composition has not heard of* (R-ADR7c). A Z80
dismisses the pulse of scenario (e): captured at 101, released at 102,
decided at 102 as a special reset. Its `seen` takes the count.
Revision 5 has no call for a dismissal, so the composition's count is
the old one and it still holds the capture to be unaccepted. The
instruction completes and the core runs on. At 200 a later fetch is
granted into an open wait. The pair is cut at 200 and restored, so the
loop takes 200 for the limit of the last settling run. The `Start` is
run with one unit and a limit beyond 200: the grant spends the unit,
the return is a `StepLimit` and settles nothing, and the master is in
an open wait with `now` = 200. The offer's edge is the first at or
after `since` (101), `now` (200) and that limit (200): 200. The
last-offer test passes it, because 200 is not after
max(`released`, `now`) = max(102, 200). The master is offered 200 for
a pulse it decided 98 clocks earlier, in another transaction. The core
ignores it, because its `seen` is current, but test 5 of §13 requires
that nothing is offered after a dismissal, and a composition that
schedules by a decision it cannot see is the fault of scenario (i)
again. No rule on the record repairs it. The `now` term of the
last-offer test is there for a master that is ahead of its pulse and
has not decided it (scenario k with a second pulse: free at 40, a
capture at 38 released at 39, and one offer owed at 40, where the
reset is accepted). In both cases the composition holds an old count,
a release behind `now` and a master that is not Running. What
separates them is the core's `seen`.

**ADR-0002 §6 — replace the bullet "Asynchronous lines" with:**

> - **Asynchronous lines.** Reset, and any other line a spec declares
>   asynchronous, has a receiving record like any line, with the filter
>   `Stages(1)` on the receiver's clock and the edge rule `Into(v)` for
>   the asserted level v. At each edge of its clock the receiver
>   **captures** what a `Direct` sample at that edge would read. So an
>   assertion at t is first captured at the first clock edge strictly
>   after t, and a pulse that begins and ends between two edges is never
>   captured and does nothing. For the Z80 that is the pin (crates/top-z80/src/lib.rs
>   §1.2: `official` for the setup rule, `hw-measured` for the short
>   pulses). For the other CPUs it is `placeholder`. Two source changes
>   at one instant count as under `Direct`: by the level before the
>   instant and the level after it.
> - **The record is read as a start, not as a sample** (§3.2). A core
>   never samples it. The core's `Inputs` carry, by value:
>
>   ```rust
>   pub struct AsyncIn { pub level: u8, pub edge_id: u64, pub since: u64, pub released: Option<u64> }
>   ```
>
>   `level` is the captured level. `edge_id` counts the captures of the
>   asserted level that follow a capture of the other one. `since` is
>   the clock edge of the latest of those. `released` is the first later
>   edge that captured the other level, and `None` while there is none.
>   All four include every capture at or before the edge of the phase
>   that reads them, which is what lets a master whose `now` is behind
>   the change see it. A capture is a stage transition, so none falls
>   before the bound of a run and one value serves the whole run.
> - **The receiver decides, and only from the record and its own state**
>   (ADR-0004 §2.3): at which edge d a captured assertion is decided,
>   and whether it is accepted as a reset or dismissed. Its own state
>   includes the receipt of every grant made to it, which it takes
>   first if it was not running when the grant was made (revision 5,
>   ADR-0004 §2.3). It decides at A = max(`now`, d), as a phase of
>   class start, and changes nothing on the capture's account before.
>   So a cut before A holds a core that has not acted and a record that
>   says what it will read, whatever order the host ran things in.
> - **A core that accepts calls `Bus::abandon`** (§4.2, §4.3) in the
>   same step and takes the edge it returns as its `now`. What the reset
>   then does to the CPU is a spec item (for the Z80, crates/top-z80/src/state.rs §1.2 and
>   U-0240).
> - **A core that dismisses calls `Bus::dismiss`** (§4.2) in the same
>   step (revision 5.2). Nothing is disposed of. The call is how the
>   composition learns that the capture is decided, as `abandon` is for
>   an accept.
> - **A capture makes its receiver a source** (§3.1). The composition
>   keeps, in the master's record, the count of the capture its master
>   last **decided**: the one for which `abandon` or `dismiss` was last
>   called (revision 5.2; revision 5 counted `abandon` alone). It is
>   one count, written by both calls in the same way. A capture with
>   any other count is **undecided**. A Running master with an
>   undecided capture needs nothing more: it reads the record at its
>   own `now`, as always. A
>   master in any other state (Posted, in an open wait, `Pending`,
>   Effected or Dormant) is **offered** edges of its own clock.
>   Revision 5 defines the offer:
>   - **An offer at e is a run of the master with a limit beyond e**,
>     after skipping it to e if it is Dormant and behind e. The edge of
>     a source is where a phase executes, and `until` is the first edge
>     at which none may. An offer at e is taken before the arbitration
>     of e on every bus its master has a request on (§3.1, the abandon
>     row).
>   - **A run settles every edge before its limit.** That is any run
>     whose inputs carried the capture, an offer or not, that returns
>     `Blocked` or `Dormant`, or returns `Bound` with `now()` at or
>     after the bound in force. Inside its limit the record is constant
>     (above), so the core has taken every decision it could take
>     before that limit (ADR-0004 §2.3), and whether it changed
>     anything plays no part. A return that §10 counts as `StepLimit`
>     settles nothing, and the master is run at the same edge again:
>     each such run spent its unit on a phase, and the phases at one
>     edge are finite (§3.5).
>   - **The offer's edge** is the first edge of the master's clock that
>     is at or after `since`, at or after the master's `now`, and at or
>     after the limit of its last settling run. So an offer at which
>     the core decides nothing is followed by a later one, and never by
>     itself.
>   - **The last offer.** Offers end when the capture is decided: at
>     the call of `abandon` or of `dismiss` for it (revision 5.2). No
>     edge is offered on account of a decided capture, in any later
>     transaction and from any cut, because the count is state and the
>     cut holds it. For a capture that is still undecided once its
>     release is captured, an offer is owed only
>     while its edge is at or before the later of `released` and the
>     master's `now`. For a decision deferred through the core's own
>     phases, those phases remain sources through the decision
>     (ADR-0004 §2.3). That decision needs no further offer.
>   - **None of the offers is state.** The limit of the last settling run is
>     bookkeeping of one pass of the loop. At a cut at C every offer
>     before C has been settled and none at or after C has been made,
>     because offers are sources of the loop (§3.5, §7). A loop that
>     starts from a cut, restored or not, therefore takes C for that
>     limit. A settled offer at which the core decided nothing left
>     nothing to restore.
>
>   With this the progress argument of §3.5 covers offers: every
>   iteration settles an edge, completes a phase or raises the least
>   bound.
> - **A master held in reset is Dormant** (§5.1) on a grid of every
>   clock. Its **exit** is a phase of class start at W = max(`now`,
>   `released`): the later of the edge `abandon` returned, from which
>   the master is free, and the edge that captured the release
>   (revision 5). The release is not an event the master must be awake
>   for. It is a level in the record, which the exit reads when the
>   master gets there.
>   - While the level is asserted the master has no bound of its own.
>     Once the release is captured it is a source at W, and the
>     composition runs it there with a limit beyond W, skipping it
>     first only if it is behind W.
>   - **No offer, wake or skip names an edge before the master's
>     `now`.** A release captured before `now` is taken at `now`. The
>     committed occupancy that put `now` there stands to its `end`, the
>     abandoned effect is applied once, at its edge, and no bus of the
>     master is released early (§4.3).
>   - A new capture before W is an undecided capture like any other.
>     Its offers begin at or after `now`, the core decides it at
>     A = max(`now`, d) before the exit, and an accept calls `abandon`
>     again, which finds nothing to dispose of and returns `at`. So a
>     master whose pin is released and asserted again inside its
>     committed occupancy does not leave reset in between.
>   - The first phase after the exit is at or after W. What the CPU
>     does from there is its spec's reset sequence.

**ADR-0002 §3.1 — in the table of phases, add a row:**

> | abandon | a master that accepts a reset gives up its transaction, its holds and its pins (§4.3) | start, before the arbitration of that edge |

**ADR-0002 §3.1 — replace the own-bound table with:**

> | state | own bound | can an influencer move its next phase? |
> |---|---|---|
> | Running: at a stop point, no transaction. That includes a core that has taken a result and owes its in-cycle sample (§4.2) | `now`, the edge of its next phase | no: an input change is seen at that phase or later |
> | Posted: request published, not granted | `earliest(req)` under committed state | yes: a reset cancels it, a map change redirects it (§3.4, §4.3) |
> | Granted, effect scheduled | the in-cycle sample's edge if that sample is unconsumed and before the effect; else `effect` | no: only its own `abandon` ends it (§4.3) |
> | Effected, result not taken | `effect`: the result is due at once (§4.2) | no |
> | Granted, open: the target is not ready | none | yes: whoever readies the target; a reset |
> | Dormant: quiescent (§5.1) | none | yes: its wake set |
> | Posted, Granted, Effected or Dormant, with an undecided capture and an offer owed (§6) | the offer's edge, when that is before the row's own bound. A Running master keeps `now` | no: only a run of this master settles an offer |
> | Dormant, held in reset, the release captured and no offer owed (§6) | W = max(`now`, `released`), the exit | yes: a new capture, which is decided first and no earlier than `now` |

**ADR-0002 §4.2 — add to the `Bus` trait:**

```rust
    /// The calling master accepts a reset at the edge `at` (§6). The composition revokes
    /// its transaction, releases its holds and returns its pins to their reset level (§4.3).
    /// Returns the edge from which the master is free: `at`, or the end of committed occupancy.
    fn abandon(&mut self, master: MasterId, at: u64) -> u64;
    /// r5.2. The calling master dismisses, at the edge `at`, the reset capture it read there
    /// (§6). The composition records that capture's count as decided, as `abandon` does, and
    /// changes nothing else: no record, hold, pin, line or occupancy.
    fn dismiss(&mut self, master: MasterId, at: u64);
    /// r5. Whether the calling master's transaction `seq` has been granted and not yet
    /// retired: its record holds `seq` and is Granted or Effected. Pure: it starts, readies,
    /// retries and consumes nothing (§6; ADR-0004 §2.3).
    fn granted(&self, master: MasterId, seq: u32) -> bool;
```

> `abandon` has no default. A bus that did nothing would leave a record,
> a hold or a pin behind with no error, which is the fault the rejected
> `z80_decode` default had (ADR-0007 §3). It is a phase of class start at
> `at`, and each arbiter at that edge must see
> every due abandonment that can change its contenders, occupancy or
> holds before choosing a winner (§4.4). Two accepting masters at the
> same edge each dispose of their own resources. An arbitration on a
> disjoint bus can proceed independently if neither call can affect it.
>
> `granted` has no default either (revision 5): `false` from a bus that never looked
> is scenario (l) of ADR-0007 §5 with no error. It takes `&self`,
> because it exists for the one place where `cycle` would be wrong: a
> reissued `cycle` may grant a request that is still Posted, and a grant
> with a scheduled effect is irrevocable (§4.3). For a record that is
> Granted or Effected a reissued `cycle` starts nothing and returns
> where the record stands (§4.3, the table), and that is how the core
> then takes its receipt. A core calls `granted` only with a capture
> pending (ADR-0004 §2.3), so it costs nothing on any other path.
>
> *Added 2026-12-03 (prior discussion):*
>
> ```rust
>     /// The calling master leaves reset at W = max(free, release capture) (§5, part 6).
>     /// The composition clears any state it keeps for "held in reset" in this phase.
>     fn exit_reset(&mut self, master: MasterId, at: u64) {}
> ```
>
> `exit_reset` **does** have an empty default, unlike `abandon`,
> `granted` and `dismiss`. Those three change or report state every
> composition keeps (records, holds, pins, decided counts), so a bus
> that did nothing would be wrong with no error. Reset-held bookkeeping
> is optional: a composition that keeps none has nothing to clear, and
> that is every test bus and the SH-2 pair bus as of this date. A
> composition that does keep such state must override it. The MD
> scheduler checks this in debug builds: on every entry, a master the
> board still treats as waiting for release must still be held in
> reset, so a missing or late `exit_reset` fails at once instead of
> livelocking the run. *2026-12-04 (prior discussion):* VRES is an SH-2
> interrupt (level 14), not an SH-2 reset, and the 32X button reset and
> master watchdog drive only the MD reset line, whose exit already goes
> through the MD scheduler's `exit_reset`. The SH-2 pair therefore keeps
> no reset-held state and needs no override. A future composition that
> does hold an SH-2 in reset must override it and call it from the SH-2
> core.
>
> `dismiss` has no default (revision 5.2): a bus that did nothing is
> scenario (m) of ADR-0007 §5 with no error. It is part of the phase of
> the decision, at `at`. It changes no contender, occupancy or hold, so
> it has no order against the arbitration of that edge and needs no row
> in §3.1. The count it records is the one step 4 of `abandon` records
> (§4.3): the count of the master's record at `at`, which is the
> `edge_id` the core read. The release of that capture was captured at
> or before `at` (ADR-0004 §2.3, rule 2), and a bus may check it.

**ADR-0002 §4.3 — replace the three bullets under "Revocable until
grant" with:**

> Only a reset of its master revokes a transaction, and it does so
> inside `abandon(master, at)`, in one step:
>
> 1. **The record.**
>    - *Posted*: cancelled without trace. (A map change still redirects
>      a Posted request, §3.4.)
>    - *Granted, open*: cancelled. The target is unchanged and the bus is
>      released at `at`.
>    - *Granted with a scheduled effect, a bus cycle*: irrevocable.
>      Occupancy through `end` stands and the effect is applied at its
>      edge. The record is marked **abandoned**: when the effect has
>      been applied the composition discards the result and returns the
>      record to Idle itself. This is `placeholder`: what a real bus and
>      target do when the cycle's master is reset between grant and
>      effect is U-0123, and U-0240 for a Z80 write. A spec may suppress
>      the effect. It may not shorten committed occupancy, because other
>      masters' bounds rest on it.
>    - *Granted with a scheduled effect, a `Pin`*: cancelled, and its
>      effect is not applied. A `Pin` occupies no bus, so no other
>      master's bound rests on its length. Step 3 sets the pin.
>    - *Effected*: the retained result is discarded and the record is
>      Idle. Its occupancy stands.
> 2. **The holds.** Every hold an arbiter keeps for this master is
>    released at the edge step 4 returns. That is the hold between the
>    halves of a read-modify-write whose read has retired and whose
>    write was never issued (ADR-0004 §3.3).
> 3. **The pins.** Every output pin of this master that is not at the
>    reset level its board table names is driven to it, as a line change
>    one clock after the edge step 4 returns. The edge is `placeholder`;
>    that a CPU in reset stops driving its outputs is `official` for the
>    Z80 (crates/top-z80/src/state.rs §1.2).
> 4. **The edge.** The composition records the capture's count as
>    decided (§6) and returns the later of `at` and the `end` of every
>    bus occupancy of this master that step 1 left standing: an
>    abandoned cycle's, that of a cycle completed inline whose `end` is
>    still ahead, that of a retired read half.
>
> The core calls neither `cycle` nor `finish` for what it abandoned, and
> it advances `seq`, so nothing stale can match.

**ADR-0002 §5 — in the `Master` trait, replace the comment of `Inputs`:**

```rust
    type Inputs;   // one `Received` per sampled input line, one `AsyncIn` per asynchronous one (§6)
```

**ADR-0002 §5, guarantee 4 — add:**

> An asynchronous line is the exception: the core reads its `AsyncIn` at
> the top of every pass of its loop, and acts on it only as §6 says.

**ADR-0004 §2.3 — add at the end:**

> **Asynchronous inputs.** For each one the core keeps `seen`, the
> capture count it has disposed of. It is core state. While
> `inputs.reset.edge_id` equals it there is nothing to do. Otherwise a
> capture is **pending**, and the core's spec gives two things, from the
> record and the core's state and never from the bound or from where the
> bus stands:
>
> - the **decision edge** d, at or after `since`, or "not yet";
> - the **outcome** at d: accept, or dismiss.
>
> | core | d | outcome |
> |---|---|---|
> | Z80 | `since`. One clock later if `since` is the T2 rising edge of the M1 cycle the core is in, which it keeps from that cycle's grant (crates/top-z80/src/state.rs §1.2) | not at T2: accept. At T2: accept if the next edge captured the asserted level too (`released` is `None` or later than d). If `released` is d, dismiss as a **special reset**: the instruction and its writes stand, and the core marks the next opcode fetch as the dummy one |
> | 68000 | `since`. Not yet, while the core is between the two `Pin` cycles of its own `RESET`, from the commit of the first to the commit of the second (crates/top-m68000/src/engine.rs §7.2) | accept. On leaving its own pulse: accept if `level` is still asserted, dismiss if not |
> | SH-2 | `since` (`placeholder`) | accept |
>
> **The decision is a phase at A = max(`now`, d).** It is taken before
> the ordinary phase of a stop point at or after d, and in place of
> returning `Blocked` or `Dormant` when the ordinary phase is refused. If
> A is not before the bound, the engine has changed nothing on account of
> the input. Otherwise, in one step with no stop point inside:
>
> - **Dismiss.** `bus.dismiss(master, A)` (revision 5.2); `seen` takes
>   the count; the core keeps what its spec says a dismissed assertion
>   leaves (the Z80's pending special reset). Nothing else changes, in
>   the core or behind the bus.
> - **Accept.** `free = bus.abandon(master, A)`; `seen` takes the
>   count; `now = free`; the continuation, both sample states, the
>   latches and any retained result are discarded; `seq += 1`; every
>   `accepted` takes the count read now; `Accept { kind: Reset, at:
>   free }` is probed; the core enters its reset state, which is dormant
>   while `level` is asserted.
>
> The engine does not look at its position to decide what the bus did,
> and it has no drain path. A capture that arrives while an earlier one
> is pending replaces it in the record; the core decides on the record
> as it reads it, and an accepted reset clears whatever a dismissed one
> left.
>
> `seen` changes in those two steps only, and each makes its call. So
> at every cut the composition's count for the line (ADR-0002 §6) equals
> the core's `seen` (revision 5.2).
>
> **Receipt before decision** (revision 5). A core does not read a
> pending capture from a position that is behind its record. Two
> positions can be, and with a capture pending the core brings each up
> to date first:
>
> - **At `Start`** the core holds no receipt for its current `seq`. It
>   calls `bus.granted(master, seq)` (ADR-0002 §4.2).
>   - `false`: the request is Posted or was never published. The core
>     evaluates the pending capture from `Start` before issuing the
>     request. If acceptance is due, it calls `abandon` first. If d
>     is “not yet” because of the core's own pulse, its ordinary phases
>     proceed under the bound, including the unpublished release `Pin`
>     whose commit ends that deferral.
>   - `true`: the cycle was granted while the core was not running.
>     The core reissues `cycle`, which starts nothing for a granted
>     record, and stores what it returns as at any `Start`: its
>     position, its `now` and, for a Z80 opcode fetch, the T2 edge.
>     That is the start of that cycle and spends its unit (ADR-0002
>     §5).
> - **In an open wait** the core holds a receipt that the readying of
>   the target may have overtaken. Its record is granted, so it
>   reissues `cycle` without asking and stores what has changed. A
>   reissue that finds the wait still open is the refusal it always
>   was and spends nothing.
>
> Then it reads the capture. So neither d nor A depends on whether a
> scheduler ran the core after the grant or after the readying, and
> "the M1 cycle the core is in" in the table is every granted one.
>
> **Deferral is bounded, and a dismissal needs the release**
> (revision 5). Two rules bind every row of the table and every row
> added to it. They are what lets a composition settle every edge
> before a run's limit and stop its offers at the release (ADR-0002
> §6).
>
> 1. d is later than `since` for two reasons only. *To read later
>    captures of the same assertion* (the Z80 at T2): d is then never
>    later than the edge that captures the release. *Because of a
>    condition that only the core's own phases end* (the 68000 between
>    its two `Pin` cycles): for as long as it holds, the core is at a
>    position with a bound of its own (ADR-0002 §3.1), never Posted
>    behind another master's cycle, in an open wait or Dormant, and it
>    decides at the stop point at which the condition ends.
> 2. A capture is dismissed only if its release was captured at or
>    before the decision.
>
> **In its reset state** (revision 5) the core's ordinary phase is the
> **exit**, a phase of class start at its `now`. With `level` released
> the core leaves reset as its spec says. With `level` asserted it
> returns `Dormant`. `now` is the edge `abandon` returned and the
> composition runs the master no earlier, so the exit is at max(`now`,
> `released`) (ADR-0002 §6). A capture pending there is decided first,
> as at any stop point: a core in reset has no M1 and no pulse of its
> own, so it accepts, and its `abandon` has nothing to dispose of.
> `now` never decreases: at an accept the edge returned is at or after
> A, and `skip_to` ignores an edge at or before `now`. For the budget
> of ADR-0002 §5 the exit is the dormant-grid phase of its edge: a unit
> when the core leaves, nothing when it stays.

**ADR-0004 §7, dormant table — replace the row "68000 | held in reset":**

> | every core | held in reset | yes | grid of every clock; it leaves at the later of its `now` and the edge that captures the release (ADR-0002 §6) |

*Why the core decides.* The two facts that separate a special reset
from a normal one are which clock edges saw the pin, and where T2 of the
current M1 is. The first is the record's. The second is the core's: it
depends on the grant of a cycle the core issued and, in a halted Z80,
on a dummy M1 that has no record at all. A composition that qualified
the pin would need the Z80's micro-program. The same holds for the
68000's own pulse.

*Why the composition disposes.* It owns the record, the arbiter's holds
and the lines, and it is the only party that knows their state at the
edge of the decision (scenarios b, g, h). It also puts the rule in one
place in `top-bus` and not in five engines.

*Why a call, and why on `Bus`.* The composition has to learn that a
capture was accepted, in `Play`, at the edge it happened (scenario i).
The core is the one that knows, and `Bus` is the only way a core speaks
to the composition. A call the other way, `Master::reset(at)`, would
have the composition decide, which is scenario (e).

*Why not a `Received` plus an edge (prior discussion's form).* The level and count
of a `Received` are those of a sample, which is what makes scenario (a).
Two fields with two reading rules in one struct is the confusion R2b asks
to have explained ("state what `Received.since` means for RESET").

*Why a run settles edges, and why that is not state* (revision 5).
Revision 4 was right that a run in which the core decides nothing
leaves nothing in the state, and wrong to conclude that the loop needs
nothing: the loop needs to know that the edge is done. The limit of the
run says so. Inside it the record is constant, and a core that returned
without spending its budget has decided everything it could decide
before it, which is what the two rules on deferral guarantee. It need
not be saved because a cut says the same thing: every source before the
cut has been taken. A cursor kept in the image would be a second copy
of the cut's time, and one more thing for a restore to get wrong.

*Why a query, and why not the retry* (revision 5). The core has to learn
of a grant that the composition made without it, and the call that
would tell it, `cycle`, is also the call that grants. `granted` cannot
grant. Three other ways were weighed. Making every record that is
granted while its master is stopped a source at its grant edge delivers
the receipt in time, at the price of one more run per contended cycle
on the hot path, for a fact only a reset reads. Carrying the grant in
`AsyncIn` gives one value for a whole run, which is stale as soon as
the core's own `cycle` is granted in that run. Letting the composition
qualify T2 is the alternative §17 already rejects.

*Why the exit waits for `now`* (revision 5). The edge `abandon` returns
is a promise to the other masters, whose bounds rest on the occupancy
it stands for. A release that comes earlier changes a level in the
record and nothing else. Reading it at `now` needs no wake to be
remembered, so a restore between the release and `now` has nothing to
reconstruct.

*Why a call for a dismissal* (revision 5.2). Revision 5 had none. It
held that the two rules on deferral end the offers from what the
record already holds, and that a call would cost a third required
method and a second kind of count. The rules do end the offers for a
capture that nobody has decided. They cannot say that somebody has,
and scenario (m) is the difference: a master that dismissed long ago
and a master that is ahead of its pulse look the same from the record.
Only the core knows which it is, and `Bus` is how a core speaks to the
composition, which is the argument that put `abandon` there. The
method is paid for. The second count is not: `dismiss` writes the count
`abandon` writes, and the composition asks one question of it, whether
the capture is decided. Two ways without a call were weighed. Counting
a capture as decided once a run settles an edge past its release is a
second count in the image, and it is wrong for a 68000 that defers
through its own pulse. Reading `seen` through `Master` is the private
state of scenario (i). The rule about the release stays. It no longer
ends the offers after a dismissal. It bounds them for a capture whose
decision waits on the core's own phases.

**Code.** *Revision 5, landing with L3:* `crates/top-bus/src/lib.rs`:
`Bus::granted`, with no default, implemented by every bus that
implements `abandon` (L1 lists them) from the phase and `seq` of the
master's record. `crates/top-vectors/src/rig.rs`: the offer of §6 with
the limit of the last settling run as loop bookkeeping, outside
`RigScalars`, taken from the cut after a restore; the `StepLimit` rule;
a reset-held master as a source at W; a log of offered edges for the
tests. `crates/top-z80`, `crates/top-m68000`: receipt before decision at
`Start` and in an open wait; the exit at `now` in the reset state;
`skip_to` ignores an edge at or before `now`. Nothing in L1 changes.
*Revision 5.2, landing with L3:* `crates/top-bus/src/lib.rs`:
`Bus::dismiss`, with no default, implemented by every bus that
implements `abandon`. `crates/top-vectors/src/test_bus.rs`: the count
in `BusScalars` is the decided count, written by `abandon` and by
`dismiss`; `dismiss` asserts that the release was captured at or
before `at`; the bus counts the calls. `crates/top-z80`,
`crates/top-m68000`: the dismiss step calls it.
*As in revision 4:*
`crates/top-bus/src/lib.rs`: `AsyncIn` with `pod_struct!`;
`Bus::abandon`; docs of `Master::Inputs`. `crates/top-bus/src/line.rs`:
a start-class read of a `Stages(1)` record that returns an `AsyncIn`.
`crates/top-bus/src/record.rs`: an `abandoned` field (a new id in
`pod_struct!`, covered by `is_valid`); `cancel_uncommitted` becomes
`abandon`, which performs step 1 and returns the occupancy that stands;
`apply_effect` on an abandoned record returns it to Idle.
`crates/top-vectors/src/test_bus.rs`: the reset line's record becomes a
`Stages(1)` one and `reset_due` goes; `abandon` performs the four steps;
the accepted count joins `BusScalars`. `crates/top-vectors/src/rig.rs`:
the run loop offers the phases of §6 and gives each run a limit beyond
its edge; `RigInputs` carries the `AsyncIn` (§10). `crates/top-z80`:
`Z80Inputs.reset: AsyncIn`; `reset_at`, `reset_due`, `reset_id` and the
drains in `check_reset` and `retire` go; the T2 rule reads `since` and
`released`; `seq` advances on reset. `crates/top-z80/tests/fuzz.rs`: its
bus implements `abandon`. `crates/top-m68000` (prior discussion): `Inputs.reset:
AsyncIn`; `reset_pending` and the position test in `reset_sample` go;
the own-pulse flag.

---

## 6. The step budget (M3)

**Decision.** Accepted, and made the rule for every core. `Limit.steps`
counts steps as ADR-0002 §3.1 defines them: one unit for each stop point
the core passes. ADR-0004 §7 calls the micro-op and the M-cycle "the
step", which is a different unit, and the two engines read it
differently: prior discussion spends one unit per position, prior discussion one per
M-cycle. Revision 3 fixes three things revision 2 left open: what an
inline `Done` costs, how the cause of a return is told, and what a step
that crosses the bound counts as.

*Failing scenarios.* (a) The merged rig runs its every-stop-point plan
with `steps: 1` (`crates/top-vectors/src/rig.rs`) and restores into a
fresh pair after each return. With an M-cycle budget, a Z80 cycle that
comes back `Done` goes through `Start`, `InCycle` and the commit in one
call, so the state between the start and the sample is never saved, and a
core that forgot to keep the sample's edge passes ADR-0004 §13 test 5.
(b) ADR-0002 §7 defines exact mode by `Limit.steps` = 1, "so every phase
of every master executes in global time order". With a micro-op budget a
68000 executes a sample, a start and a result in one call. (c) *An inline
`Done`* (R-ADR7). Revision 2 listed "a `cycle` that returned `Granted` or
`Done`" and "a result taken" as two units. A one-call `Done` is both, and
prior discussion's `access` commits it in the pass of its start. Read as two
units, the every-stop-point plan would have to save a state between an
inline start and its result, and there is no stop point there. (d) *The
inferred cause* (R-ADR7). Revision 2 told `StepLimit` from `Bound` by
`now` < `until`. A 68000 with one unit left starts a 70-clock divide at
90 with `until` = 100: the step ends at 160, the unit is spent, and both
causes hold. And a sample refused at 40 because a bus call had lowered
`until()` to 40 leaves `now` below `Limit.until` with units to spare; a
test against `Limit.until` counts that `StepLimit`.

**ADR-0002 §5 — add after the declaration of `Limit`:**

> `Limit.steps` is a budget of **steps** (§3.1): one unit for each stop
> point the core passes. A stop point is passed when its phase executes.
>
> | the phase | a unit is spent when |
> |---|---|
> | a sample: pre-cycle, in-cycle, or on a dormant grid | it is taken |
> | a start | `cycle` returns `Granted` or `Done` |
> | a result | `finish` returns `Done` |
> | an asynchronous decision (§6) | it accepts or dismisses |
> | a step with no phase: an internal micro-op | it is charged |
>
> - **A cycle that completes inline is one unit.** `Access::Done` is a
>   start and its effect in one call. No `finish` follows, and there is
>   no stop point before one. The commit that follows the last phase of
>   a micro-op belongs to that phase's unit, so a one-call `Done` with
>   no sample owed commits in the unit of its start. A cycle that came
>   back `Granted` costs a second unit at its result. An owed sample is
>   always a unit of its own.
> - **A refusal spends nothing**: the bound, `Posted`, `Pending`, an
>   open sample, an asynchronous decision that is not due.
> - An engine never executes two phases for one unit. It may spend a
>   unit on a pass that has no phase, such as the bookkeeping of an
>   instruction boundary: where `run` returns is not observable
>   (guarantee 5).
> - With no unit left the core returns `Stop::Bound` before the next
>   stop point, an asynchronous decision included, and has changed
>   nothing. A call with `steps` = 0 executes nothing.
> - **The budget is an argument of one call.** A core keeps no count
>   between calls, and nothing of it is state.

**ADR-0002 §10 — add after the paragraph "Stop causes":**

> A `Stop::Bound` return is counted, in the order above: `Target` or
> `Bound` if `now()`, the edge of the master's next phase, is at or
> after the bound in force at the return, which is the lower of
> `Limit.until` and the bus's `until()` at that moment; `StepLimit`
> otherwise. So a step that began before the bound and ended at or
> after it (§5, guarantee 3) is counted `Bound` even if it also spent
> the last unit, and a bus call that lowered `until` during the run is
> counted by the lowered value. `now()` must therefore be the edge of
> the next phase at every position (ADR-0004 §2.2).

**ADR-0004 §7 — in the first table rename the column `step` to `unit of
the description`, and add under the table:**

> A unit of the description is not a step. A step is the work behind one
> stop point (ADR-0002 §3.1), so a micro-op with a poll, a cycle that is
> granted and an in-cycle sample is four. `Limit.steps` counts steps
> (ADR-0002 §5).

**Code.** `crates/top-z80/src/engine.rs`: spend a unit at `Start`, at
`InCycle` and at the result, not only in `retire` and `HaltSample`.
`crates/top-vectors/src/toy.rs`: follow the same rule. On main at `1138063`, the 68000 loop gates each position through
`allowed`. At `Finish`, `now()` uses the reported effect, raised to
the sample edge if a sample was taken. An inline result with no sample
commits in the start pass. With both a known sample and an effect, the
merged engine can still select the sample first regardless of their order.
L2b migrates this path with the shared bus. Test 7 gates accounting on
both engines. Test 1 gates the order of result and sample.

---

## 7. The 68000 items (M1, M2, M4)

### 7.1 `InsnEnd` (M1)

**Decision.** Accepted, renamed. prior discussion adds `ProbeEvent::Retire`.
"Retire" already names what `finish` does to a record throughout
ADR-0002, so the event is `InsnEnd`. Every core raises it, once per
instruction, and it is the one way an instruction's vector ends. An
`Accept` of `Dormant` ends nothing.

*Failing scenario.* ADR-0004 §11 ends a vector at the next `Insn`. A
vector whose instruction finishes with the trace bit set, or with an
interrupt pending, has no next `Insn` at the instruction's end: the core
enters the trace or interrupt sequence first, and the next `Insn` is the
handler's, tens of clocks and several stack writes later. The pinned
oracle ends at the instruction's end. The rig then compares a state the
oracle does not describe, or the core must skip its boundary check to
pass, which bends the core to the vector.

*Failing scenario for ending on a dormant accept* (R-ADR7, M1). The
merged `TestBus` ends a vector at any `Accept` of `Dormant` or `Halted`.
A Z80 grants its bus between two M-cycles of one instruction and reports
`Accept { kind: Dormant }` (crates/top-z80/src/engine.rs §7.5). A vector that scripts BUSREQ
across `LD (HL),n` ends after the operand fetch, before the write, and
its final state is compared with an instruction that has not finished.
`Dormant` says the master is quiescent. It does not say why.

**ADR-0004 §9 — in `ProbeEvent`, add after `Insn`:**

```rust
    InsnEnd { master: MasterId, at: u64 },   // the instruction of the last `Insn`, and any exception it raised synchronously, has finished
```

**ADR-0004 §9 — add:**

> `InsnEnd` is raised in the commit of the instruction's last micro-op,
> before the boundary's trace and interrupt decisions, with `at` the
> edge of the phase that would come next. A commit happens once (§2.2),
> so there is one `InsnEnd` for each `Insn` under every split. An
> instruction that raises an exception synchronously has one too, in
> the last commit of the exception's entry sequence and not where it
> faulted. An instruction that enters a dormant state (`STOP`, HALT,
> `SLEEP`) raises `InsnEnd` and then the `Accept` of that state. A
> master that goes dormant for any other reason (a granted bus, a held
> reset) raises the `Accept` alone.

**ADR-0004 §9.1, cut-time table — replace the first row's event list**
with "`Insn`, `InsnEnd`, `Before`".

**ADR-0004 §11, "How a vector ends" — replace the paragraph with:**

> **How a vector ends.** At the first of: `InsnEnd`; an `Accept` of
> `Halted` that no `InsnEnd` precedes, which is a double fault; or the
> vector's own clock limit, which is a failure. An `Accept` of `Dormant`
> does not end a vector: the rig skips the master to its wake and runs
> it again. An instruction that raises an exception synchronously ends
> when the exception's entry sequence has finished.

**Code.** `crates/top-bus/src/lib.rs`: `ProbeEvent::InsnEnd` (prior discussion
adds it as `Retire`). `crates/top-m68000/src/engine.rs`: the rename.
`crates/top-z80/src/engine.rs`: raise it in the last commit of each
instruction, HALT included. `crates/top-vectors/src/test_bus.rs`,
`rig.rs`, `toy.rs`: end on `InsnEnd`; drop the next-`Insn` rule and the
`Dormant` terminal; `execute` no longer fails a master that returns
`Stop::Dormant` with input changes still scripted.

### 7.2 Class B polls (M2)

**Decision.** Accepted. `POLL` never implies `SHIFT`.

*Failing scenario.* A class B instruction has the row `np [IPL]nw`: the
sample is at the start of the final write, after an earlier prefetch
(crates/top-m68000/src/engine.rs §6.3, `consensus`). ADR-0004 §3.4 item 4 says the decision is
made "on a microcycle with `IRC → IR`", and the merged generator
therefore set `SHIFT` on every polled micro-op. For `ADDQ.W #1,(A0)`
followed by `NOP` and `RTS`, the prefetch moves `NOP` into `IR`; the
polled write then moves `IRC` into `IR` a second time, and the next
instruction decoded is `RTS`.

**ADR-0004 §3.2, flag table — replace the `POLL` row:**

> | `POLL` | the `[IPL]` decision (§3.4). It moves nothing in the queue: a polled program read carries its own `SHIFT`, a polled write carries none |

**ADR-0004 §3.4 — replace item 4:**

> 4. **The Group 1 decision** is made at the micro-op the spec's class
>    names: the `POLL` flag. For classes A and C that is a prefetch, which
>    also moves `IRC → IR`. For class B it is the final write, after the
>    prefetch that moved the queue. `IR → IRD` is a third enable,
>    `LOAD_IRD`. On which micro-op a class B instruction latches `inl` is
>    the spec's; the tables put `INL` with `POLL`, `placeholder`.

**Code.** `tools/tablegen/src/model.rs`: `POLL | INL` without `SHIFT` for
a polled micro-op that is not a fetch (the two-line change of prior discussion),
with regenerated `crates/top-m68000/src/tables.rs` and
`continuations.lock`.

### 7.3 What belongs to the board (M4)

**Decision.** Accepted with two conditions.

**(a) `TAS` write-back is the composition's.** The core always issues
both halves.

*Failing scenario.* ADR-0004 §3.3 puts `rmw_writeback` in the core's
`cfg`. A core that skips the write changes the bus: the ten-clock cycle
with the bus held across both halves happens on every board
(crates/top-m68000/src/engine.rs §3.1 item 3), and only the latching of the write fails, in
the arbiter and the VDP (crates/top-m68000/src/engine.rs §7.1, `hw-measured`). A flag in the
CPU also cannot differ by target, and whether every target on a board
drops the write is among the per-revision cases of U-0012.

**ADR-0004 §2.1 — in the code block, replace the comment of `cfg` with**
`// master id, clock`.

**ADR-0004 §3.3 — replace the first bullet:**

> - `TAS` on memory is two cycles of kinds `RmwRead` and `RmwWrite`. The
>   arbiter holds the bus between them. The core always issues both.
>   Whether the write reaches memory is the board's: the target of the
>   `RmwWrite` applies it or drops it by a board-table entry, which is
>   machine identity (crates/top-m68000/src/engine.rs §7.1).

**(b) The `RESET` output is a transaction.** prior discussion exposes it as a
getter, `reset_asserted()`, that the composition is to poll. That is
rejected.

*Failing scenario.* The pulse lasts 124 clocks (crates/top-m68000/src/engine.rs §7.2,
`official`). A 68000 that leads its followers runs the whole `RESET`
instruction inside one batch. A composition that polls after `run`
returns reads "not asserted" and the Mega CD's peripherals are never
reset. One that happens to poll in the middle has a change with no time:
the lines it drives change at whatever edge the poll was made, the
receivers' frontiers were never held back for it, and the result depends
on batching. ADR-0002 §6 already says a pin a CPU drives is a transaction
with `grant < effect`; the contract had no kind to issue it with.

**ADR-0004 §3 — in "Micro-op kinds", replace** "the `RESET` pulse" **with**
"the two edges of the `RESET` pulse, each a `Pin` cycle (ADR-0002 §4.2)".

**ADR-0004 §7, dormant table — replace the row "68000 | `RESET`
instruction":**

> | 68000 | `RESET` instruction | no | 128 idle clocks, of which two micro-ops are `Pin` cycles: the assertion and, 124 clocks later, the release. Where the pulse sits in the 128 is `placeholder` (crates/top-m68000/src/engine.rs §7.2) |

Which lines the pin drives is a board-table entry, and the routing is
§2's: no decode, no arbiter, no occupancy. The CPU ignoring its own
reset input during the pulse is the spec's rule (crates/top-m68000/src/engine.rs §7.2) and
stays in the core, as the "not yet" of ADR-0004 §2.3 (§5 here). Because
the core is the one that calls `abandon`, nothing is revoked while the
rule holds, and the continuation that owes the release survives the
pulse. An external reset that is still asserted when the pulse ends is
accepted at the core's first stop point after it. One accepted before
the first `Pin`'s effect cancels that `Pin` (ADR-0002 §4.3, §5 here).

**(c) The acknowledge cycle's length is the composition's, and so is the
E clock.**

*Failing scenario.* The length of an autovectored acknowledge depends on
the E-clock phase at the cycle (crates/top-m68000/src/engine.rs §3.1 item 4). The composition
computes the cycle's `end` at grant, inside `Bus::cycle`, which the core
is calling: it cannot ask the core for the phase. prior discussion keeps the
origin in the core and offers `e_phase_at`. A copy read between runs is
stale if the origin can move during a run.

**ADR-0004 §2.4 — replace the last bullet:**

> - A divider of the CPU's own clock that software can observe (the
>   68000's E clock) is a closed form of the edge count and an origin. The
>   origin is in the composition's master record for that CPU, because the
>   composition is its only reader: it sets the length of a `/VPA` cycle.
>   There is one origin per 68000, the main and the sub CPU each have
>   their own, and it is machine state, serialised with that record and
>   set at power-on from the board table. Whether a reset moves it is
>   `unknown` (crates/top-m68000/src/state.rs §1.2 item 3, U-0059). The core holds no
>   E-clock state.

**ADR-0004 §3 — in the state table, replace the `time` row's fields
with** "`now`".

**ADR-0004 §3.1 — replace the row "commit, `Iack` kind | ok":**

> | commit, `Iack` kind | ok | the vector number is the cycle's data and the cycle's length is its `end`. The composition supplies both: the device's vector on `/DTACK`; or 24 + level, with the E-synchronised length, where `/VPA` is wired. The length is 9–18 or 10–19 clocks, which is the spec's open question (crates/top-m68000/src/engine.rs §6.2.3) |

**Code.** `crates/top-m68000` (prior discussion): no `rmw_writeback` in `Config`
(already so); remove `reset_asserted`, `e_phase_at` and the `e_origin`
scalar with its check in `validate`; the `RESET` micro-program issues two
`Pin` cycles (`microprogram.json`, `actions.txt`, the engine's request
builder). `tools/tablegen`: `Pin` in the 68000 micro-op alphabet, with
its clocks counted in the instruction's total.
`crates/top-vectors/src/test_bus.rs`: accept a `Pin` cycle, log it in a
pin log of its own, touch no memory and leave `free_at` alone. The
68000 oracle lists `RESET` as one idle run of 128 clocks before its
read, so the comparison projects the two `Pin` cycles into that run and
does not pass them to the row comparison as bus cycles.

---

## 8. Lines and the tie policy (C3, C4)

**Decision.** Both accepted as merged. C4 is provisional until E2.1
builds the first composition.

*Failing scenarios (R1a, findings 8 to 10).* (a) `Stages(0)` and a chain
deeper than the record's tap array never change the received level, with
no diagnostic: a line configured with depth 0 is stuck at its power-on
level. (b) §3.1 makes "the next stage transition in X's receiving
records" a frontier term and §3.5 a source in the loop, and the record
had no way to be asked for it. (c) A sample addressed by a `Time` of
another domain was compared as raw edges under a clocked filter.

**ADR-0002 §6 — replace the `Receiving` declaration:**

```rust
pub struct Receiving<const N: usize> {
    pub level: u8, pub prev: u8, pub changed_at: Time,   // source side
    pub taps: [u8; N], pub tap_edge: u64,                // filter; N is chosen per record by the composition
    pub seen: u8, pub seen_at: u64,
    pub was: u8,  pub was_at: u64,
    pub edge_id: u64,
}
```

**ADR-0002 §6 — add:**

> - A filter needs taps: none for `Direct`, d for `Stages(d)`, one for
>   `EqualSamples`. **`Stages(0)` is not a filter**: no delay is `Direct`.
>   A composition checks every line of its table against its record's
>   tap count when it is built and refuses one the record cannot run.
> - A record answers what its next stage transition is, as an edge of its
>   receiver's clock, or that it has settled.
> - A sample is addressed by an edge of the receiver's own clock.

**ADR-0002 §8 — add after the declaration of `TiePolicy`:**

> The struct is the composition's, with arrays sized by its own counts.
> `top-bus` sees it through a borrowed view with the same fields as
> slices, which is what `Arbiter::wins` takes. Whether the ids become
> newtypes is E2.1's decision; they are aliases today. Provisional.

**Code.** None: `crates/top-bus/src/line.rs` and `lib.rs` are as decided.

---

## 9. The state crate (C5, C6, P3)

**Decision.** C5 accepted: the signatures of ADR-0003 are the merged
ones. C6 accepted with the `Default` rule restated by what it protects.
P3 accepted.

*Failing scenarios.* (C5) ADR-0003 §4 shows `Synced::new(sys, instance)`.
Identity (fingerprint, behaviour epoch, table and continuation digests,
host-event capacity) then has no way in, and a positional buffer cannot
be refused for a foreign machine. `save` returning nothing cannot report
a slot of another identity. (C6) `MemBlock::get(i) -> u8` and writes
returning `()` leave an out-of-range access two choices, a panic or
silence, and ADR-0003 §12 allows neither a panic path from state code nor
a lost write. (C6, the rule) `Option<T>` decodes into a value that must
exist first, so a `Pod` used inside an `Option` needs a default, and
§2.4 says no `Pod` has one. (P3) A load in the middle of a note restores
every chip and not the mixer's filter history: the stream after the load
differs from the uninterrupted one for the length of the filter, and
gate A of ADR-0005 fails. (C6, the lint; R-ADR7) Revision 2 planned a
lint on the type named as `type Scalars`. A Z80's scalars hold its
register file as a nested struct. Give that struct `#[derive(Default)]`
and write `regs: Registers::default()` in `power_on`: the scalars have no
`Default`, the lint passes, and every register powers on as zero with no
citation and no draw from the fill.

**ADR-0003 §2.2 — replace the first sentence and the trait block:**

> A `Pod` struct is `Copy` and its codec is generated: by the
> `pod_struct!` and `pod_enum!` macros of `top-state` today, by the derive
> when the File form arrives (E2.11). A field left out of the macro does
> not compile. Hand-written implementations exist only inside `top-state`
> and `top-time` (integers, `bool`, arrays, `Option`, `Time`, `Epoch`,
> `Ratio`) and in test crates.

```rust
pub trait Pod: Copy + 'static {
    const WIRE_LEN: usize;                  // positional length, fixed (§5.1)
    fn put<W: Put>(&self, w: &mut W);       // every field, id order, big-endian
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError>;  // tags, discriminants, ranges
    fn describe<W: Put>(w: &mut W);         // the layout descriptor: ids, wire types, ranges; feeds the schema digest
}
pub trait Stateful {
    type Scalars: Pod;
    type Config;
    const CHUNK: ChunkId;
    const VERSION: u16;
    fn config(&self) -> &Self::Config;
    fn save_scalars(&self, out: &mut Self::Scalars);
    fn load_scalars(&mut self, src: &Self::Scalars);   // infallible; also drops derived data (§8)
    fn validate(s: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError>;
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F);       // fixed order: path, then key
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F);
    fn describe_instances<W: Put>(w: &mut W);          // default: one instance at the root path
    fn scalar_instances<F: FnMut([u8; 4], ChunkId, u64)>(s: &Self::Scalars, f: F);
}
```

> `Pod::FIELDS`, `#[retired(..)]` and `#[index(TABLE)]` come with the File
> form. Until then a table index is declared as a range with a generated
> constant (`=> 0..LEN`), and decode checks it.

**ADR-0003 §2.3 — in the `MemBlock` block, replace `get` and the return
type of every write:**

```rust
    pub fn get(&self, i: usize) -> Option<u8>;
    #[must_use] pub fn set(&mut self, i: usize, v: u8) -> bool;   // and set16, set16w, set_lane, write, fill
```

**ADR-0003 §2.3 — replace the bullet "Ranges are checked."**:

> - Ranges are checked. An out-of-range read returns `None`. An
>   out-of-range write is refused whole: it returns `false`, writes
>   nothing and stamps nothing. A chip passes a masked index or a range
>   inside the block and splits a transfer that wraps into two calls, so
>   a refusal is a core bug and not guest-reachable; the caller must look
>   at the result. The state crate has no panic path.

**ADR-0003 §2.4 — replace the section:**

> A struct that is a chip's or a composition's `Stateful::Scalars`, and
> every register struct nested in one, has no `Default`. It is built only
> by a struct literal inside the chip's `power_on(cfg, fill)`, so the
> compiler makes the author give every field a value: a reset value from
> the spec, with its citation there, or a draw from the power-on fill
> (§9). A slot and a decode scratch are therefore built from a seed value
> of the scalars.
>
> The value types of the contract crates (`Time`, `CycleReq`,
> `Transaction`, `Receiving`, `Received`, `AsyncIn`, `Sampled`) may
> derive `Default` where the all-zero value is their defined idle value.
> Nothing powers a chip on through them.
>
> **Which types the rule binds**, so that a lint can decide it. In a
> core-layer crate:
>
> 1. every type named as `type Scalars` in an `impl Stateful`;
> 2. every struct or enum declared in a chip or composition crate that
>    is the type of a field of a bound type, directly or as the element
>    of an array or a tuple. This is applied again to the types it
>    finds, so a register file nested three deep is bound.
>
> A bound type has neither `#[derive(Default)]` nor an `impl Default`,
> and a `power_on` literal has no `..` base. Three positions are not
> bound, because each has an empty value that is not a power-on value:
> a type declared in `top-time`, `top-state` or `top-bus` (the contract
> leaves, identified by the crate that declares them and not by a list
> of names); a type that appears only inside an `Option` (the seed that
> `Option` decodes into, absent at power-on); and a type that appears
> only as an argument of a contract type, as a core's `Inputs` does in
> `Sampled<Inputs>` (what a sample read, with nothing sampled). A type
> alias is resolved first. A field type the lint cannot resolve to a
> declaration in the workspace fails it.

*Amendment (2026-12-22, #248).* The rule protects against a power-on value
that nobody wrote down. A written `impl Default` states every field, and
an enum's `#[default]` attribute names its variant, so both are allowed on
a bound type. `#[derive(Default)]` on a bound struct stays refused.
Families added since carry 143 such derives. `DERIVED_POWER_ON` in
`tools/arch_lint.py` lists them, #1919 tracks them, and the lint fails on
an entry that no longer matches, so the list only shrinks. The lint binds
the types a macro invocation supplies to a state struct, and resolves a
name from the module that uses it.

**ADR-0003 §3 — add a row to the table:**

> | the mixer's filter and rate-conversion history, and the phase of the output sample grid | the mixer's scalars (`top-audio`) | ADR-0005 §4 |

**ADR-0003 §3.1 — in the identity row, add** "the board audio profile"
**to the examples.** "Frame boundary", in this ADR's status block and in
§10, is the frame cut of ADR-0005 §2.

**ADR-0003 §4 and §5 — replace the signature blocks' lines with the
merged ones:**

```rust
impl<S: Stateful> Synced<S> {
    pub fn new(sys: S, instance: NonZeroU64, identity: &MachineIdentity<'_>) -> Result<Self, StateError>;
}
pub struct MachineIdentity<'a> { pub fingerprint: [u8; 16], pub behaviour_epoch: u32, pub tables: u64,
                                 pub continuations: &'a [u64], pub host_event_capacity: u16 }
pub struct Scratch<S: Stateful>(/* one S::Scalars */);          // Scratch::new(seed)
impl<S: Stateful> Slot<S> { pub fn new(m: &Synced<S>, seed: S::Scalars) -> Self; }

pub fn save<S: Stateful>(m: &mut Synced<S>, slot: &mut Slot<S>) -> Result<(), StateError>;
pub fn hash<S: Stateful>(m: &mut Synced<S>, h: &mut HashCache, scratch: &mut Scratch<S>) -> Result<StateHash, StateError>;
pub fn delta<S: Stateful>(m: &mut Synced<S>, cur: &Cursor, out: &mut impl DeltaSink<S>, scratch: &mut Scratch<S>) -> Pending;
pub fn hash_slot<S: Stateful>(slot: &Slot<S>) -> Option<HashTree>;
pub fn encode<S: Stateful>(m: &Synced<S>, form: Form, out: &mut [u8], scratch: &mut Scratch<S>) -> Result<(), StateError>;
```

> `encode` writes into a slice of at least `size_bound` bytes and
> zero-fills past `total_len`. `encode`, `hash`, `delta` and
> `HashCache::new` take the scratch because scalars are never returned by
> value (§2.2).

**Code.** None in the crates for C5, C6 and P3: they are as decided, and
the mixer does not exist yet. On main the Z80's `Registers` has no
`Default`; its `Z80Inputs` and `ResultLatch` have one and sit in the two
unbound positions (`Sampled<Z80Inputs>`, `Option<ResultLatch>`).
`tools/arch_lint.py`: the rule above. `tools/tests/`: fixtures that must
fail (a derive on a scalars type; an explicit `impl Default` on one; a
derive on a nested register struct; an explicit impl on one; a register
struct reached through an array; a `..` base in `power_on`) and fixtures
that must pass (a contract leaf with `Default`; a latch under `Option`;
an `Inputs` struct under `Sampled`).

---

## 10. Observation and the rig (C7, P1)

**Decision.** Both accepted.

*Failing scenarios.* (C7) A 68000 address error starts no cycle, so a rig
that compares every transaction never sees the access the oracle lists:
R1a found phantom cycle kinds (`ReadAddressError`) invented for it, which
every decoder would then have had to match for ever. `run_vector<M:
Master + Stateful>` cannot build a core from a vector or read its
registers back. `Flow` with a fixed reason type forces every observer to
share one. (P1) ADR-0005 §7.3 puts the layer recorder on the VDP's pixel
routine. ADR-0004 §8 allows type parameters for three things and §9 lists
no device path, so the hook as ADR-0005 describes it is a fourth kind of
parameter that ADR-0004 forbids. (C7, the bound; R-ADR7) Revision 2
wrote `VectorMaster` without the merged `where Self::Config: Clone`. The
every-stop-point plan saves the rig and restores it into a fresh pair,
and `Rig::new` copies each part's configuration so that `validate` can
check a decoded state against it. Without the bound that copy does not
compile, or the rig drops the check.

**ADR-0004 §9 — replace the code block:**

```rust
// top-bus
pub trait Bus {
    const OBSERVED: bool = false;
    fn probe(&mut self, _ev: &ProbeEvent) {}
    // … cycle, finish, abandon, until, charge
}
pub enum InputKind { Interrupt, Reset, Dormant, Halted, Wake, CostChange }
pub enum ProbeEvent {
    Insn    { master: MasterId, pc: u32, at: u64 },             // before the first phase of an instruction
    InsnEnd { master: MasterId, at: u64 },                      // §7.1 of ADR-0007
    Before  { master: MasterId, addr: u32, kind: CycleKind, at: u64 },             // before a request is first issued
    After   { master: MasterId, addr: u32, data: u32, kind: CycleKind, at: u64 },  // an effect has been applied
    AddressError { attempted: CycleReq, clocks: u16 },          // a 68000 access that starts no cycle (§3.1)
    Accept  { master: MasterId, kind: InputKind, at: u64 },
}
pub enum Flow<R> { Continue, Stop(R) }
pub trait Observer {
    type Reason;
    const ENABLED: bool;
    fn event(&mut self, m: MasterId, ev: &Event);               // ADR-0002 §7 streams
    fn apply(&mut self, r: ResourceId, ev: &Apply);
    fn probe(&mut self, ev: &ProbeEvent, resumed: bool) -> Flow<Self::Reason>;
}
```

> `AddressError` carries the request the core would have issued and the
> clocks it charges for the faulted access. It is the only place that
> access is visible. `Halted` is a 68000 after a double fault and a Z80
> that has executed HALT.

**ADR-0004 §8 — add to the bullet "Type parameters are for three
things":**

> The execution policy also reaches a device's render and mix calls, as a
> sink parameter with `const ENABLED: bool` (`LayerSink` and the stem
> sink of ADR-0005 §7.3, in `top-bus::av`). That is the `Exec` parameter
> at one more call, not a fourth kind. `Play` passes a unit type.

**ADR-0004 §9 — in "Zero cost when disabled", after the composition's
guard add** "and in a device `if T::ENABLED { .. }`"; **in "What sits on
observation" add** "the layer tap and the audio stems (ADR-0005 §7)".

**ADR-0004 §11 — replace the last two lines of the code block:**

```rust
pub struct RigInputs { pub lines: [Received; INPUT_LINES], pub reset: AsyncIn }   // the rig's; one type for every adapter
pub trait VectorMaster: Master + Stateful
where Self::Config: Clone {                                       // the rig keeps a copy to validate a restore against
    fn from_vector(v: &Vector) -> Result<(Self, Self::Scalars), &'static str>;
    fn vector_inputs(&self, lines: &RigInputs) -> Self::Inputs;   // sampled lines and the reset `AsyncIn`
    fn registers(&self) -> Registers;
}
pub fn run_vector<M: VectorMaster>(v: &Vector, plan: SplitPlan) -> Verdict;
```

> The adapter is what builds a core from a vector and reads its registers
> back. The CPU stays generic over `Bus`. The row kinds of each corpus
> (`RowKind`) are in `top-vectors`.

**Code.** None for C7 beyond §5 and §7.1. For P1 nothing exists yet;
`tools/arch_lint.py` already accepts a guard that names `ENABLED`, and
gains the sink calls among its hook sites when `top-bus::av` lands.

---

## 11. Presentation (P2, P4, P5)

**P2: accepted.** *Failing scenario.* ADR-0006 §1.2 says `run_frame` and
never what a frame is; R-ADR5 finding 1 shows a session that waits for
the raster returning at 30 Hz or never. ADR-0006 §1.6 lists what the
mode's switch disables and omits pause, so pausing and resuming every
frame is a frame advance. *Failing scenario for an unqualified ban*
(R-ADR7, P2). Revision 2 had the switch refuse "every probe attach (so
`Inspect`)". ADR-0005 §10.2 item 3 lets a `Verify` claim run `Inspect`
with trace-only observers. Read literally, revision 2 withdrew what
ADR-0005 grants, in an ADR that does not amend ADR-0005.

**ADR-0006 §1.2 — add to the bullets after the code block:**

> - A frame of `run_frame` is the field interval of ADR-0005 §2: one
>   ordinary run to the frame cut predicted at the previous one.
>   `FrameRef` is the struct of ADR-0005 §3.3.

**ADR-0006 §1.6, "Per host" — replace the first bullet:**

> - **Our frontend, our core.** The gate above, with one switch (ADR-0005
>   §10) that in one place refuses state loading, rewind, cheats, the
>   debugger and every attach from outside the session (a debugger, a
>   script, MCP, any subscriber added after the claim was entered), MCP
>   writes, state-altering enhancements and informed presentation, and
>   rate-limits pause for pace-bound claims. `Inspect` is not
>   instantiated inside a claim, with the one exception of ADR-0005
>   §10.2 item 3: a `Verify` claim may run `Inspect` with the trace-only
>   observers the session itself instantiates when the claim is entered.
>   That is sealed instrumentation and not an attach: nothing it does
>   reaches the machine and its input is the sealed log. A registered
>   hack at its registry default is configuration; a toggle away from
>   the default is machine-altering and refused.

**P4: rejected.** No fourth foundation crate. The types a chip needs for
output (`LayerSink`, the pixel code, spans) stay in `top-bus::av`.

*The scenario it was to prevent does not occur.* The worry is that
`top-enhance` must depend on `top-bus` to name those types, and ADR-0001
item 5 says it "cannot name a mutable system". Systems are in `top-core`,
which `top-enhance` still cannot reach; `top-bus` holds contracts and no
machine. *What accepting would cost:* ADR-0001 item 5 and `arch_lint`
pin the chip crates to three foundation crates; a fourth changes that
rule and every chip manifest for a module boundary. Reopen if a crate
above the core layer needs the output types and must not see the bus
contracts.

**P5: deferred, no text changes.** The v1 compositor runs on the CPU and
yields an ordinary software frame (ADR-0005 §8.3), so `GfxBackend` gains
nothing now. ADR-0006 §3.1 already holds the way in ("one call that draws
with a named built-in pipeline"). *What accepting now would cost:* an
off-screen target is new surface in six backends and in the conformance
suite of ADR-0006 §3.7 with no caller. The ADR that schedules a GPU
compositor makes the amendment.

**Code.** None.

---

## 12. Sealing what an action does (D1, D2)

### 12.1 The behaviour digest (D1)

**Decision.** ADR-0003 §6.2 is modified. The arm digest stays. A second
digest, one per CPU, covers every hand-written source file of the chip
crate and every generated item that no form digest covers. Both are
checked against the lock of a **trusted base** and not only against the
lock in the tree under test. The CPU's `behaviour_rev` is part of every
continuation key, the SH-2's included.

*Failing scenario (R2b finding 1; the 68000 has the same shape).* A Z80
arm is `Act::… => Self(Op::Push, Phase::StackHigh)`, and a 68000 arm is a
call such as `self.arithmetic(entry, uop.kind, Op::Add, …)`. What `PUSH`
writes is in `execution.rs`; what `arithmetic` latches is in
`execute/data.rs`; what the engine does with a stored route at commit is
in `engine.rs`. Change which byte `PUSH` writes first. No arm changes, so
`actions.lock` is unchanged and CI is silent. A file saved between the
two writes of a `PUSH` loads on the new core as an exact continuation and
finishes the instruction with the bytes in the wrong order. That is the
case §6.2 exists to stop.

*Failing scenario for a lock checked against itself* (R-ADR7, D1). CI
runs the generator with the checked-in `actions.lock` as "previous" and
then requires a clean diff. A patch edits the helper and also writes the
new digest into `actions.lock`. The generator finds previous equal to
current, the diff is clean, the revision did not move and no reason was
given. The check forced no decision: the patch that changes the
behaviour also supplies the reference it is compared with.

*Failing scenario for the SH-2 key* (R-ADR7, D1). §6.2 has an SH-2 file
store `class_id, rev, step`. A helper shared by two classes changes; the
behaviour digest changes and the author bumps `behaviour_rev`. An old
file's key is still `class_id, rev, step`, all three unchanged, and it
loads as exact.

**ADR-0003 §6.2 — replace the bullet "Actions are hand-written Rust …"
with:**

> - **Actions are hand-written Rust, and a tool cannot hash what code
>   means.** So each action has a `rev` in the description, and each CPU
>   has one `behaviour_rev`. The generator records two things in a
>   checked-in `actions.lock`:
>   1. per action, a digest of its source arm;
>   2. per CPU, one **behaviour digest** over:
>      - every file under the chip crate's `src/` that the generator
>        does not itself emit, in ascending order of its path relative
>        to the crate, `/`-separated. Each file enters as the length of
>        its path, the path, the length of its content and the content,
>        with `CR LF` replaced by `LF` before the length is taken. The
>        generator finds the files itself, and the only ones it leaves
>        out are those in its own list of outputs: no pattern, no
>        marker in a file and no list in the crate can exclude one;
>
>        *Amendment, 2026-12-24, accepted by the architecture guardian
>        under the owner's delegation.* A crate may hold two processors
>        that share an engine, each with a section of its own in the
>        locks. A section may leave out a directory under `src/` that
>        only the other section's processor compiles, if that other
>        section hashes the whole tree. The generator names the
>        directory, as it names its outputs; nothing in the crate can.
>        Outside the directory, only the crate root may name it, to
>        declare and re-export it. An edit to the shared code then
>        changes both digests, an edit inside the directory changes the
>        digest of the processor it can reach, and no file is in
>        neither. First use: `src/scc68070/` of `top-m68000`, left out
>        by the `m68000` section and hashed by the `scc68070` one. The
>        generator and `tools/arch_lint.py` read the directory from
>        `tools/tablegen/left-out.txt`, and the lint refuses a file
>        outside it, other than the crate root, that names it or a
>        name the root re-exports from it;
>      - every generated item that a mid-instruction state can reach
>        and that no form's continuation digest covers (a decode map, a
>        fault map, a shared edge list, the out-of-band entries). The
>        generator assigns each item it emits to a form digest or to
>        this one and refuses to emit an item assigned to neither.
> - **The lock is checked twice.**
>   1. *Against the tree*: regenerating leaves `actions.lock` and
>      `continuations.lock` unchanged.
>   2. *Against the trusted base*: the lock of the commit the change is
>      to be merged onto (for a pull request, its merge base with the
>      target branch; for a push, the commit before it), read from that
>      commit and not from the tree. For every action row of the base,
>      the head has the same digest, or a higher `rev`, or a
>      `same-continuation` entry that names the head's digest and gives
>      a reason. The same holds for the behaviour row with
>      `behaviour_rev`. No `rev` and no `behaviour_rev` is lower than
>      the base's. Rows marked released are compared the same way until
>      a major-version boundary (§6.3).
>
>   When check 2 fails, the author bumps the revision or records
>   `same-continuation` for the new digest with a reason. The check
>   forces the decision; it does not make it. It is as trusted as the
>   workflow that runs it, so a change to that workflow or to the
>   comparison is reviewed as a change to this rule.
> - **The continuation digest of every form of a CPU includes its
>   `behaviour_rev`**, with the action revisions. A bump therefore makes
>   every continuation of that CPU a new one.

**ADR-0003 §6.2 — replace the SH-2 bullet's last two sentences with:**

> Each of its instruction classes that can stop inside itself (ADR-0004
> §6) has a class id and a `rev` declared next to its handler, under the
> same `actions.lock` checks, and the behaviour digest covers the SH-2
> crate in the same way. The file stores `class_id, rev, behaviour_rev,
> step`, and a load compares all of the first three: a file whose
> `behaviour_rev` differs is not an exact continuation and takes the
> migration, legacy or refusal row of the table below.

**ADR-0003 §13, test 11 — add:** "an edit outside every arm, in a helper
or in the engine, fails `actions.lock` too; so does the same edit shipped
with a lock that already holds its digest."

*Why the whole crate and not a list.* A list is what a new file is left
out of. The engine and the state file belong in it as much as the
helpers: the engine's commit gives a stored route its meaning.

*Why the generated remainder.* The generated tables are left out of the
file digest because the form digests cover them. That is true of the
micro-ops of a form, and it has to be shown of everything else the
generator emits: decode maps, per-node fault edges, shared edge lists.
prior discussion's generator does put a node's fault edge in its digest. The rule
does not rest on an audit of each table: an item in neither digest is
refused by the generator, so none can change under a saved state unseen.

*Why not per action.* The arms of one CPU share their helpers, so a
digest "of everything an action can reach" needs a call graph the
generator would have to parse out of Rust. Moving the bodies into the
arms (R2b's option b) would mean 1,123 arms for the 68000 that either
repeat the shared arithmetic or call it, which is the same gap again.

*Cost.* Every edit to a chip crate's hand-written source needs one line
of decision. Before 1.0 a bump costs nothing: a changed continuation is
refused (§6.3). From 1.0 a bump obliges a migration or a legacy sequence
for every released form of that CPU, so `same-continuation` with a reason
a reviewer can check is the normal answer for a change that does not move
a mid-instruction state. A finer attribution may replace the per-CPU
digest later as a tool change, provided it never passes an edit this rule
would have caught.

**Code.** `tools/tablegen/src/locks.rs` and `tools/tablegen/src/z80/`:
the behaviour digest for both CPUs, its row in `actions.lock`,
`behaviour_rev` and its `same-continuation` form in each CPU's action
list, and a second "previous" input for the trusted lock;
`tools/tablegen/src/validate.rs`, `graph.rs` and the Z80 counterparts:
the revision in every continuation digest, and the assignment of every
emitted item to a digest; `tools/tablegen/src/tests.rs`: the refusals of
§13 test 11. `.github/workflows/ci.yml`: fetch the base and run check
2. `actions.lock` and `continuations.lock` regenerate. Due before the
first File-form state is written; nothing writes continuations to files
today. The SH-2 key is implemented with the SH-2 core.

The File format uses stable ids for stored micro-op conditions. The
68000 and Z80 generator reads those ids from the CPU description. Adding a
condition leaves previously assigned ids in place. A change to the meaning
of an existing condition still takes the revision decision above. A CPU
with no selected form has no continuation key to migrate. See
[State File format §4.1](../specs/STATE-FILE-FORMAT.md#41-a-cpus-chunk).

### 12.2 Selectors (D2)

**Decision.** ADR-0004 §5.3 is modified: its rule covers every dispatch
that selects behaviour for an action, and it says what such a dispatch
is, so that a lint can find one. Revision 5 adds the two shapes the
second re-check found outside that definition, a comparison and a
`match` that names no variant, and says which part of the guarantee is
the compiler's, which is the lint's, and what neither gives.

*Failing scenario (R2b finding 2).* The `Act` match has no wildcard and
maps each action to an `(Op, Phase)` pair. The behaviour is then chosen
by `match phase { … => match op { …, _ => {} } }`. A new operation whose
pair meets an existing phase arm falls into `_ => {}` and does nothing,
which is what §5.3 says cannot happen. The 68000's helpers do the same
on the micro-op kind.

*Failing scenario for a list of enums* (R-ADR7, D2). Revision 2 extended
the wildcard rule to "the enums a chip crate declares as action-derived".
prior discussion's arms pass a step number as a literal, as in `Act::ChkStep2… =>
self.chk(entry, 2)` and `self.branch(entry.size, uop.kind, false, 1)`,
and the helper chooses its behaviour from that number and from
`uop.kind`. No enum mapped from `Act` is involved and nothing is
declared, so the lint has nothing to check, and a new step falls into
whatever the helper does by default. A ban on every integer catch-all is no
answer: an integer has no closed set of cases to name, and a match on an
operand's register number is a legitimate one.

*Failing scenarios for a dispatch found by its patterns* (R-ADR7b,
finding 4). Revision 4 finds a dispatch by "a pattern that names a
variant of a selector". (a) *A comparison has no pattern.* The merged
Z80 has `Phase::Data => { self.st.addr = if op == Op::LoadByte {
self.byte_load_address() } else { self.indirect_hl() } }`. `Op` is a
selector, written with its own name, with no glob and no alias, so
rules 1 to 5 of revision 4 are all met. A new operation whose pair
meets `Phase::Data` takes `indirect_hl()` and nothing fails. The
reviewer's `if phase == Phase::Read { read() } else { write() }` is the
same shape: a new `Idle` writes. With no variant named at all, as in
`if phase == expected`, no text can tell that a selector is involved.
(b) *A `match` that names no variant.* `match step { s =>
self.default_step(s) }` and `match kind { k if writes(k) => …, k => …
}` are dispatches by revision 4's own rule, since they bind "the rest"
to a name, and its discovery criterion never reaches them, because no
arm names a variant.

**ADR-0004 §5.3 — replace the bullet "Actions are hand-written Rust …"
with:**

> - **Actions are hand-written Rust**: one `match` over a dense
>   `#[repr(u16)]` enum that the generator emits. A **selector** is a
>   value that chooses which behaviour runs for an action. There are
>   three kinds: the `Act` value; every enum the generator emits (the
>   micro-op kind, the commit stage, a target); and every enum a chip
>   crate marks `// tablegen: selector` (an operation, a phase, a route,
>   the step of a multi-step action).
>   1. **A selector is an enum.** No integer chooses behaviour. An arm
>      of the `Act` match passes no numeric literal and no numeric
>      constant: a step is a variant of a selector the crate declares. A
>      raw value read from a table or from state becomes a selector
>      once, through a conversion the generator emits with every variant
>      named; its failure is a table fault, and a test over the tables
>      shows it cannot occur.
>   2. **Every enum named in an arm of the `Act` match is classified.**
>      It is a selector, or it is marked `// tablegen: data` (a register
>      name, a size, a flag set). An enum with neither mark fails the
>      lint, so a new selector cannot arrive unnoticed.
>   3. **A dispatch on a selector names every variant.** The lint finds
>      a dispatch in three ways, none of which needs the type of an
>      expression (the second and the third are revision 5's):
>      - *By pattern.* Any `match`, `matches!`, `if let`, `while let` or
>        `let … else` in the chip crate with a pattern that names a
>        variant of a selector. It has no `_` arm, no arm that binds
>        the rest to a name, and no `else` that stands for the rest. A
>        case that is meant to do nothing is an arm that names it. A
>        predicate over a selector is a `match` that returns `true` or
>        `false` for each variant.
>      - *By comparison.* Any `==`, `!=`, `<`, `<=`, `>` or `>=`, any
>        `eq`, `ne`, `cmp`, `partial_cmp` or `contains` call, with an
>        operand that names a variant of a selector; and any use of
>        `mem::discriminant`. It is refused outright, because a
>        comparison has no exhaustive form. It is written as a dispatch
>        by pattern.
>      - *By shape.* A `match` in which no arm has a pattern that can
>        fail: every arm is a binding or `_`, guarded or not. It is
>        refused outright, whatever it matches. It names no variant, so
>        the first way cannot see it, and it is never needed: it is a
>        `let`, or an `if` chain whose conditions fall under these
>        rules.
>   4. **One selector per dispatch.** A pair of selectors is dispatched
>      by nesting, each level under rule 3, and not by a tuple pattern.
>   5. **A selector is written with its own name.** A glob import of
>      its variants, a renaming import and a type alias of a selector
>      are refused. That is what lets the lint recognise a dispatch by
>      its patterns.
>
>      *Amendment, 2026-12-24, accepted by the architecture guardian
>      under the owner's delegation.* An implementation of a trait may
>      bind an associated type to a selector, in the crate that defines
>      the selector and under the selector's own name
>      (`impl Tables for Chip { type Act = Act; }`): an engine generic
>      over a processor profile has to name the profile's selector type.
>      A free alias, an alias in an inherent `impl` or inside a
>      function, an associated type with another name, and a selector of
>      another crate stay refused, because each would let a dispatch be
>      written without the name the lint looks for. For the same reason
>      a variant is never reached through a type: `P::Act::V`,
>      `Self::Act::V`, `<P::Act>::V` and `<<T as Tables>::Act>::V` are
>      refused, in patterns and in expressions. A dispatch over a
>      profile's selector is therefore written in that profile, on the
>      concrete enum.
>   6. **A selector cannot be compared** (revision 5). A selector
>      implements none of `PartialEq`, `Eq`, `PartialOrd`, `Ord` and
>      `Hash`. The generator emits none of them for its enums, and the
>      lint refuses the derive, or an `impl`, on a marked one. This is
>      what covers the comparisons no text can find. The compiler knows
>      the type of every expression, and without those traits `a == b`
>      on two selector values, a comparison through `Option`, a slice's
>      `contains`, a map key and a constant used as a pattern do not
>      compile. A type that holds a selector cannot derive them either,
>      so state holds a selector as a raw value (rule 1). The generator
>      emits the way back, `raw()`, beside the conversion of rule 1; a
>      marked selector that must be stored has both as matches that
>      name every variant. A raw value is stored, used as an index, or
>      compared with another `raw()` as the key of a lookup. It is
>      never compared with a literal or a constant and never matched,
>      and a selector is not cast with `as`.
>
>   **Who enforces what** (revision 5). The rules bind what a non-test
>   build of the chip crate compiles, outside the files the generator
>   emits. `#[cfg(test)]` items and `tests/` are outside them.
>   - *The compiler*: the `Act` match is exhaustive, and by rule 6 no
>     selector-typed expression is compared, whatever its shape.
>   - *The lint*: rules 1 to 5, rule 3 in its three ways, and the
>     declarations of rule 6, on the text of the crate. It does not
>     know the type of an expression and does not claim to.
>
>   Together: a missing action does not compile, and a new action,
>   variant or step cannot fall into a default in any `match`,
>   `matches!`, `if let`, `while let`, `let … else` or comparison.
>   **Three things are outside the guarantee.** They are forbidden by
>   these rules and left to review and to the vectors:
>   - an integer made from a selector (by `as`, or by `raw()`), held in
>     a variable and compared later. The lint refuses the cast where
>     its operand names a variant, or a field or parameter declared
>     with a selector type, and refuses `raw()` beside a literal or as
>     a scrutinee. It does not follow a value through a `let`;
>   - a selection made from a selector's `Debug` text or from its
>     encoded bytes;
>   - code that should have consulted a selector and did not. No lint
>     sees a dispatch that is absent.
>
>   A `match` on operand data (an opcode field, a register number, a
>   value marked `data`) is not a dispatch and keeps its catch-all. A
>   comparison of operand data is not one either: `reg == 7`, and
>   `size == Size::Byte` where `Size` is marked `data` or is declared
>   outside the chip crate, stay legal.

*Amendment (2026-12-22, #248).* Rules 1 and 2 bind the arms of a match on
the generated `Act`. A chip without generated selectors, such as
`top-sm83`, has no `Act` match. Only the catch-all rule applies to its
hand-written `match action`.

**Code.** `crates/top-z80/src/execution.rs` and the helpers of
`crates/top-m68000/src/execute/` (prior discussion): name the no-op cases; step
numbers become step enums. `tools/tablegen`: emit the conversions of
rule 1. `tools/arch_lint.py`: rules 1 to 5, with fixtures in
`tools/tests/` for each refusal (a `_` arm, a binding catch-all, a
nested dispatch, a tuple pattern, a glob import, an alias, an unmarked
enum in an arm, a numeric literal in an arm, a variant added to a
selector without its arm) and for the two things that stay legal (a
catch-all over operand data, a catch-all over a `data` enum). Tracked in
reference 129.

*Revision 5, landing with L5.* Both chip crates: every comparison of a
selector becomes a dispatch by pattern or a predicate (main has about
seventy `==` or `!=` against a named variant of `Op`, `Kind`, `Cond` or
`Target`, besides the `matches!` calls revision 4 already covers); the
comparison traits come off every marked selector; selectors held in
state become raw values. `tools/tablegen`: no
comparison trait on an emitted enum, and `raw()` beside each
conversion. `tools/arch_lint.py`: rule 3's findings by comparison and
by shape, the declarations of rule 6, and the scope (no `#[cfg(test)]`
item, no `tests/`, no generated file). Fixtures in `tools/tests/`, in
addition to revision 4's. Refused: `if phase == Phase::Read { … } else {
… }`; the same with `!=`; `[Phase::Read].contains(&phase)`;
`mem::discriminant`; a selector that derives `PartialEq`; an `impl
PartialEq` for one; `match step { s => … }`; a `match` whose arms are
all guarded bindings; `Phase::Read as u8`; `uop.kind as usize` where
`kind` is declared with a selector type; `kind.raw() == 3`; `match
kind.raw() { … }`. Legal: `reg == 7`; `size == Size::Byte` for a `data`
enum; `a.raw() == b.raw()`; `assert!(matches!(kind, Kind::Read))` inside
`#[cfg(test)]`. That `a == b` on two selector values does not compile
is the compiler's part and needs no fixture: the fixture is the
selector that derives the trait.

---

## 13. Tests this adds

To ADR-0004 §13 unless noted. Each runs in all three split plans. The
two-master cases need a test composition with two masters on one bus;
the merged rig has one. L2b introduces the two-master fixture; L3 extends it for reset.

1. **Edge order.** A data-timed fetch that is `Granted`, with `finish`
   `Pending` three times, then the result, then the sample: one result,
   one charge of the extension, one sample at the moved edge. The same
   with a one-call `Done`. A sample and an effect on one edge. **A cut
   strictly between the effect and the end**: grant 0, effect 2, sample
   3, end 4, run target 3. The result is delivered at 2, the sample is
   refused, and the restored pair finishes as the uninterrupted run.
   **Both wait shapes**: a closed wait that moves the effect and the
   sample together; an open wait with a `FromEnd` sample; an open wait
   with a `FromGrant` sample taken before the wait is readied, which is
   consumed once and never reported again after a reissue or a restore.
   All of them at a cost ratio other than 1/1.
2. **Extension occupancy.** A second master requests the bus during the
   extension T-states of a 6 T fetch and is granted at the record's
   `end`.
3. **Sample against a double change.** The scenario of §3: a line
   asserted and released between a fetch's sample edge and its `end`
   reads as it stood at the sample.
4. **Reset, disposal** (replaces the wording of test 8): during
   `Posted`; during an open wait; between grant and effect; **granted
   while the core was not running, then reset**; **an open wait readied,
   then reset**; on a dormant master; a capture exactly on a stop
   point's edge. In each: the record ends Idle, no stale result reaches
   the core, the first cycle after reset starts at or after the edge
   `abandon` returned, and the state hash at a cut before the decision
   equals that of a schedule that did not run the core in between.
   Repeat with two resets on the same edge, reverse master visit order,
   and compare winners and hashes. Include a simultaneous grant on a
   disjoint bus and an open wait whose later ready event must have no
   effect on a reused record.

   **Revision 5 adds, for L3** (§5, scenarios j and k). The rig logs
   every offered edge; edges are in clocks of the master.
   - *Progress.* A Z80 in an open M1 wait granted at 100, captured at
     101, with the release on the source side so that 102 bounds the
     run. The offer at 101 is settled and is followed by the offer at
     102, under each plan, and the outcome is a special reset. With the
     pin held instead, the reset is accepted at 102: in an offer at 102
     when the run offered at 101 is bounded at 102, and inside that run
     when its limit lies beyond 102. Both limits are tested. A loop
     that drops 101's source fails the held case, and one that repeats
     it fails the first.
   - *Restore.* Cuts before 101, strictly between 101 and 102, and at
     102. Each restored pair logs the same offers from the cut on as
     the uninterrupted run and decides at the same edge. The rig's
     scalars have no field for the offers.
   - *Budget.* With `steps` = 1 a run that returns on its budget
     settles nothing and the master is run at the same edge again.
     Each phase taken at that edge, a receipt or a decision, takes a
     run, the run that returns `Blocked` settles the edge, and the
     decision edge equals the straight run's.
   - *A master ahead of the pulse.* Reset-held with `now` = 40 after an
     accept at 35; the release captured at 37 and a second capture at
     39. The log holds one offer for it, at 40, and no run of the
     master has a limit at or before its `now`.
   - *Release inside committed occupancy.* Accept at 35 with the
     effect at 38 and the `end` at 40, release captured at 37. The
     core's `now` is 40 from the accept on and never lower. The exit is
     at 40. The first cycle after reset is granted at or after 40. The
     abandoned effect is in the application stream once, at 38. A
     second master Posted on that bus is granted at 40 and not before,
     and with a bridged cycle both buses are released at 40. The same
     from a restore at 38, with equal streams and an equal hash at
     every later cut.
   - *Reassertion.* As above with a capture at 39 that is held: the
     master never leaves reset, a second accept is at 40, and the exit
     is at the edge that captures the final release. With a capture at
     38 released at 39: accepted at 40, exit at 40. Both also from a
     restore at 38.
   - *Release after the master is free.* Accept at 35 with nothing
     held, release captured at 37: exit at 37.
   - `skip_to` with an edge at or before `now` changes nothing, in the
     reset state of each core.
5. **Reset, qualification** (Z80). The merged special-reset cases keep
   their outcomes: in a prefix M1, in an open wait, during HALT. Normal
   resets of one clock outside T2 and of two clocks across T2 and T3. A
   pulse wholly between two clock edges changes nothing, the count
   included. An assertion and a release at one instant. Special pulses
   in consecutive M1 cycles. A save between the capture at T2 and the
   decision at T3, restored, for each outcome.

   **Revision 5 adds, for L3** (§5, scenario l), on the two-master
   fixture.
   - *Grant visibility.* A Z80 M1 fetch is Posted behind the other
     master's cycle and granted at G by the arbiter. A pulse is
     captured at G plus one clock and released at G plus two. Three
     schedules: the grant returned inline by the core's own `cycle`
     (the bus was free); granted while stopped and the core not run
     before the offer; granted while stopped and the core run once
     between G and T2. Open and closed waits. In all three it is a
     special reset: the instruction's write is in the application
     stream, the next opcode is fetched and ignored, `PC` is 0 and `I`,
     `R`, the flip-flops and the mode are unchanged. The second and
     third schedules have equal hashes at every cut after T2. Each is
     also restored between T2 and T3. With the pin held through T3 all
     three classify a normal reset using the level at T3 and accept at
     A = max(`now`, T3). Include a closed wait whose next phase lies
     after T3.
   - *No side effect.* The same pulse while the request is still
     Posted. The bus counts calls: the core calls `granted` and not
     `cycle` before `abandon`, the request is cancelled without trace,
     and the application stream of the other bus has no entry of the
     Z80.
   - *The missing answer.* A test bus whose `granted` always returns
     `false` fails the second schedule. This is the case a default
     would have hidden.
   - *The same position, another core.* A 68000 cycle with no
     in-cycle sample, granted at 30 while the core is stopped, with its
     effect at 38 and its `end` at 40, and a capture at 35: the core
     accepts at 38, whether or not it was run between 30 and 35, and
     never at 35. And an open wait readied while its core is stopped,
     then a capture: the decision edge is the same whether or not the
     core was run after the readying.
   - *Bounded deferral.* For each core and each state in which it is
     not Running (Posted, open wait, `Pending`, Effected, each dormant
     state), pulses of one and of two clocks at every edge of the
     cycle: unless deferred through the core's own phases, the capture is accepted or dismissed no later than the
     offer at the first edge at or after both `released` and `now`,
     and the offer log is empty after a dismissal. For deferral through
     the core's own phases, check the decision at the stop point that
     ends the condition (test 6).

   **Revision 5.2 adds, for L3** (§5, scenario m), on the two-master
   fixture. The bus counts its calls.
   - *A dismissal is heard.* A Z80 M1 fetch granted at 100, a pulse
     captured at 101 and released at 102. The core calls `dismiss`
     once, at 102, and never `abandon`. The bus's count equals the
     core's `seen` at every cut. The instruction completes
     and the core runs on to a later fetch that is granted at 200 into
     an open wait. The pair is cut at 200 and restored, and the `Start`
     is run with `steps` = 1 and a limit beyond 200, so the run returns
     on its budget with `now` = 200. The offer log has no entry after
     the dismissal: none at 200, and none until the target is readied
     and that fetch completes. The same under each plan, and with no
     cut.
   - *The missing call.* A test bus whose `dismiss` records nothing
     fails that case with an offer at 200. This is the case a default
     would have hidden.
   - *The offer that is owed.* The reassertion case of test 4 with a
     capture at 38 released at 39, under a master whose `now` is 40,
     still logs its offer at 40 and accepts there. A rule that drops
     an offer because the release is behind `now` fails here.
   - *The other core.* A 68000 `RESET` with an external reset captured
     and released inside the pulse (test 6): `dismiss` is called once,
     at the first stop point after the pulse, and nothing is offered
     from there on, also from a cut at that stop point.
6. **Reset, holds and pins.** `TAS` reset between its halves with a
   second master Posted on that bus: the second is granted at the edge
   `abandon` returned, also when the pair is saved and restored while it
   waits. `RESET` with an external reset captured before the first
   `Pin`'s effect (the line is never asserted); captured and released
   inside the pulse (ignored, and the release happens at its time);
   captured inside and held beyond it (accepted at the first stop point
   after the pulse, and the lines return); with an unrelated master
   granted meanwhile (its occupancy is untouched); cut in mid-pulse and
   restored.

   **r5.1 clarification.** Capture external reset after the first
   `Pin` commits and before the second is issued. At the second
   `Start`, `granted` is false. The core issues the release `Pin`,
   commits it and decides the external capture at the next stop point.
   Repeat with the external input held and released during the pulse.

   **Revision 5 adds, for L3.** `RESET` with the second `Pin` granted
   and its effect ahead, and an external reset captured before that
   effect and held: every edge offered before the effect decides
   nothing, the loop reaches the effect, the release of the routed
   lines happens at its time, and the reset is accepted at the first
   stop point after it.
7. **Step budget.** `steps` = 0 executes nothing. With `steps` = 1 no
   call executes two phases, for every position of every core. An
   inline `Done` with and without an owed sample. A `Posted` and a
   `Pending` retry spend nothing. An internal step that starts before
   `until` and ends beyond it is counted `Bound`. Two phases on one
   edge. The state at a canonical cut is equal under the exact and the
   fast table.
8. **`InsnEnd`.** A vector with the trace bit set, and one with an
   interrupt pending at its end, end at the instruction's boundary. A
   Z80 vector with BUSREQ asserted and released between two M-cycles of
   its instruction ends at `InsnEnd` and not at the `Dormant` accept.
   One `InsnEnd` per `Insn` under every split plan, an instruction that
   raises an exception synchronously included.
9. **Class B.** A class B instruction followed by two distinct opcodes
   decodes the first of them next.
10. **`Pin`.** A `RESET` instruction run in one batch: the routed line
    shows both edges at their times, and no bus is busy for it: a second
    master's request during the pulse is granted as if there were no
    pulse. Cut between the edges and restored. In the rig the two
    effects are in the pin log, and the oracle's idle run before the
    read is still one interval of 128 clocks.
11. **Completion.** A terminal read lands in its register once across a
    restore at every stop point of its micro-op.
12. **Record** (`top-bus`): an abandoned bus cycle returns to Idle at
    its effect with nothing retained; an abandoned `Pin` applies
    nothing; the consumption rule in its three shapes (§3); a result
    delivered at the effect with the `end` ahead.
13. **Locks** (`tablegen`): §12.1's refusals, for both digest builders:
    an edit outside every arm; the same edit with a lock that already
    holds its digest, against the trusted base; a `rev` lower than the
    base's. For the SH-2, when its core exists: a file with an older
    `behaviour_rev` is not loaded as exact.
14. **E clock.** An autovectored acknowledge with the same CPU registers
    and two E-clock origins has two lengths. The origin survives a save
    and a restore, for each 68000 separately.
15. **Lints** (`tools/tests`): the fixtures of §9 and §12.2. Revision 5
    adds those of §12.2's comparison and shape findings and of its
    rule 6, for L5: both refusals of the second re-check, an equality
    branch on a selector and a `match` that only binds, and the operand
    comparison that stays legal.

---

## 14. What code must change

No file below was edited by this ADR.

| crate or tool | files | change | from |
|---|---|---|---|
| `top-bus` | `src/lib.rs` | `CycleKind::Pin`, with no strobes; `AsyncIn`; `Bus::abandon`; `ProbeEvent::InsnEnd`; docs for the order rule, the step budget and `Master::Inputs`; no `z80_decode` | C1, C8, M1, Z1, M3 |
| `top-bus` | `src/line.rs` | the start-class read of a `Stages(1)` record as an `AsyncIn` | C8 |
| `top-bus` | `src/record.rs` | `abandoned`; `abandon` in place of `cancel_uncommitted`; `apply_effect` of an abandoned record; the consumption rule; the order check at grant and at `resolve_open`, which keeps a consumed mark | C8, Z1 |
| `top-vectors` | `src/test_bus.rs` | reset as a `Stages(1)` record; `abandon` with its four steps; the result at the effect, with no test of `free_at` against the bound; effect at or before the sample for Z80 `Fetch` and `Iack`; `Pin` cycles in a pin log, outside `free_at`; end on `InsnEnd`, not on a `Dormant` accept; no `z80_decode` | C8, Z1, M4, M1 |
| `top-vectors` | `src/rig.rs`, `src/toy.rs` | `RigInputs`; the phases of §5 with a limit beyond their edge; a dormant master is skipped and run again, not failed; `InsnEnd`; the step budget; a two-master test composition | C8, C7, M1, M3 |
| `top-vectors` | `src/z80.rs`, `src/bin/z80-vectors.rs` | the adapter and its fixtures on the new inputs | C8, C7 |
| `top-z80` | `src/engine.rs`, `src/state.rs`, `tests/fuzz.rs`, `README.md` | data-timed fetch order and state; `Z80Inputs.reset: AsyncIn`, the T2 rule from the record, `abandon`, no drain; a unit per stop point; `InsnEnd`; lookups before `finish`; `finish` at the effect's edge; a debug assertion for a missing sample; the fuzz bus without `z80_decode` and with `abandon` | Z1, C8, M3, M1, Z2 |
| `top-z80` | `src/execution.rs` | selectors: every dispatch names its variants | D2 |
| `top-m68000` (prior discussion) | `src/engine.rs`, `src/state.rs`, `microprogram.json`, `actions.txt` | `Retire` to `InsnEnd`; `Inputs.reset: AsyncIn`, the own-pulse rule, `abandon`, no drain; `RESET` as two `Pin` cycles, no `reset_asserted`; no `e_origin`, no `e_phase_at` | M1, C8, M4 |
| `top-m68000` (prior discussion) | `src/actions.rs`, `src/execute/` | selectors: step enums in place of step numbers; every dispatch names its variants | D2 |
| `top-vectors` (prior discussion) | `src/m68000.rs` | the adapter on `RigInputs`; the pin-log projection | C7, M4 |
| `tools/tablegen` | `src/model.rs` | `POLL` without `SHIFT` on a non-fetch; `Pin` in the 68000 alphabet | M2, M4 |
| `tools/tablegen` | `src/z80/` | check 8 (data-timed cycles); no duration resolver | Z1 |
| `tools/tablegen` | `src/locks.rs`, `src/z80/`, `src/validate.rs`, `src/graph.rs`, `src/tests.rs` | behaviour digest and `behaviour_rev` for both CPUs; the trusted-base input; every emitted item assigned to a digest; the selector conversions | D1, D2 |
| `.github/workflows/ci.yml` | | fetch the base commit; run the lock check against it | D1 |
| `tools/arch_lint.py`, `tools/tests/` | | no `Default` on a `Scalars` type or on a nested state type (§9); the selector rules (§12.2); sink calls as hook sites; fixtures for each | C6, D2, P1 |
| `crates/top-z80/src/lib.rs` | §9.2 | withdraw the paragraph that makes `Bus::z80_decode` a contract; the hardware claim stays | Z1 |
| generated | `actions.lock`, `continuations.lock`, both `tables.rs` | regenerate | Z1, M2, M4, D1 |
| `top-time`, `top-state` | | none | |

### 14.1 Landing order

Main at `1138063` contains both engines, Z80 reference 126 (`9159969`) and
68000 reference 127 (`6ddd0a7`). Each row below is a merge unit. Check the caller
inventory again against the merge base of each implementation PR.

| Step | Changes that land together | Additional gate |
|---|---|---|
| L0 | This ADR and its review. Resolve the open design findings in the r4 disposition before accepting the affected contracts. | Documentation checks |
| L1 | Add `AsyncIn`, its receiving-record read, `RigInputs` beside the old adapter API, and record abandonment beside cancellation. Add `Pin` and `InsnEnd` with exhaustive matches updated, keeping existing probes and timing. Add required `Bus::abandon` with implementations in TestBus, both fuzz buses, 68000 test buses Pins, OpenWait and LateBerr, and the 68000 example BenchBus. The scripted toy is a master using TestBus. No engine calls the new method yet. | Build examples and test targets too. Preserve both vector baselines. |
| L2a | Switch both engines, the toy, rig, TestBus and probe fixtures to `InsnEnd`. Remove `Retire` and retire the old vector end conditions in this merge. Apply §6 to both engines, including their blocked paths, and to the toy. | §13 tests 7–8 |
| L2b | Migrate shared record consumption, inline and deferred result delivery, TestBus, both engines’ phase order and their test buses together. Remove `z80_decode` with the Z80 engine call and the TestBus and fuzz implementations. Land the data-timed fetch, generator check 8, Z80 description, generated tables, locks, README and crates/top-z80/src/engine.rs §9.2. | §13 tests 1–3, 11–12, with a two-master fixture for test 2 |
| L2c | Rework the merged 68000 engine. Land the two `RESET` pin cycles, pulse state, board-side TAS routing and E-clock model in the rig, pin log and oracle projection, getter/config removals and all consumers (including tests and examples). Change the chip kind, generator alphabet, non-fetch poll, action bindings, descriptions, tables and both locks together. Keep the existing reset input contract working until L3. | §13 tests 9–10, 14 and the existing own-pulse tests |
| L3 | Switch reset delivery in the rig, TestBus, both engines and all three vector adapters (Z80, 68000, scripted toy) together. Migrate input literals, serialized state, mocks, fuzzers, examples, engine fixtures and READMEs. Implement both decision rules including the 68000 pulse mask. Remove legacy drains, cancellation and adapter API when the last caller migrates. Exercise capture, scheduling, arbitration and restore with two masters. | §13 tests 4–6 and the merged special-reset cases |
| L4 | Land D1 lock format, parser, both CPU digest builders, action lists, generated files, trusted-base CI comparison and fixtures together. | §13 test 13 |
| L5 | Land C6 and D2 enforcement with their fixtures and conforming helpers in both chip crates. | §13 test 15 |

Land L0, L1, L2a, L2b, L2c, L3, L4 and L5 in that order. L2c gives the 68000 the pin semantics its reset migration in L3 depends on. Regenerate locks
from each combined tree. Run the existing workspace CI at every merge,
including examples/all-target lint, tests, extraction, clean regeneration,
architecture lint and fixtures, and target checks. At every code step
that changes either engine, shared contracts, generated tables or the rig,
rerun both pinned corpora in all three plans on a machine that has them.
Historical counts and CI's `--skip-absent` do not exercise the new tree.

P1 hook names land with the sinks. The production board’s E origins,
pin routes and reset levels land with its composition (E2.1).

---

## 15. Consequences and known risks

- A Z80 engine has two phase orders in one loop. The order is read from
  the timing the bus returns, and the composition's validation makes it
  the same on every run of a kind.
- A data-timed fetch needs its effect placed before its last T-state. If
  the Z80 spec finds the opcode latched later than the sample, the form
  of §3 does not hold and must be reopened. The exact offsets remain
  provisional (§3).
- A record can be Idle while its bus is still occupied: the result is
  taken at the effect and the `end` is later. Occupancy is the
  arbiter's, and a composition that reads "Idle" as "bus free" is wrong.
- A core no longer drains a cycle on reset, so "the reset acts no earlier
  than the `end` of a committed cycle" is now a rule of the contract. It
  was the behaviour of both engines already, and U-0123 may replace it.
- `Bus` gains a required method, `abandon`. Every bus must implement it,
  the test doubles included, and it is the first call a core makes that
  is not a cycle, a result, a charge or a probe.
- `AsyncIn` is a third kind of input next to a sampled line and a
  dormant wake. It exists because neither can reach a master whose time
  is behind the change.
- A reset pin is captured on clock edges for every CPU. That is the
  Z80's measured behaviour and a `placeholder` for the 68000 and the
  SH-2: a pulse shorter than a clock that misses every edge does nothing
  to them here, and their specs do not say whether that is so.
- While an assertion is captured and not accepted, a master that is not
  Running is run at every clock edge. Reset is rare and the runs change
  nothing, so the cost is accepted and not measured.
- The decision rules for reset are in three engines and not in one
  place. What is in one place is the disposal.
- The behaviour digest fires on every edit of a chip crate, comments
  included. That is the price of not parsing Rust. Its second check
  needs the base commit in CI, so a shallow checkout no longer suffices.
- The selector rules forbid glob imports and aliases of selector enums
  and tuple dispatch. That is a cost in style, paid so that a textual
  lint can find every dispatch.
- L2 of §14.1 changes a contract, the rig and both live engines together. Those are large reviews. Splitting them
  further would put main between two contracts.
- The behaviour digest fires on every edit of a chip crate, comments
  included. That is the price of not parsing Rust.
- `Pin` gives `Bus::cycle` a kind with no address. A decoder that forgets
  it does not compile, which is the reason kinds are an enum.
- The step budget is finer than a micro-op, so a `Limit` of n steps runs
  less far than a reader of ADR-0004 §7 would have assumed. Nothing reads
  it that way today.

## 16. Not decided here

- **Not ADR questions, staying in reference 122:** `MemBlock::media_backed`
  keeping a private copy of its base (E2.11 or the cartridge work); the
  arithmetic of ADR-0002 §9 for a cycle not being in `top-bus` (E2.1);
  where a real Z80 wait state sits in the per-T rows (with the T-3
  vectors); the unused `null-pin-data` row; `DerivedGen` (outside 1a).
- **Not ADR questions, staying in reference 129:** the unreachable `@IM0-RST`
  entry; opcode literals in shared actions (R2b findings 11 to 13).
- **For the specs.** crates/top-z80/src/lib.rs: the edge at which an opcode fetch and an
  acknowledge latch their byte, with its source and confidence, to
  replace the `placeholder` of §3; which edge decides INT and NMI after a
  BUSACK release, and whether RESET clears `P` (R2b finding 14), unless
  ZQ (reference 132) already settled them. What a normal reset does to a write in
  flight is U-0240. The paragraph of §9.2 that makes `z80_decode` a
  contract is withdrawn at L2b (§3). crates/top-m68000/src/lib.rs:
  where the 124-clock pulse sits in the 128 idle clocks of `RESET`, and
  at which of its edges the CPU starts and stops ignoring its reset
  input; on which micro-op a class B instruction latches `inl`; whether
  a reset moves the E-clock divider. crates/top-m68000/src/lib.rs and the SH-2 spec: what
  a reset pulse shorter than a clock does, and at which edge an accepted
  reset acts. Every CPU spec: the edge at which a CPU in reset stops
  driving its output pins.
- **For E2.1.** Which other output pins are `Pin` transactions (a Z80's
  HALT and BUSACK); the pin routes and each pin's reset level; one
  E-clock origin per 68000 in its master record; newtypes for the ids;
  the home of the cycle arithmetic.
- **Unknowns to file**, not numbered here because other branches are
  allocating numbers: the three that ADR-0005 §15 lists (turbo and remap
  as fair input under RetroAchievements hardcore, run-ahead there, the DAC
  ramp per board);
  whether every target on a Mega Drive board drops the `TAS` write, as a
  note under U-0012; a sub-clock reset pulse on a 68000 and on an SH-2;
  where a 68000's own-pulse mask begins and ends.

## 17. Alternatives considered

- **Keep `z80_decode` and write its preview contract into ADR-0002**
  (R2b's option A). Rejected: scenarios (a) to (c) of §3. It is also the
  first CPU-specific method on a trait every master shares.
- **Option B as written**, with the sample placed after the record
  retires and nothing said about the effect. Rejected: the double-change
  scenario of §3.
- **Make every Z80 opcode fetch a 4 T record and every extension its own
  internal micro-op with its own sample.** Rejected: the M-cycle has one
  BUSREQ sample, on its last T-state (crates/top-z80/src/engine.rs §7.5, A-24, `official`),
  so a 4 T record would sample at T4 on a cycle whose last T-state is T6.
- **Revocation at the assertion, by the composition** (revision 2).
  Rejected: scenarios (e) to (h) of §5. An assertion is not a reset
  until the chip's rule says so.
- **A `Master::reset(at)` method called by the composition.** Rejected:
  it has the composition decide that an assertion is a reset, which is
  scenario (e) of §5, and ADR-0004 §15 already rejects a clear by call.
- **The composition qualifies the pin from a table the chip supplies**
  (the T2 offset of a fetch, a mask window per master). Rejected: the T2
  of a halted Z80's dummy M1 has no record to take a grant from, and the
  68000's mask follows its micro-program. The table would be the
  micro-program again, in every composition.
- **A fixed window in the board table**: decide every assertion two
  clock edges after its capture. Rejected: a normal reset outside T2
  would act a clock late on the Z80, where the merged engine and its
  reset tests act at the capture.
- **Let each core drain its own transaction on reset**, as both PRs do.
  Rejected: scenario (b) of §5. The core does not hold the fact it would
  need.
- **A sampled `Received` for reset, with the composition running the
  core at the change.** Rejected: scenario (a) of §5, and a master cannot
  be run at an edge behind its own `now`.
- **`Limit.steps` per micro-op.** Rejected: §6; exact mode and the rig
  both mean a stop point.
- **A fourth `Stop` value for an exhausted budget.** Not needed: the
  composition derives every other cause of ADR-0002 §10 from what it
  holds, and `now()` against the bound in force is exact once `now()` is
  the edge of the next phase. A new variant would touch every `match` on
  `Stop` to feed one counter.
- **Hold the result until the bus is released.** Rejected: the first
  scenario R-ADR7 gives for Z1 (§3).
- **Keep ending vectors at the next `Insn` and teach the rig about trace
  and interrupts.** Rejected: the rig would encode the CPU's boundary
  rules a second time.
- **A level getter for the `RESET` pin, read by the composition after
  each run.** Rejected: §7.3 (b).
- **Hash a declared list of behaviour files**, or move bodies into arms.
  Rejected: §12.1.
- **Check the locks against the tree only**, and leave a hand-edited
  lock to review. Rejected: §12.1; the check then forces nothing.
- **Find selector dispatches with a compiler lint** (a clippy
  restriction on wildcard arms over enums, denied in the action
  modules). Not chosen as the definition: it says nothing about integer
  steps, whether it sees inside `matches!` would have to be shown, and
  "the action modules" is one more list. It may run beside the textual
  lint as a second check.
- **Leave wildcards below the action match and rely on vectors.** The
  vectors do catch most such faults today. Rejected because §5.3's
  promise is a compile-time one and an action no vector reaches (an
  interrupt entry, a reset) would be the one to slip.
- **A `top-av` crate.** Rejected: §11.

## Supersession

None. This ADR amends passages of ADR-0002, ADR-0003, ADR-0004 and
ADR-0006; it supersedes none of them.

## Revision history

- r1, 2026-11-30, fable-5.2: first proposal. Decides the 22 items of
  reference 122 and reference 129 listed in §0.

- r2, 2026-11-30, Astra (R-ADR7): text corrections from the independent
  review. Status remains proposed.

- r3, 2026-11-30, fable-5.2: resolves the High and Medium findings of
  R-ADR7 and its Low one. §5 is rewritten: the reset pin is captured on
  the receiver's clock, the core decides, and the composition disposes
  when the core calls `Bus::abandon`. §3 makes the result due from the
  effect and fixes the consumption rule. §6 fixes the cost of an inline
  `Done` and the cause of a return. §2 routes `Pin`. §7.1 stops a
  dormant accept from ending a vector. §9 defines the reach of the
  `Default` lint, §10 keeps the adapter's bound, §11 carries the
  `Verify` exception. §12 checks the locks against a trusted base,
  versions the SH-2 key and defines selectors. §14.1 is a landing order
  that keeps main green with the Z80 merged. Status remains proposed.

- r4, 2026-11-30, Astra (R-ADR7b). See the revision 4 disposition below.

- r5, 2026-11-30, fable-5.2: resolves the four findings R-ADR7b left
  open, under the reservation of the acceptance. §5: an offered edge is
  settled by the run that takes it; a core takes the receipt of a grant
  before it reads a capture, through the query `Bus::granted`; a master
  held in reset leaves at the later of its `now` and the release.
  §12.2: comparisons and matches that name no variant are dispatches,
  a selector has no comparison traits, and the guarantee is stated by
  who enforces it. §13 gains cases in tests 4, 5, 6 and 15. Nothing
  else changes. Status: accepted, reservation lifted. See the revision
  5 disposition below.

- r5.1, 2026-11-30, Astra (R-ADR7c): text clarifications in §5 and in
  tests 5 and 6. A `Start` whose `granted` query is false still issues
  the 68000's own release `Pin`; a closed M1 wait whose next phase is
  later than T3 decides at A = max(`now`, d). The check closes the four
  findings and records one new issue, the stale offer after a
  dismissal.

- r5.2, 2026-11-30, fable-5.2: resolves that issue. §5: a core that
  dismisses calls `Bus::dismiss`, which records the capture's count as
  decided exactly as `abandon` does. The composition keeps one count,
  an undecided capture is one with any other count, and nothing is
  offered for a decided one (scenario m). §13 test 5 gains the trace as
  a case. Nothing else changes. See the revision 5.2 disposition below.

- Clarification, 2026-12-03, orchestrator (prior discussion, review opus-5.5):
  §5 part 6 says who clears reset-held state and when; `Bus` gains
  `exit_reset` with a documented empty default. Behaviour digests of
  `top-m68000` and `top-z80` move by a same-continuation lock entry;
  no continuation changes. Nothing else changes.

## Revision 2 disposition

- §§3–4 distinguish result retention from infallible commit, restrict the
  self-decoding fetch rule to the applicable case, align ADR-0004 §2.3
  with the new order, convert charged clocks to edges, and distinguish
  the M1 evidence from the acknowledge placeholder.
- §5 disposes of an already Effected record at revocation and restores the
  ordinary scheduler bounds after reset acceptance.
- §14 corrects the landing order after the Z80 merge.
- Independent review
  records the remaining design and landing requirements. These need an
  author decision before acceptance.

## Revision 3 disposition

Each finding of R-ADR7.
Every High, Medium and Low finding is accepted. None is rejected. Where
the mechanism chosen differs from the one the review suggests, the last
column says so.

| item | severity | disposition | where | note |
|---|---|---|---|---|
| C1 | Medium | accept | §2, §7.3 | `Pin` has no decode, no strobes, no arbiter and no occupancy; its resource is the routed line set; the master's timed record stays |
| C2 | fixed in r2 | kept | §3 | the extension is charged in clocks and applied in edges |
| C3, C4, C5 | clear | no change | §8, §9 | |
| C6 | Medium | accept | §9 | the lint binds the scalars type and every chip-crate type nested in it; three unbound positions, by declaring crate and by position; fixtures both ways, for a derive and for an explicit impl |
| C7 | Low | accept | §10 | `where Self::Config: Clone` restored; `RigInputs` defined as the rig's one type |
| C8 | High | accept | §5 | the stranded `TAS` hold is released by `abandon`, step 2; the handshake is the call itself, and the accepted count is composition state; a source's edge and the exclusive limit are told apart. The mechanism differs from revision 2: nothing is revoked at the assertion |
| P1 | clear | accept the note | §14.1 | hook-site fixtures land with the sinks |
| P2 | Medium | accept | §11 | the `Verify` exception of ADR-0005 §10.2 is carried; sealed instrumentation against an attach from outside |
| P3, P4, P5 | clear | no change | §9, §11 | |
| Z1 | High | accept | §3, §5, §13 | the result is due from the effect, for `finish` and for an inline `Done`; one consumption rule for the open, sampled, pending and readied shapes; the realized order is checked at grant and at readying; own-bound rows for Effected and for an owed sample; crates/top-z80/src/engine.rs §9.2 is revised at L2b |
| Z2 | fixed in r2 | kept | §4, §13 | result retention across a sample stop is test 1 |
| Z3 | High | accept | §5, §13 | pin history is the record's (`since`, `released`); normal against special is the core's decision at T3; a blocked core is offered every clock edge; disposal happens only on an accepted decision. The review asks who qualifies: the core does |
| M1 | Medium | accept | §7.1 | `InsnEnd` alone ends an instruction's vector; a `Dormant` accept ends nothing; one `InsnEnd` per `Insn`, raised in a commit |
| M2 | clear | no change | §7.2 | |
| M3 | High | accept | §6 | an inline `Done` is one unit; a refusal spends nothing; nothing of the budget is state; the cause is told by `now()` against the bound in force, in §10's order. No new `Stop` value: §17 |
| M4 | High | accept | §5, §7.3 | the own-pulse mask is the core's "not yet", so nothing is revoked under it; a held assertion is accepted at the first stop point after the pulse; a `Pin` in flight is cancelled and the pins return to their reset level; one E-clock origin per CPU, serialised |
| D1 | High | accept | §12.1 | checked against the lock of the trusted base; a revision never goes down; `behaviour_rev` in the SH-2 key; framed paths and contents, `CR LF` normalised, exclusions only by the generator's own output list; every generated item in one digest or the other |
| D2 | Medium | accept | §12.2 | selectors defined in three kinds; steps are enums; one selector per dispatch; no alias or glob, so a textual lint finds every dispatch; operand matches stay legal |
| landing | High | accept | §14.1 | L0 to L5, each with the callers that are on main at that moment |

## Revision 4 disposition

R-ADR7b checked r3 against main at `1138063`. §14.1 now migrates both
merged engines at each shared contract change. §6 records the merged
68000 implementation and corrects the step-budget test reference.

M3 closes for ordinary phases. C8 closes the disposal and arbitration
handshake. Z3 closes early disposal for a known M1 grant. D2 closes the
integer-step gap in the normative rule. Acceptance remains pending the
reset progress, release and grant-visibility decisions, and the selector
lint coverage decision in the R-ADR7b re-check.

## Revision 5 disposition

The four findings R-ADR7b
left open. All four are accepted. Revision 5 changes §5 and §12.2, adds
cases to tests 4, 5, 6 and 15 of §13, and updates the status block, the
revision history and the index. §0 to §4, §6 to §12.1 and §14 to §17
are as revision 4 left them: where §14 and §15 list code and
consequences, the **Code** paragraphs of §5 and §12.2 carry revision
5's additions, each named with the step that lands it.

| # | finding | severity | disposition | where | the old text admitted | the new text |
|---|---|---|---|---|---|---|
| 1 | C8, progress during qualification | High | accept | §5: ADR-0002 §6 (offers), §3.1 (own-bound row); scenario (j) | a blocked master offered T2 changes nothing, and the loop offers T2 again for ever, or drops the source and never offers T3 | a run settles every edge before its limit, whatever it changed; the next offer is at or after that limit; a `StepLimit` return settles nothing; from a cut the limit is the cut, so nothing is state |
| 2 | C8, release inside committed occupancy | High | accept | §5: ADR-0002 §6 (held in reset), §3.1 (new row), ADR-0004 §2.3 and §7; scenario (k) | accepted at 35 and free at 40, the master is woken at the release at 37: `now` goes back, or the wake is spent and the master is stranded | the exit is a phase at max(`now`, `released`) that reads a level and needs no wake; nothing runs or skips a master before its `now`; a reassertion before 40 is decided at 40, before the exit |
| 3 | Z3, grant visibility at M1T2 | High | accept | §5: ADR-0002 §4.2 (`Bus::granted`), ADR-0004 §2.3 (receipt before decision); scenario (l) | a fetch granted while its core was stopped has no T2 in the core, so a one-clock T2 pulse is a normal reset in one schedule and a special one in another | with a capture pending, a core at `Start` asks `granted`; if so it takes the receipt by a reissue that starts nothing, then decides. A core in an open wait reissues first too. A request still Posted is never retried before the decision |
| 4 | D2, equality and binding-only dispatch | Medium | accept, with the guarantee stated | §12.2: rule 3 (three ways), rule 6, "who enforces what" | `if op == Op::LoadByte { … } else { … }` and `match step { s => … }` name no selector pattern and pass | a comparison with a named variant and a `match` with no refutable arm are refused by the lint; no selector implements a comparison trait, so the compiler refuses every other comparison; three residues are named as outside the guarantee |

**What revision 5 costs.** One more required method on `Bus`, a pure
one, landing in L3 with seven small implementations. One obligation on
every core's reset rule (bounded deferral, a dismissal only after the
release), checked by test 5. No new state: the offers leave nothing in
an image. For L5, selectors lose `PartialEq`: about seventy comparisons
in the two chip crates become dispatches by pattern, selectors held in
state become raw values, and the generator emits `raw()`.

**Mechanisms that differ from the review's wording.** Finding 1 asks
what "consumes" an offer. Nothing is consumed: an edge is settled by a
run's limit, which holds across a restore without being saved. Finding
3 asks how the core "learns the grant": it learns that there is one,
through `granted`, and takes the timing by the ordinary reissue, so
there is one receipt path and not two. Finding 4 offers three ways out
(restrict the use, type the expressions, narrow the guarantee):
revision 5 takes the first for comparisons, by removing the traits, and
the third for what remains.

**Alternatives weighed in revision 5.** A cursor of offered edges kept
in the master's record: rejected, it repeats the cut's time and is one
more thing in the hash. A `Bus` call for a dismissal: not needed once
deferral is bounded. A granted record as a source at its grant edge,
and the grant's edge carried in `AsyncIn`: §5, "why a query". A
type-aware lint for comparisons: the compiler already is one, once the
traits are gone. A textual rule for comparisons alone: it cannot see
`a == b`.

**Seen while writing, not decided here** (outside §5 and §12.2). ADR-0002
§7 says every master at a cut "has executed exactly the steps whose
phase is before T", and the loop of §3.5 does not run a master between
a grant made for it and the edge of its next phase. If a conforming
loop may also run it in between, a core's position at a cut between the
two is `Start` under one loop and the receipt's under another. Revision
5 makes the reset decision independent of that. Whether the hash at
such a cut is, is a question for ADR-0002.

## Revision 5.2 disposition

The one issue R-ADR7c
recorded against revision 5. The review left a choice: say how the
composition recognizes a completed qualification across a cut, or
permit the extra offers and amend the gate. Revision 5.2 takes the
first. It changes §5 and test 5 of §13, and updates the status block,
the revision history and the index. Everything else is as revision 5
and r5.1 left it.

| # | finding | severity | disposition | where | the old text admitted | the new text |
|---|---|---|---|---|---|---|
| 5 | C8, an offer for a dismissed capture | High | accept | §5: ADR-0002 §6 (the count, the last offer), §4.2 (`Bus::dismiss`), §4.3 step 4, ADR-0004 §2.3 (the dismiss step); scenario (m); §13 test 5 | a pulse dismissed at 102 is still unaccepted to the composition, so a later open grant at 200, run with one unit from a cut at 200, is offered 200 for it | the core calls `dismiss` in the step of the dismissal, and it writes the count `abandon` writes; a capture with that count is decided and nothing is offered for it, in any later transaction and from any cut |

**Why not amend the gate.** An offer made for a capture the core has
disposed of is a run the scheduler makes on a decision it cannot see.
It is harmless in this trace only because the core ignores it. The
gate is right, and the composition needs the fact.

**What revision 5.2 costs.** A second required method on `Bus` in L3,
with the same seven implementations as `granted`, each one assignment.
One call on the dismissal path of each core, which a run without a
reset never takes. No new state: the count is the one `BusScalars`
already holds for `abandon`, and it now has two writers.

**What it withdraws from revision 5.** The paragraph "why no call for a
dismissal" in §5, which is replaced. In the revision 5 disposition, "a
`Bus` call for a dismissal: not needed once deferral is bounded" and
"one more required method on `Bus`" are superseded: two land in L3. The
two rules on deferral stand as they are. They bound the decision and
the offers before it. They are no longer what tells the composition
that a dismissal happened.

**Terms.** "Unaccepted" becomes "undecided" in the amended text, and
the composition's "accepted count" becomes its decided count. The
scenarios and the dispositions of earlier revisions keep the words they
were written with.
