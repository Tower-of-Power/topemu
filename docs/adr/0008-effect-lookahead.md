<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0008 — Effect lookahead

- Status: **ACCEPTED** (revision 3.2), accepted on 2026-11-30 by the
  orchestrator under the owner's delegation after two gpt-6.2-astra passes; the
  r3.2 device-view rule answers the last open finding (H3). Revision 3.2. Revision 3.2 answers the one
  finding the revision 3 confirmation review (R-ADR8b) left open: what a
  device may observe of a CPU's transaction record (§8.1). It is not yet
  confirmed by the reviewer.
- **Revision 3.3 (A1, `Shared(m, b)`) accepted on 2026-11-30** by the orchestrator under the owner's delegation after the gpt-6.2-astra second-voice review (accept, with text fixes). Implementation step K3a.
  It adds the `Shared(m, b)` access rule from R-K12. The
  [r3.3 disposition](#revision-33-disposition) records the review.
- Date: 2026-11-30
- Author: fable-5.2 (design sub-agent, tasks ADR8, ADR8-r3, ADR8-r3.2
  and ADR8-r33). Deciders: owner, delegated to the orchestrator. The
  independent review is
  `docs/research/reviews/adr-0008-review-astra.md` (R-ADR8, and R-ADR8b
  for revision 3). What each revision did with it is in the
  [r2](#revision-2-disposition), [r3](#revision-3-disposition),
  [r3.2](#revision-32-disposition) and
  [r3.3](#revision-33-disposition) dispositions.
- Amends, when accepted: ADR-0002 r4 (§3.2, §3.3, §4.1, §4.2, §5, §10),
  ADR-0004 r3 (§2.2, §2.3) and ADR-0007 r5.2 (§3, the passage it added
  to ADR-0002 §4.2 and to ADR-0004 §2.2). ADR-0007 §5 is not changed; §5
  below says how the lookahead meets it.
- Inputs: prior discussion (fix 2);
  `docs/research/reviews/149-scheduler-review-fable.md` (R149, on prior discussion:
  findings P1 and F4, amendments A4 and A6);
  `docs/research/reviews/3a-md-composition-review-fable.md`; R-ADR8;
  ADR-0002 r4 §3 to §5.1, §7, §7.1, §9, §10, §11; ADR-0007 r5.2 §3, §5,
  §6; the scheduler merged by prior discussion (`crates/top-core/src/md/`
  `scheduler.rs`, `mod.rs`, `board.rs`, `decode.rs`, `exec.rs`), the
  transaction record (`crates/top-bus/src/record.rs`), both engines and
  the test buses on main; `../../crates/top-core/src/md/board.rs` ("VDP external-source
  DMA and the 68000", and the compound bridge transfer with two ends);
  U-0120, U-0123, U-0240. For revision 3.3:
  `docs/research/reviews/adr8-k12-review-fable.md` (R-K12, the review of
  the K1 and K2 implementation, prior discussion, merged at `2420591`).

**Evidence tags.** As in ADR-0002. This ADR makes no hardware claim of
its own. Every timing it uses (a 68000 cycle of four clocks with its
effect at `end`, a Z80 fetch with its effect two clocks before `end`, a
bridged Z80 cycle that releases the main bus after eight 68000 clocks)
is the `placeholder` of ADR-0002 §4.1, U-0120 and `../../crates/top-core/src/md/board.rs` as main
implements it. Numbers tagged `R149` were measured in that review.
Numbers tagged `model` come from a phase-count model described in §12.
Through revision 3.2 nothing here was measured on an implementation of
this ADR, because there was none. Revision 3.3 adds two tags. Numbers
tagged `R-K12` were measured in that review on the merged K1 and K2
code. Numbers tagged `prototype` were measured there on a prototype of
A1 of about 60 lines that was never on a branch and no longer exists.
They are evidence that the amendment is worth a review. They are not a
gate result: ZEXDOC, ZEXALL and the vector corpora were not run on the
prototype (§12.1).

**How to read this.** Same form as ADR-0007. This ADR replaces the
quoted passages and nothing else. No code was changed for it; §11 lists
what must change. prior discussion merged at `7b3e25c`. Every statement about the
merged code was checked against main at `40abc6c`, which differs from
the tree R-ADR8 read (`d10fcb1`) in no file this ADR names. What
revision 3.2 says about the device hook, the transaction record and
their readers was checked against main at `41f5f40`, which has reference 167
(a dormant master is free; an inline path that never writes the
record).

**What revision 3 changed.** Six things, one per finding of R-ADR8:
a refused early `finish` now leaves no trace (§4.1); coverage is stated
on the reservation each bus actually holds, and a cycle that crosses the
bridge does not look ahead (§2.2); quietness is derived from an effect
class the board must implement through one storage routine, and is
validated when the composition is built (§2.1, §6); the reset floor is
closed over everything a reset depends on, including writes already
granted (§2.3); the form for dual-port targets is withdrawn (§3.4); and
the landing plan lists the fixture and test-bus work (§11). A hold
engine no longer looks ahead (L7). The expected saving is restated in
§12.

**What revision 3.2 changed.** One thing, for the finding R-ADR8b left
open. A device reads a master's transaction only through a *device
view*: the bus the master occupies, and its open wait if it has one.
A closed cycle shows nothing else, so a device cannot tell a record
that a lookahead retired from one still waiting for its effect (§8.1,
G8, L7, scenario (x), test 20, M24 and M25). The interface that
showed the record also showed a master's stored mode, and the view
leaves that out too. The other readers of a record were checked for
the same leak and none was found (§8.1). Nothing else changed, and no
cycle loses eligibility.

**What revision 3.3 changes (proposed).** One thing, for the finding
R-K12 made on the implementation. On a board with a hold engine the
68000's bus residue latch has no rule but `Open`: a DMA source beat
reads it, so it is not `Private`, and a 68000 cycle into the Z80
aperture reaches it without the main bus, so it is not `Witnessed`.
That excludes every 68000 fetch and ROM read from the lookahead: 1.42
of the 68000's 1.84 million cycles per emulated second on the full
machine (`R-K12`). The exclusion is required by the accepted text and
is not needed for soundness. Revision 3.3 adds the access rule
`Shared(m, b)`: an object reached by the effects of one master m, or
by an effect whose cycle holds bus b through its edge (§2.1, §2.2 C3,
§2.5 V3a, §3.1, §6, scenarios (y) to (ab), test 21, M26 and M27,
§11.3, §12.1). Exact mode, every image, the device view and L7 do not
change, and no cycle that looks ahead under revision 3.2 stops doing
so.

---

## 0. Decision in brief

1. **A master may apply its own effect in its own bus call, ahead of the
   other masters' frontiers, when nothing can observe or disturb that
   effect before its edge.** The effect still happens at its edge e. Only
   the host order changes. This is the lookahead.
2. **Four properties of the cycle make it sound.** It is *quiet*: its
   effect only reads or writes storage, through a routine that is handed
   nothing else. It is *covered*: it uses one bus, holds that bus through
   e, and every byte it touches is reachable only by a cycle that holds
   the same bus through its own effect. No reset of the calling master
   can be decided at or before e. And the caller is a CPU core, whose
   state nobody else reads between two of its phases. Its transaction
   record is part of that state: a device sees a transaction only as
   the bus it occupies and as an open wait (§8.1).
3. **Quiet is derived, not declared.** The board table gives every entry
   an effect class, and the class is how the effect is computed on every
   path. A storage class cannot drive a line because its routine has no
   line to drive. The composition validates the table when it is built,
   and the audit table checks the real access sites.
4. **Only the reset condition needs another master's frontier.** A
   master Y changes nothing a reset depends on before `F(Y)` plus its
   *lead*. A change that is already scheduled, on the reset line or on
   anything that can move it, clips the horizon at its own edge.
5. **The bus gates a result, not the bound.** A core calls `finish`
   whenever the result is its next phase. A call made at or after the
   bound is *early*. The bus either looks ahead or answers `Pending`,
   and an early `Pending` changes nothing: no mark in the record, no
   stored mode, no phase. The core returns `Bound`, as if it had not
   called.
6. **Nothing joins the machine state.** The horizon is recomputed at
   every scheduler entry. No cut can fall between a looked-ahead effect
   and its edge, because the effect must be before the run target. The
   image at every cut is the one main defines today.
7. **Exact mode does not change.** Under the collapsed table no cycle is
   eligible. Fast against exact, the audit table and the mutants of §10
   are the proof.
8. **Never eligible:** the VDP ports, every device target, a cycle that
   crosses the Z80 bridge, a `Pin`, a hold engine's beat, a target
   reached over two buses.
9. **Expected saving: 0.10 to 0.13 host seconds per emulated second** on
   the both-CPUs workload of R149, from 0.57 (`R149`). No cycle of that
   workload loses eligibility in revision 3. Software whose Z80 data
   cycles go to the YM2612 or through the bank window sits lower: 0.08
   to 0.13 (§12). The loop makes 44% fewer passes (`model`). It does not
   make many fewer entries.
10. *(r3.3, proposed.)* **An object may be shared between one master
    and the holders of one bus.** The caller's cycle is covered on such
    an object when the caller is that master and holds that bus. On the
    Mega Drive this is the 68000's residue latch beside VDP DMA. As
    merged, K1 and K2 take 1.01 of 2.49 million eligible effects per
    emulated second on the full machine and save 1.3% of its
    instructions (`R-K12`). With this rule a prototype took 2.43 and
    saved 15.1% (`prototype`, §12.1).

---

## 1. Context

`R149` measured the MD loop with both CPUs busy: 0.567 host seconds per
emulated second, of which the scheduler loop is 0.164 and the two engines
0.238 against 0.155 when each runs alone. 63% of scheduler entries end
with the master standing at its own unapplied effect (`EffectWait`): 1.51
million per emulated second for the 68000 and 0.78 million for the Z80.
Only 14.7% of 68000 cycles and 0.3% of Z80 cycles complete in the
granting call.

The cause is the rule, not the code. ADR-0002 §4.1 lets a cycle complete
inline only when its effect is legal at the call under E1: every other
toucher of the target has a frontier at or after the effect's edge. With
two CPUs that influence each other, the caller's bound is the other
CPU's next phase, and an effect lies 84 to 180 ticks after its grant. So
the effect is almost never before the bound. The master returns, the
other master is run up to the effect, the loop applies the effect in a
pass of its own, and the first master is entered again to take the
result.

Most of those effects are reads of ROM and reads and writes of RAM. No
other master can see such an effect before the cycle's bus is released.
The work the rule asks for buys nothing there.

**A correction to R149.** That review said the fix "removes most of the
63% `EffectWait` entries". It removes the cause, not the entries. The
caller's *starts and samples* are still bounded by the other master's
next phase, so an entry that ended at the effect now ends a little later
at the bound. What goes away is the loop's change pass per cycle and one
stop point per cycle in the engines (§12).

**Not in this ADR.** Letting starts or samples run ahead (R149's P4,
live private decode) is a different rule with different evidence. So are
R149's fixes P2 and P3, which need no ADR.

---

## 2. Definitions

All of these are properties of the board tables. They are execution
policy, like the touch and influence sets: they change the host order
and never the result. A composition validates them when it is built
(§2.5), and they join the table fingerprint.

### 2.1 Objects, effect classes and a quiet cycle

**Objects.** The board table names every piece of state an effect can
read or write: each memory, each latch, each line, each map bit, each
device. An object is the backing state, not an address. Every window,
mirror and alias that reaches the same bytes names the same object.
Each object has one **access rule**:

| rule | meaning |
|---|---|
| `Immutable` | never written during a run (ROM bytes, straps) |
| `Private(m)` | read and written only inside the application of an effect of master m |
| `Witnessed(b)` | read and written only inside the application of an effect whose cycle holds bus b through that effect's edge (§2.2) |
| `Shared(m, b)` *(r3.3, proposed)* | read and written only inside the application of an effect of master m, or of an effect whose cycle holds bus b through that effect's edge (§2.2) |
| `Open` | anything else. The default |

`Shared(m, b)` is the union of `Private(m)` and `Witnessed(b)`, and
each of those is the case in which the other half is empty. It is not
a weaker `Witnessed`: an effect of m that reaches the object without
holding b is allowed to exist, and is never covered (C3).

**Effect classes.** Every table entry (a target, a cycle kind and the
master class that reaches it) has one **effect class**:

| class | what the effect may do | objects it names |
|---|---|---|
| `Fixed` | take its data sample from objects it only reads | read: any `Immutable`, `Private`, `Witnessed` or (r3.3) `Shared` object |
| `Store` | take its data sample, then write lanes of objects | read and written: `Private`, `Witnessed` or (r3.3) `Shared` objects |
| `Other` | anything. The default | not constrained |

The objects a `Fixed` or `Store` entry names are its **footprint**. The
footprint is complete: it lists the target's own bytes and every other
object the effect reads or writes. (On main a 68000 fetch latches the
bus residue and a later partly driven 68000 read consumes it. The
residue latch is in the footprint of both, and it is `Private` to the
68000: no other master's effect, no decode and no device reads it.)

*(r3.3, proposed. The last sentence in brackets holds only on a
composition where the 68000 alone reaches the latch. It is replaced
by:)* The residue latch is in the footprint of both. On a composition
where only the 68000 reaches it, it is `Private` to the 68000. Where a
hold engine's source beat also reads it, it is `Shared(68000, main
bus)`: the beat mixes the latch into a partly driven source word
(`../../crates/top-core/src/md/board.rs`, "Open bus"), and it does so inside a hold of the main bus.
No decode and no device reads the latch in either case.

**The class is the implementation, not a comment on it.** Three rules
bind the composition, and they are what makes the class checkable:

- **S1. One routine.** The effect of a `Fixed` or `Store` entry is
  computed, on every path (the loop, an inline completion, a lookahead;
  the fast, exact and audit tables), by a storage routine whose inputs
  are the footprint's objects, the latched request and the edge. It is
  handed no line, no map state, no device, no transaction record other
  than its own and no reference to the board. A storage entry that drove
  a line or moved a deadline could not be written.
- **S2. One door.** A `Private`, `Witnessed` or (r3.3) `Shared` object
  is reachable during a run only through that routine. Decode,
  `respond`, a device's `next_output_change`, a device hook and
  readiness (`ready`) do not see it. Anything else that must read or write it goes through a
  **foreign access** that names the object and its accessor. The table
  lists the foreign accessors of each object, and an object that has one
  is `Open` (§2.5, V3). The host reads objects at a cut, which is not
  during a run, and writes them only by a host event (h2).
- **S3. No second description.** No table column says "this target
  drives no line". There is the class, and the behaviour that follows
  from it in both modes. So a wrong class cannot make fast disagree with
  exact. It makes the machine wrong in both, and the hardware tests and
  oracle traces are what find that (ADR-0002 §12).

A **quiet cycle** is one whose latched entry is `Fixed` or `Store` and
whose timing is closed at grant. A device target is `Other`: its
`advance` reports transitions and its answers depend on device time.
A `Pin` is `Other`. An entry whose response is `Open` is not quiet, and
a storage entry that ever receives an open response is a table error
(§6).

This replaces the four conditions Q1 to Q4 of revision 1. What they
asked is now implied: a storage routine drives no line and changes no
map bit (Q1), moves no deadline (Q2), is seen only by other effects on
its footprint (Q3), and has a closed response (Q4).

### 2.2 Reservations, witnesses and a covered effect

**I1. Held through the effect.** Every bus a cycle reserves is reserved
from its grant to a **release** at or after its effect's edge. The
release of each bus is latched with the timing and is never shortened.
A compound transfer may release one bus before its `end`, never before
its effect. On main the bridged Z80 cycle is such a transfer: granted
at 0 without waits it holds the main bus to 168 and the sound bus to
its `end` at 270, and its effect is at 135 (`../../crates/top-core/src/md/board.rs`: "The main bus is
reserved only for the overlap"; `placeholder`). This ADR does not
change those ends.

The port checks I1 where a release is fixed: at the grant, for a timing
the board computed or a device supplied, and at `ready`, where main
already refuses a main-bus end before the effect. A timing that breaks
I1 is refused as an invalid timing is (ADR-0002 §3.1).

**Witness.** Bus b **witnesses** object o when every access to o is
made in the application of an effect whose cycle reserves b (the rule
`Witnessed(b)`). With I1, any two accesses to o lie inside reservations
of b that do not overlap, so they are ordered in time as the bus orders
them. Nothing about the other end of a compound transfer is needed.

*(r3.3, proposed.)* **Shared.** Object o is **shared** between master m
and bus b when every access to o is made in the application of an
effect of m, or of an effect whose cycle reserves b (the rule
`Shared(m, b)`). Its accesses fall into two kinds. Those of m are
ordered among themselves by m's one record, whatever bus they use.
Those of the other masters lie inside reservations of b, and with I1
they are ordered among themselves as the bus orders them. What orders
an access of the first kind against one of the second is the bus, and
only when the access of m holds it. That is the one case in which a
cycle on a shared object is covered (C3). An effect of m that does not
hold b is ordered against the other masters by E1 at its edge, as
every uncovered effect is.

**Covered.** An effect at e of a cycle granted at g is **covered**
when:

- **C1.** its route uses exactly one physical bus b, and the effect
  appears in the application stream of no other resource (ADR-0002 §7).
  A cycle that crosses the bridge appears in the bridge's stream and
  fails this;
- **C2.** the reservation of b this cycle made at g has its release at
  or after e. This is read from the reservation, not from the table;
- **C3.** every object of its footprint is `Immutable`, `Private` to
  the caller, or `Witnessed(b)`. *(r3.3, proposed: or `Shared(m, b)`
  where the caller is m and b is the bus of C1. Both halves are needed.
  A cycle of m on another bus is not covered: nothing orders it against
  a holder of b. A caller other than m is not covered either, even when
  it holds b: an effect of m on another bus is ordered against it by no
  reservation, scenario (aa).)* For every shared object stream the effect
  enters, including an immutable target’s stream, every participant must
  reserve b through its effect. V4’s route sweep checks this for the
  candidate. Two independent read ports still take the general path (§3.4).
  *(r3.3, proposed: in the stream of a `Shared(m, b)` object, every
  participant other than m must reserve b through its effect, which is
  V3a. The entries of m are placed by m's own order, and the caller is
  m.)*

In main's table, with the classes §11 expects: work RAM, the cartridge
ROM and the TMSS ROM are witnessed by the main bus. Their accessors are
68000 cycles (main bus to `end`), bridged Z80 cycles (main bus to the
end of the overlap, after their effect) and source beats of a hold
engine. Z80 RAM is witnessed by the sound bus. Its accessors are local
Z80 cycles and 68000 cycles into the Z80 area, which reserve the sound
bus to their `end`. The cycles that are covered are the single-bus
ones: a 68000 cycle on work RAM or ROM, a Z80 cycle on its own RAM.

*(r3.3, proposed.)* The residue latch on the full machine is shared
between the 68000 and the main bus. Its accessors are 68000 cycles on
the main bus (a fetch writes it, a partly driven read consumes it),
68000 cycles into the Z80 aperture, which reserve the sound bus alone
(`../../crates/top-core/src/md/board.rs`: "does not take the main bus"), and source beats of the DMA
hold engine, which hold the main bus. A 68000 cycle on ROM or work RAM
is covered with the latch in its footprint. A 68000 cycle into the
aperture is not, with or without this revision: it also appears in the
bridge's stream (C1).

### 2.3 Dependencies, lead and change floor

**Dependencies.** For an asynchronous input a of master X, Dep(a) is
the least set of objects that contains a's line and is closed under
"can change or reschedule": if a change of object o can change the
level, or move the published next change, of a member, then o is a
member. It holds the line, every latch and register that is combined
into it, every device that drives it and every register that can
reprogram such a device. It is static and comes from the table's
drives and reschedules columns. A device that does not declare what
can move it depends on everything its touchers can write.

**Lead.** The lead λ(Y, S) of master Y on a set of objects S is a
lower bound on the distance from a grant or decision of Y that has not
happened yet to the first change of any member of S it can cause:

- a cycle kind that can reach a target whose effect writes a member:
  its least grant-to-effect distance;
- a `Pin`: its grant-to-effect distance;
- a pin `abandon` returns to its reset level: one clock (ADR-0002 §4.3,
  step 3);
- a pin the core drives from a sample: its table offset.

The distance is a lower bound over everything that can vary. Waits,
`extra_clocks`, refresh and the bridge surcharge only lengthen a cycle,
so the bound takes none. Under a cost ratio p/q the bound of a cycle of
n nominal clocks is max(1, ⌊n·p/q⌋) clocks of Y, which holds for every
remainder (ADR-0002 §9: the remainder only adds). For a timing a device
supplies, the device declares its least grant-to-effect distance and
the port refuses a response below it; without the declaration the lead
is one tick, which `grant < effect` guarantees. If Y cannot change any
member the lead is infinite.

**The change floor** C(a) is the least of:

- **c1. every change of a member of Dep(a) that is already scheduled:**
  the effect edge of every granted, unapplied cycle of any master whose
  latched entry writes a member; the published next change of every
  device in Dep(a); a scheduled pin change; a pending host event that
  targets a member. An open wait on such an entry has no edge yet and
  counts as the earliest edge at which it can be readied: the
  responding device's published next change, or the caller's bound if
  it publishes none;
- **c2.** `F(Y) + λ(Y, Dep(a))` for every master Y that can change a
  member, for the grants it has not made;
- **c3.** the run target T.

**Lemma (floor).** No member of Dep(a) changes before C(a), so a does
not. Take the first change of any member, at edge c. It is caused by
an effect already granted (then c1 holds its edge), by a grant not yet
made (then c ≥ `F(Y)` + lead, c2), by a device's own schedule as last
published (c1), or by the host (c1). A published schedule moves only
when something the device depends on changes, and only to an edge at or
after that change (ADR-0002 §3.4, rule 8), and that earlier change is
itself a change of a member. So the first change is at or after the
least term.

c1 clips at the edge of the *first* scheduled change, not at the edge
of what it may later cause. That is conservative on purpose: a reload
that is already granted stops every lookahead of the reset's receiver
from its own edge on, whatever it loads. An implementation may use any
earlier edge: a lower floor is still a floor.

### 2.4 The effect horizon

For master X at one scheduler entry, the **effect horizon** H(X) is the
least of:

- **h1.** the run target T, as lowered so far (ADR-0002 §7.1);
- **h2.** the time of the earliest pending host event;
- **h3.** for each asynchronous input a of X: the next stage transition
  pending in X's receiving record for a, and the change floor C(a).

H(X) is at or after X's bound. It is exclusive, like the bound. It is
valid for the whole run: frontiers never decrease, no host event is
added during a run, a scheduled change leaves c1 only by being applied
at its edge, and a quiet effect moves nothing H is computed from. Two
things lower it inside a run, and both are read when the horizon is
used: a lowered run target, and an effect of X itself that is not
quiet, which lowers the horizon with the bound (ADR-0002 §3.4, rule 8).

h2 is coarser than it must be. Only an event that targets an object of
the footprint, a member of some Dep(a) or a cost ratio a lead was
computed from can matter. Events are few per frame, so the coarse form
costs nothing and needs no table.

Times of different domains are compared exactly (ADR-0002 §2.3). A
horizon is never converted to another grid.

### 2.5 Validation when a composition is built

A composition is refused, at compile time where its table is a
constant and in its constructor otherwise, unless:

- **V1.** every entry has a class, and an entry without one is `Other`;
- **V2.** a `Fixed` or `Store` entry names only memories and latches:
  never a line, a map bit or a device, and never an object that the
  drives or reschedules columns list as feeding one. It writes only if
  it is `Store`;
- **V3.** an object with a foreign accessor is `Open`. A `Private(m)`
  object is named only by entries of master m;
- **V3a** *(r3.3, proposed).* a `Shared(m, b)` object is named by
  entries of m on any route, and by an entry of another master only on
  routes that reserve b. The sweep of V4 checks the second half, over
  every master, cycle kind, address class and map state, with the route
  function the composition gives that master. A hold engine's beat
  reserves b when it is granted only inside a hold of b, and the sweep
  uses the same final route as the grant, including the engine's route
  rewrite. The bus bit establishes which arbiter the grant reserves.
  Admission inside a hold is a separate property of the engine, and I1
  checks the committed release. Sweep possible accesses even for
  `Other` entries: a floating or mapper-driven source can consume
  residue although its own effect is ineligible for lookahead. An
  object with a foreign accessor is `Open` as before;
- **V4.** for every object with rule `Witnessed(b)`: every entry that
  names it, of every master, is reached only by routes that reserve b.
  This is checked by sweeping the decoder over every master, cycle
  kind, address class and map state, not by reading a column;
- **V5.** every timing rule of the board satisfies I1 and the leads it
  is quoted for; every lead is at least one tick;
- **V6.** Dep(a) is closed, and every master that can change a member
  is listed as a source of a.

A lookahead needs all of them. A table that states less (a missing
class, an undeclared device dependency) is valid and looks ahead less.

---

## 3. The rule

**ADR-0002 §4.1 — replace the paragraph "A cycle completes inline, in
one call, only when …" with:**

> A cycle completes **inline**, in one call, only when every one of its
> phases is legal at the call: the grant under §4.4, and the effect
> either under E1 with `effect` before the run target (§7), or under the
> lookahead of ADR-0008 §3. Otherwise it stays in its record (§4.3).

**ADR-0002 §3.2 — add after E1:**

> - **E1a. An effect that nobody can observe or disturb before its edge
>   need not wait for the other frontiers** (ADR-0008 §3). The conditions
>   there imply what E1 asks: no other toucher has a phase on the
>   effect's resources at or before its edge that has not executed, and
>   none can acquire one.

**The lookahead rule.** Master X has a cycle granted at g, with its
effect scheduled at e. The composition may apply that effect inside X's
own `cycle` or `finish` call, whatever the frontiers of the other
masters, when all seven conditions hold at the call:

| # | condition | what fails without it (§9) |
|---|---|---|
| L1 | **Own call, edge order.** The call is X's, for this `seq`. The record is Granted with a closed timing and is not abandoned. Every phase of X before e has executed: an in-cycle sample at s < e has been taken | (g), (k), (l) |
| L2 | **Quiet.** The cycle is quiet (§2.1) | (d), (e), (r), (s), (w) |
| L3 | **Covered.** The effect is covered (§2.2) | (f), (j), (q), (u); r3.3: (y) to (ab) |
| L4 | **No capture before the result.** X has no undecided capture (ADR-0002 §6 as replaced by ADR-0007 §5), and e < h3 | (a), (h), (i), (t) |
| L5 | **Before the cut and the host.** e < h1 and e < h2 | (b), (c), (n) |
| L6 | **Fast table, no stopping probe armed** (§6) | (o) |
| L7 | **Private caller.** Between two of X's phases nobody reads X's state but X. X is not a device: no hook runs against it, it answers no `respond` and it publishes no next change of its own. Both CPU cores qualify. A hold engine does not (§8). What the board keeps for X, its transaction record and latched route, is part of X's state, and a device sees it only through the device view (§8.1) | (v), (x) |

L4 and L5 together are `e < H(X)`.

A lookahead is a permission. A composition that refuses one, for any
reason, takes the path it takes today and is conforming. A refusal
changes nothing (G6).

### 3.1 Why it is sound

E1 exists so that an effect at e on resource R samples the state every
earlier change left, and is seen by no phase that belongs before it.
Three things can break that when the effect is applied early in host
order.

*Another source changes what the effect samples, at or before e.* The
effect reads only its footprint (S1). An `Immutable` object has no
writer. A `Private` object is written only by effects of X, and X has
one record: its previous effect was applied before this grant and its
next cycle is granted at or after this `end`. A `Witnessed(b)` object
is written only inside a reservation of b that covers the writer's own
effect (S2, I1). X holds b from g to a release at or after e (C2),
committed at grant, so no other cycle is granted on b in that span and
no hold begins on it (G1). A cycle whose reservation of b ended at or
before g had its effect at or before g by I1, and the ordering rule
with E2 let X start at g only after it was applied. No device and no
hook writes the object (S2). The host writes it no earlier than h2. So
nothing writes the footprint in (g, e].

*(r3.3, proposed.)* A `Shared(m, b)` object is written by effects of
m, or inside a reservation of b that covers the writer's own effect
(S2, I1, V3a). The caller X is m and holds b from g to a release at or
after e (C3, C2). Writers of the first kind are X's own cycles: X has
one record, so its previous effect was applied before this grant,
whatever bus it used, and its next cycle is granted at or after this
`end`. An abandoned record is no exception: its effect is applied at
its edge under E1, and the master's first grant after a reset is at or
after the edge `abandon` returned, which is at or after that effect
(§5, item 4). Writers of the second kind fall outside (g, e] exactly as
for a witnessed object: none is granted on b in that span, no hold
begins on it, and one whose reservation ended at or before g had its
effect applied before X started. So nothing writes the object in
(g, e]. The argument uses X = m twice. If X were another master
holding b, a cycle of m on a different bus could have its effect in
(g, e] with nothing to order the two.

*Another source observes the effect too early.* The effect writes only
its footprint (S1): no line, no map bit, no deadline, no record of
another master. So no sample, no decode, no frontier and no readiness
decision depends on it. The only readers of a written object are
effects of X itself, later in X's order, or effects inside a later
reservation of b, which starts at or after X's release, at or after e.
A start on b at exactly e sees the change, as E2 requires, because the
change is already applied; so does a hold that begins at e.

*(r3.3, proposed.)* For a `Shared(m, b)` object the readers of what X
wrote are effects of X itself, later in X's order on any bus, or
effects inside a later reservation of b. The second kind starts at or
after X's release, as above. A hold engine's beat is of that kind: it
is granted only inside a hold of b, and the hold begins at or after
the release. At equality the beat reads the value X latched, in both
modes.

*The caller itself, and what reads it.* An effect is applied once and
its cycle's timing was latched at grant, so nothing later in X's batch
can alter it. X then holds the result before the other masters have
reached e. By L7 nobody reads X's state in between but X. That
includes the record: the call retires it up to e − g ticks before exact
mode does, and the device view shows the same for a record retired
early and for one still waiting (§8.1, D2). The one
thing that can change what X does with the result is a reset decided
at or before e: under ADR-0004 §2.3 a decision is taken before the
ordinary phase of its stop point, and an accepted reset discards a
result the core has not taken. L4 excludes it. With no undecided
capture, no stage transition pending at or before e and no change of
anything the reset depends on before e (the floor lemma), the first
decision edge is after e, so the result is taken first in every
conforming run.

*The cut.* e < T (L5), so a cut never separates a looked-ahead effect
from its edge. A refusal leaves the record as the general path has it
(G6, §4.1). The state at the cut is the one ADR-0002 §7 defines.

*Order in the streams.* X's own phases still execute in edge order
(L1), so X's event stream is unchanged. The effect appears in one
resource stream, that of b (C1), and in the streams of its objects.
Every other entry of those streams comes from a reservation of b that
ended at or before g, and was executed before the grant, or from one
that starts at or after e, and is appended later. At equality the
change precedes the start in both modes. *(r3.3, proposed: the stream
of a `Shared(m, b)` object also holds entries of X's own cycles on
other buses. X's previous effect was applied before this grant and its
next cycle is granted at or after this `end`, so they stand where
exact mode has them.)*

### 3.2 Whose frontier is needed, and how far ahead

- **For a covered quiet cycle, only the sources of X's asynchronous
  inputs.** The frontiers of the other touchers of the target are not
  consulted at all. A third master that cannot change a member of any
  Dep(a) adds no term.
- **On the Mega Drive.** The 68000's reset comes from the host only, so
  H(68000) = min(T, the next host event). The Z80's reset is the host
  reset combined with the reset register, so Dep holds the line and
  that register, and H(Z80) adds: the edge of a granted, unapplied
  68000 write whose latched target is the reset register (c1), and
  `F(68000)` plus the lead of that write, four 68000 clocks or 84 ticks
  (c2; `placeholder`, effect at `end`). No device is in either set.
- **The floor is cheap at the call.** X's grant at g was legal, so
  every influencer Y of X has F(Y) ≥ g (ADR-0002 §5), and c2 is at
  least g plus Y's lead without new bookkeeping. c1 reads the latched
  target and effect edge of each other master's record: one compare
  per master per entry.
- **Never beyond the cycle's own occupancy.** g < e ≤ `end`. The
  furthest a looked-ahead effect lies past the caller's bound is its
  own grant-to-effect distance: 84 ticks for a 68000 cycle without
  waits and at most 180 ticks plus waits for a local Z80 one, on the
  `placeholder` timings. Nothing else of X runs ahead: its next sample
  and its next start are under its bound as before (G5).

### 3.3 What the bus port must guarantee

- **G1. Committed occupancy.** Every bus the cycle uses is reserved at
  grant from g to its release, the release is at or after e (I1), and
  the reservation is never shortened (ADR-0002 §4.3). No other cycle is
  granted and no hold begins on such a bus before its release. A bus
  the cycle has released is free, even before the cycle's `end`.
- **G2. Latched and applied once.** Target, address, data and timing are
  latched at grant. The effect is applied exactly once and is not
  suppressed. If a spec later suppresses an effect when its master is
  reset between grant and effect (U-0123, U-0240), L4 already means a
  looked-ahead effect is never one of those.
- **G3. The same application.** The port calls the same storage routine
  the general path calls at e (S1), takes the data sample from the
  state before, applies the change, emits `Apply` of class `Sample`
  then `Change` at e with the order the general path gives a single
  effect, emits `Event::Cycle`, and counts the effect.
- **G4. Only the owner's call.** The loop and the other masters apply
  X's effect only under E1, as today.
- **G5. The bound does not move.** `until()` is unchanged by a
  lookahead.
- **G6. A refusal changes nothing.** After a refused lookahead the
  image is bit for bit what it was before the call, apart from what the
  call does on the general path today (a grant in `cycle`). The record
  stays Granted, its sample mark is as it was, the stored mode is the
  one a `Bound` return stores, and its effect is a change bound for the
  others and a source of the loop at e. §4.1 gives the case that needed
  this said.
- **G7. The horizon is a function of machine state, the host queue and
  the run target.** It does not depend on observation, counters or how
  earlier runs were split, so `Play` and an observed fast run take the
  same lookaheads. It is not state.
- **G8. A retirement cannot be observed.** From the call to e the
  record of a looked-ahead cycle is Idle where the general path has it
  Granted, and at e Effected. Nothing that feeds machine state may tell
  these apart. A device reads transactions only through the device
  view, no master reads another master's record, and the scheduler's
  own reads of a record choose the host order and nothing else (§8.1).

**Clarification (2026-12-01), decided by the orchestrator under the owner's delegation.**

A CPU bus port may derive the earliest competing source per resource from the
caller, immutable entry sources, entry active set and the current table’s
touchers. Discard that fact at entry exit. An equal-edge toucher competes.

A homogeneous CPU range may supply a route and storage descriptor when every
supported access in the class has the same target, witness and address
transform. A range is not homogeneous when a master outside the CPU's island
can touch its storage (the 32X cartridge stream,
[ADR-0012](0012-32x-composition-amendments.md)). Such ranges stay on the
general path. Exact, Inspect and observed runs keep the general decoder.

Apply the transform and evaluate mutable selectors at each start. A bank,
TMSS signature, boot-select, development, mapper or SRAM-latch write, reset
of either CPU, host reset, and restore or load must invalidate any dependent
fact. Excluding mutable windows eliminates their cache dependencies. Evaluate
timing, device/FIFO readiness, reservations, witness occupancy, current shared
bound and horizon every cycle. A direct completion uses the same storage
routine, latched grant and timing, sample/change order, witness and refusal
behavior as the general path. G1–G8 remain in force.

### 3.4 Targets reached over two buses (withdrawn)

Revision 1 decided a form for a quiet target that two masters reach
over different buses: look ahead when e is before every other toucher's
frontier plus its lead. R-ADR8 (R5) showed it does not keep every
stream. With X looking ahead to 80, a peer can start on the second port
at 20 with its effect at 100. No peer effect precedes 80, but the
target's stream receives the start at 20 after the application at 80,
which exact mode has the other way round. And a peer that only reads
never changes the target, so its lead to a change is infinite and
bounds nothing, while its read at 30 would see a value from 80.

Both objections stand. The form would need one floor for observations
and one for every earlier entry of each shared stream, and no
composition in sight needs it: such an object is not `Witnessed` by
one bus, so C3 fails and its cycles take the general path. The form is
withdrawn and listed in §14.

---

## 4. The bus gates a result

Both engines test `now() < until()` before every stop point, the result
included (ADR-0004 §2.2 as amended by ADR-0007 §3: "the engine calls
`finish` when that edge is before the bound"). A Z80 read or write has
its sample before its effect. After the sample the core stands at e,
which is at or after its bound, and returns without calling `finish`. So
the port never gets the call in which it could look ahead, and three of
every five cycles of R149's Z80 workload stay on the slow path
(`model`).

The bound was never the right gate for a result. On the general path an
applied effect implies the loop has reached e, so the master's bound is
past e and the test is redundant. The gate that matters is whether the
effect is applied, and only the bus knows.

### 4.1 Due and early calls

Letting the core call `finish` past its bound creates a call that main
does not have, and revision 1 did not say what that call may leave
behind. R-ADR8 (R1) gave the case. A Z80 write is granted at 0, its
BUSREQ sample is at 90 and its effect at 135. The run target is 100. A
fast batch with a step left takes the sample and calls `finish`; L5
refuses. On main `finish` marks the sample taken in the record before
it looks at anything else, and a `Blocked` return stores the mode
Waiting. Exact mode gives one step per entry: it returns `Bound` after
the sample and never makes the call. The two images at 100 differ in
the record's mark and in the stored mode, and both are machine state.

So the call is classified, and the early one is defined to leave no
trace.

A `finish` call for a record with a closed timing and effect edge e is
**due** when e is before the bound in force, and **early** otherwise.
A record in an open wait has no e: its call is made under the bound, as
today, and nothing here applies to it.

| call | the effect | the port | the record and the board | the engine returns | mode stored |
|---|---|---|---|---|---|
| due | already applied | `Done` | sample marked, retired | goes on | by its stop |
| due | not applied, legal under E1 | applies it, `Done` | as above | goes on | by its stop |
| due | not applied, not legal | `Pending` | sample marked | `Blocked` | Waiting |
| early | L1 to L7 hold | applies it, `Done` | sample marked, effect applied, retired | goes on | by its stop |
| early | refused | `Pending` | **unchanged** | **`Bound`** | Running |

The first three rows are main today. The last two are new.

**An early `Pending` is not a phase.** It executes at no edge and
appears in no stream. The port decides the lookahead before it touches
the record: the sample mark is set only on a due call or with the
lookahead. The engine has changed nothing (ADR-0004 §2.2) and reports
the stop it would have reported had it not called: it stands at its
result's stop point at or after its bound, which is `Bound`. The
scheduler then stores Running, settles as for any `Bound` stop
(ADR-0007 §5: by the bound in force), and takes the master's next
source at e. The loop's change pass at e comes before the master's
entry at e, so that entry's `finish` is due and finds the effect
applied. This is main's path for the same cycle, step for step.

So the image after an early refusal equals the image before the call,
and the image at a cut inside a cycle is the one exact mode reaches:
record Granted, sample unmarked, master Running at its next stop point.
The step budget cannot be seen in it.

The stop is counted `EffectWait`, which main already does for a `Bound`
stop at an unapplied own effect.

**Who knows the bound.** The engine classifies with the least of
`Limit.until` and `bus.until()`, the bound it uses for everything else.
The port classifies with its own `until()`. The MD scheduler passes the
port's bound as the limit, so the two agree. A harness that runs a core
under a `Limit.until` its bus does not enforce makes calls the engine
holds early and the bus holds due. Such a bus must answer `Done` only
for a result it would hand over at that host moment anyway, and §11.2
lists each one.

### 4.2 The replaced passages

**ADR-0002 §5, guarantee 3 — replace with:**

> 3. **Bound discipline.** A sample, a start or an asynchronous decision
>    at edge e executes only if e < `until`. **A result is gated by the
>    bus**: when the result of a closed cycle is the core's next phase
>    the core calls `finish` whether or not the effect's edge is before
>    `until`. `finish` answers `Pending` unless the effect has been
>    applied or the bus applies it in the call (§4.1). A `Pending` answer
>    to a call at or after `until` changed nothing, and the core returns
>    `Bound` (ADR-0008 §4.1). The core re-reads `bus.until()` after every
>    bus call. Work between phases is not bounded: a step that starts
>    before the bound may end after it. There is no first-step exception.

**ADR-0002 §4.2, the bullet "The result is due from the effect" as
written by ADR-0007 §3 — replace its second and third sentences with:**

> Once the effect has been applied, `finish` returns `Done`. Neither the
> cycle's `end` nor the caller's bound delays it. A `finish` that
> answers `Pending` for an effect at or after the caller's bound leaves
> the record, the board and every stream as they were (ADR-0008 §4.1).

**ADR-0004 §2.2, the bullet "`now()` at `Finish` is the effect's edge"
as added by ADR-0007 §3 — replace its second sentence with:**

> For a closed cycle the engine calls `finish` whenever the result is
> its next phase. When that edge is before the bound a `Pending` answer
> is a refusal: the engine returns `Blocked` and has changed nothing.
> When it is at or after the bound a `Pending` answer means the call did
> not happen: the engine returns `Bound`, has changed nothing and has
> spent no unit. For an open wait the engine calls `finish` only before
> the bound.

**ADR-0004 §2.3, "The decision is a phase at A = max(`now`, d)" — add:**

> At a result's stop point the decision comes first. With a capture
> pending whose decision is not before the bound, the engine returns
> without calling `finish`.

**ADR-0002 §10 — add after the paragraph ADR-0007 §6 added:**

> A stop at the master's own unapplied effect is counted `EffectWait`,
> whether the engine returned `Blocked` or `Bound`; on an open wait,
> `OpenWait`. Each master also counts `lookahead`: effects applied in
> its own call at an edge at or after the bound in force. That counter
> depends on the split schedule. The split-independent count of effects
> resolved includes them.

Under the exact table every early call is refused (L6), and with one
step per entry none is made. So this rule changes no exact-mode result
and no exact-mode image. It settles amendment A6 of R149. A bus without
a lookahead (the rig's `TestBus`) answers an early call `Pending` and
changes nothing.

---

## 5. Offers, settlement and reset (ADR-0007 §5)

ADR-0007 §5 stands as written. The lookahead meets it in eight places.

1. **No lookahead across a capture.** L4 has two halves. A capture that
   exists and is undecided forbids every lookahead of that master: its
   decision edge A = max(`now`, d) may be at or before e (the Z80 at T2,
   a 68000 inside its own pulse). A capture that could still occur at or
   before e is excluded by h3: the pending stage transition for a change
   already applied, the change floor for one that is not.
2. **The floor covers what is already under way.** A reset that some
   master has already set in motion, by a write that is granted and not
   yet applied or by reprogramming a device that will drive the line, is
   a scheduled change of a member of Dep(a) and clips the horizon at its
   own edge (c1). The lead bounds only grants that have not been made.
3. **So the inline result and the decision keep their order.** A capture
   after e is decided at A ≥ its edge > e. In exact mode the core takes
   the result at e first. With the lookahead it took the result in the
   granting call. The same phases, in the same order for that master.
4. **`abandon` after an inline `Done`.** The record is Idle and the
   bus is occupied to its release. Step 4 of `abandon` already returns
   the later of `at` and "the `end` of … a cycle completed inline whose
   `end` is still ahead". No text changes.
5. **Receipt before decision.** An inline `Done` is its own receipt:
   the core has the grant, the timing and, for a Z80 fetch, the T2
   edge. `granted` is false afterwards, because the record is Idle.
6. **Settlement is by the bound, never by the horizon.** A run settles
   the edges before its bound in force. A looked-ahead effect at or
   after the bound settles nothing beyond it, and the offer's edge is
   computed as before from `since`, `now` and that limit. An early
   `Pending` ends the run with `Bound` and settles what a `Bound` stop
   settles. The horizon is not a limit of the run.
7. **An abandoned record is never looked ahead.** Its master calls
   neither `cycle` nor `finish` for it. The composition applies the
   effect at its edge under E1 and discards the result (G4, L1). If the
   entry is a storage entry it still goes through the storage routine.
8. **A `Pin` is never looked ahead.** Its entry is `Other`, and a reset
   cancels it.

A master held in reset starts no cycle, so there is nothing to look
ahead until its exit.

---

## 6. Exact mode, Inspect and lockstep

- **The exact table is unchanged and stays the reference.** Under it
  every step also touches the `Global` resource (ADR-0002 §7), so the
  effect appears in a second stream and C1 fails for every cycle. L6
  states the consequence so that no implementation has to derive it.
  Exact mode executes what it executed before, in the same order, and
  writes the same images.
- **Fast runs take the same lookaheads observed or not** (G7). `Play`
  and `Inspect` over the fast table make the same entries, so the
  counters of an `Inspect` pass still describe `Play`.
- **Lockstep compares what it compared** (ADR-0002 §7): per-master
  streams, per-resource application streams, the reservation streams and
  the state hash at canonical cuts. §3.1 argues each is unchanged. It
  also compares the image at a cut placed inside a cycle, in fast runs
  with a step budget of one and with a large one, because a final trace
  after the record retires cannot see what §4.1 fixes (test 6).
- **Three layers check the table, and none of them is the table's own
  word.**
  1. *Construction* (§2.5). V1 to V6 refuse a composition whose table
     contradicts itself or its decoder. A class given to the wrong kind
     of object, an object called witnessed that some route reaches
     without the bus, and a hook that was given a store are refused
     before anything runs.
  2. *Structure* (S1, S2, D1). A storage routine has no line, map or
     device in reach, and a store has no reader or writer outside the
     routine and the declared foreign accesses. A device has no closed
     record in reach (§8.1).
  3. *The audit table.* It keeps the exact schedule, so it never looks
     ahead, and it checks the fast table's verdicts at the places where
     things actually happen. For every cycle the fast table calls quiet
     and covered, with grant g and effect e:
     - *at the store's door*, on every access by anyone: the accessor is
       an effect whose master holds the witness bus at that edge, read
       from the arbiter; and no access by another source falls in
       (g, e]. A foreign access not listed for the object is an error in
       every build, not only under audit. *(r3.3, proposed:)* for a
       `Shared(m, b)` object the accessor is m, or holds b at that
       edge, and the door records which. An access by another master
       that does not hold b is an `AuditError` whatever value it read;
     - *at every drive site* (a line's receiving record, a line sink, a
       pin, a wake, a hold or a release, a `ready`): it does not happen
       inside the application of this effect;
     - *at the decode inputs*: no map bit differs across the
       application;
     - *at the deadlines*: no device's published next change, and no
       scheduled pin change, differs across the application;
     - *at the response site*: a storage entry never receives an open
       response, and its timing satisfies I1.

     A failure is an `AuditError` that names the object, the accessor
     and the edge. It is raised by the access, not by a difference in
     values, so it is found when two modes would read the same number
     and when both modes would share the error.
- **Stops (ADR-0002 §7.1).** A stop request can lower the run target
  below an effect that was already looked ahead. The pass is then
  provisional and is replayed, which is correct and costs a load and a
  run. To keep provisional passes as rare as they are today, a run with
  a stopping probe armed uses no lookahead (L6). The cut time found is
  the same either way: the phases before any target do not depend on
  the horizon (§7.1, rule 6).
- **Deterministic counters (ADR-0002 §10).** Phases by kind, grants,
  effects resolved and posts do not change. Scheduler entries, steps per
  batch, inline cycles and stops by cause change, and their baselines
  change in the PR that lands each step of §11, with this ADR as the
  reason.
- **Counters and probes are one-way.** A counter is written by the run
  and read by the host. It is outside the image, and no device, core,
  table or horizon reads one (G7). An observer is handed events by
  value, each with its own edge, and never the board, so it cannot
  look at a record or a store at the host moment an event reaches it.
  Its one path back into the run is a stop request, and L6 takes the
  lookahead away while one can be made. An observer that interleaves
  the streams of different masters by arrival sees the host order, as
  it does on main for any batch.

---

## 7. Cuts, save and restore

- **No state is added.** The horizon, the leads, the floors and any note
  that a lookahead was refused in this run are bookkeeping of one pass,
  like the settling limit of ADR-0007 §5. A loop that starts from a cut
  computes them from the image.
- **A cut never holds half a lookahead.** e < T. A cycle with g < T ≤ e
  is not looked ahead: the cut holds a Granted record, an occupied bus
  and an unchanged target, exactly the state of ADR-0002 §4.3's own
  scenario (grant 2, effect 8, end 10, cut at 5).
- **A cut holds no trace of a refusal** (§4.1, G6). Inside a cycle whose
  sample precedes its effect the image is: record Granted and unmarked,
  master Running, standing at its sample if the cut is at or before it
  and at its result otherwise. That is main's image today. Fast with any
  step budget and exact write the same bytes.
- **After a restore** the core reissues `cycle` with the same `seq` and
  is told where the record stands (`Granted`). A reissued `cycle` does
  not look ahead. If the master still owes a sample it is entered at the
  sample, and the `finish` that follows is decided against the new run's
  horizon. If it stands at its result it is entered at e, after the
  loop's change pass, and takes the general path.
- **Save and restore read a record only at a cut**, and at a cut the
  record of every looked-ahead cycle is the one exact mode has. Its
  effect is before the cut, so exact mode has applied it and has
  entered the master at e, which is before the cut, to take the
  result; no decision comes first there (L4). Both runs hold an Idle
  record, and an Idle record has one encoding: it is the default value
  and keeps nothing of the cycle that last used it
  (`Transaction::is_valid`). So it does not matter that one run
  retired the record at the call, one at e, and main's direct inline
  path never wrote it.
- **Split invariance.** Which cycles look ahead depends on where the
  run targets fall. The streams, the image at every cut and the
  split-independent counters do not. Test 6 of §10.
- **Savestate compatibility.** The set of images, and what each means,
  is main's. An image written by a build without the lookahead loads in
  one with it, and the reverse, at any cut. This is established by test
  before any engine revision is recorded as leaving continuations
  unchanged: test 6 pins image hashes on the tree before the engine
  edit, and the tree after it must reproduce them (§11.2, K2).

---

## 8. The VDP as third master

- **No VDP port is quiet.** A port is a device target, and its entries
  are `Other`: a data or control write can answer `Open` on a full
  FIFO, can arm a DMA and can change an interrupt line, and a status
  read has side effects and depends on device time. They take the
  general path, as now.
- **FIFO waits.** A 68000 in an open wait has no effect edge, so there
  is nothing to look ahead. When the device readies the wait at a change
  edge r, the effect is scheduled after r on an entry that is not
  quiet. Meanwhile the Z80 keeps looking ahead on its own RAM: its
  horizon takes `F(68000)`, which for an open wait is the derived
  frontier of ADR-0002 §3.1.
- **DMA holds begin when the main bus is released, not at a cycle's
  `end`.** `../../crates/top-core/src/md/board.rs` rule 1 lets the hold begin only when the bus can be
  acquired, and the port grants it only at a change edge at which no
  reservation of the main bus stands. Revision 1 said this was the
  cycle's `end`. For a bridged Z80 cycle it is earlier: 168 against an
  `end` of 270, with the effect at 135. A hold may begin in that tail
  on main, and it still may. What the lookahead needs is weaker and
  true: a looked-ahead cycle uses one bus and holds it to a release at
  or after e (C1, C2), reserved at its grant at the same edges as in
  exact mode. So a hold begins at the same edge in both modes, at or
  after e. At equality the effect comes first and the hold's first beat
  sees it. While the hold stands the 68000 starts nothing (`../../crates/top-core/src/md/board.rs`
  rule 2), so it has nothing to look ahead.
- **A bridged cycle does not look ahead, and still orders the others.**
  It fails C1. Its effect on work RAM or ROM lies inside its main-bus
  reservation (I1), which is all a later 68000 lookahead on the same
  bytes needs.
- **A DMA source beat does not look ahead.** Revision 1 allowed it.
  A hold engine is a master with a device around it: its hook runs at
  other sources' edges, and it publishes the edge of its release and of
  each FIFO admission. A beat that took its word in the granting call
  would move that state before e, where a hook at an edge inside
  (g, e) can read it. R-ADR8 states the condition under which that is
  harmless (every FIFO, deadline and hook observation stays at its
  exact edge), and nothing in the present `Devices` trait lets the
  composition check it. So L7 excludes hold engines, which is what
  main does. Enabling them is listed in §14 with what it would need.
- **A Z80 access behind a hold or behind a waiting VDP beat** (`../../crates/top-core/src/md/board.rs`
  rule 4) stays Posted. Nothing is granted, so nothing looks ahead.
  "Z80 private work can run until it reaches such a beat" now includes
  its looked-ahead RAM cycles.
- **The device hook.** Main calls `Devices::change` at every change
  edge of the loop. A looked-ahead effect is not one, as an inline
  effect is not one today. So the hook must be **edge-insensitive**: a
  call at an instant at which nothing the device observes has changed
  leaves the device, its next change and the board as they were. Exact
  mode calls the hook at every effect, so fast against exact tests it
  (test 10). And the hook cannot observe a quiet effect at all: it has
  no access to a witnessed store (S2), and it cannot see that the
  cycle's record was retired early (§8.1). A device that must read memory
  without a bus cycle declares a foreign access, and that memory then
  stops being witnessed. R149's open item O4, the order of the hook
  against the effects of one instant, is not decided here.
- **A third master costs the lookahead nothing.** For N > 2 main tests
  an inline effect against the own bound of every other toucher. For a
  covered quiet cycle that test goes (§3.2).

### 8.1 What a device sees of a transaction

S2 keeps a device away from the stores. It does not keep it away from
the caller's transaction record, and a lookahead retires that record
in the call. On main a hook is handed the whole board
(`DeviceEdges::board`), and so is the deadline query
(`Devices::next_change`). R-ADR8b's witness is scenario (x): a hook at
42 that latches whether the 68000's record is Granted reads Granted in
exact mode and Idle after a lookahead, without touching a store.

**D1. One view.** A device reads the transactions only through a
**device view**. This binds its hook (`change`), its deadline query
(`next_change`) and the operations it calls at a change edge (`ready`,
`hold_main`, `release_main`, `wake`). For each master the view holds
two things:

| the view shows | read from | why a lookahead cannot change it |
|---|---|---|
| **occupancy**: for each bus, its owner, its release, a hold and a TAS lock | the reservations | a reservation is made in the granting call, at the edges exact mode makes it, and is never shortened (G1). Retiring a record does not touch it |
| **the open wait**, if the master has one: the latched request, route and grant edge of a record that is Granted with an open timing | the record | an open wait has no effect edge, so no call retires it early (L1). Only `ready` closes it, and a device calls `ready` at a change edge |

Any other record shows as *no open wait*, whatever its phase: Idle,
Posted, Granted with a closed timing, Effected. The view has no phase,
no `seq`, no closed timing, no effect edge, no sample mark and no
result. `ready` aimed at a master without an open wait is refused, as
it is for an idle record on main.

The view also leaves out the rest of what the board keeps for a
master between its phases: the mode the scheduler stored for it and a
pin change it has scheduled. The mode is set by how the master's last
call stopped, and a call that took its result early goes on to a later
stop point than one that did not. For the same reason `wake` names
only a master of the device itself, which L7 keeps from looking ahead.
What a device reads of the lines it is wired to and of map bits does
not change: no storage routine writes either (S1).

**D2. The view does not see a retirement.** A lookahead moves one
thing earlier in host order: the retirement of a closed cycle, which
happens in the call and not at e. It moves no start, no `ready`, no
abandon and no hold (G5, L1), and occupancy and open waits are made of
nothing else. Over (g, e] exact mode has the record Granted with a
closed timing, then Effected, then Idle, and the fast run has it Idle
throughout. The view shows *no open wait* for each of these, and for
each the reservation made at g with its release. So a hook or a query
at any edge reads the same view in both modes. What orders a start
against a hook is the start bound, as on main. This ADR does not touch
it. The argument does not use the rule that allowed the completion, so
it holds for an inline completion under E1 as well.

**D3. The type enforces it, as it does S1.** `DeviceEdges::board` goes,
and `next_change` is handed the view where it was handed the board. One
function builds the view under the fast, exact and audit tables. The
hook of scenario (x) could not be written: the view has no phase to
latch. The fixture's FIFO stub keeps working, because the only record
it asks for is a Granted one with an open timing on the VDP data port,
which is an open wait.

**The other readers of a record.** Each was checked for the same leak
against main at `41f5f40`:

| reader | what it reads | can it tell a lookahead? |
|---|---|---|
| a device's hook and deadline query | on main, the whole board | yes, today. Closed by D1 |
| `ready` | the target master's record | no. It succeeds only on an open wait, and its refusal is the same for every other phase |
| `hold_main`, `release_main`, `main_free` | the reservations | no (G1) |
| `wake` | the stored mode of the master it names | not once it names only the device's own master (D1) |
| another master | nothing. A port answers `granted`, `cycle` and `finish` from its caller's record. A grant reads the reservations and the sources' frontiers | no |
| a target device (`Target::respond`, `sample`, `change`) | the request of the one cycle it is answering or applying | no. Its entry is `Other` and is never looked ahead |
| the loop: a master's source, the next pending effect, the stop cause | every record | it chooses the host order and a counter, which is what a lookahead changes. Neither reaches a device or a core, and the image at a cut does not depend on them (§7) |
| counters | written from records | no path back (§6) |
| observers and probes | events by value | no path back but a stop, which L6 covers (§6) |
| save, restore and the host's reads | every record, at a cut | no. The records at a cut are equal (§7) |
| the audit table | every record | it keeps the exact schedule and never looks ahead |

---

## 9. Scenarios the rule must forbid

Edges are in ticks. A 68000 clock is 21 and a Z80 clock is 45. Scenarios
(p) to (w) were added in revision 3. (p), (q), (r), (s), (w), (t) and
(u) are R-ADR8's witnesses for R1 to R5. (x) was added in revision 3.2
and is R-ADR8b's witness. (y) to (ab) were added in revision 3.3
(proposed) for the rule `Shared(m, b)`. The
[r3.3 disposition](#revision-33-disposition) goes through (p) to (x)
again under that rule.

(a) *A reset decided before the result* (L4, h3). A Z80 fetch from RAM
is granted at 0 with its effect at 90. The 68000 stands at 0 and starts
a write to the Z80 reset register: effect at 84, captured by the Z80 at
90. In exact mode the Z80 is at its result's stop point with `now` = 90
and decides first: it accepts, and the fetched byte is discarded. A
lookahead at 0 has already taken the byte and committed the fetch. With
h3 the horizon is F(68000) + 84 = 84, and 90 is refused. With the 68000
at 21 the horizon is 105 and the fetch looks ahead: the earliest capture
is then at 135.

(b) *A host reset inside the cycle* (L5, h2). A 68000 read is granted
at 42 with its effect at 126. A host reset is stamped 50 and captured at
63. In exact mode the decision at 126 comes before the result. A
lookahead that ignores the queue has loaded the register.

(c) *A cut inside the cycle* (L5, h1). Grant 2, effect 8, end 10, run
target 5: ADR-0002 §4.3's scenario. A lookahead that ignores the target
writes past the cut.

(d) *A map bit, and a line* (L2, S1). X writes an ownership bit that
Y's decode reads: grant 0, effect 84. Y stands at 10 and starts a cycle
at 20. Decode is live at the start and a map keeps no earlier value, so
with the write applied at the call Y decodes with a map from 64 ticks in
its future. A line is no better. Its receiving record keeps one previous
level. A master that the receiver does not influence leads it by any
distance (ADR-0002 §3.2), so it can write the line at 84 and again at
168 before the receiver samples at 45 and at 135. The record then holds
the level before 168 and has lost the level before 84. This is the
double change of ADR-0007 §3.

(e) *A device deadline* (L2, S1). A write reloads a timer whose
interrupt was published as far away. Applied early, it moves
`next_output_change` to an edge the other masters' bounds were not
computed with, and one of them has already passed it.

(f) *A dual-port register* (L3, C3). A 68000 write to a register that a
second CPU reaches over its own bus: effect at 84. The second CPU stands
at 10 and reads it with its effect at 24. Applied at the call, the read
sees a value from 60 ticks in its future. The register has an accessor
that does not hold the writer's bus, so no bus witnesses it and V4
refuses the rule `Witnessed`. The cycle is not covered. Scenario (u) is
why no weaker condition is offered.

(g) *The result before its sample* (L1). A Z80 write has its sample at
90 and its effect at 135. A port that answered `Done` at the grant would
hand the core its result first. The core's stream would then hold the
`Cycle` event before the `Seen` of the sample, and exact mode has them
the other way round. ADR-0007 §3 rule 1 stands: `cycle` never looks
ahead for a timing whose sample is before its effect. `finish` does,
after the sample.

(h) *An undecided capture* (L4). In Z80 clocks: an M1 is granted at
100, so T2 is 101 and the fetch's effect is at 102. `/RESET` is captured
at 101, and the decision is deferred to 102 (ADR-0004 §2.3). The core
stands at its result's stop point with `now` = 102. A `finish` that
looks ahead delivers the byte before a decision that must come first at
that stop point.

(i) *A capture in flight* (L4, h3). The 68000's write to the reset
register took effect at 105 and is applied. The Z80's capture at 135 is
a pending stage transition, so the Z80 is run with a bound of 135. It
starts a fetch at 45 whose effect is at 135. No change of the line is
still to come, so a horizon built from change floors alone allows it. In
exact mode the decision at 135 comes before the result. The stage
transition at 135 is what forbids the lookahead: 135 is not before it.

(j) *A hold inside the cycle* (L3, G1). A port that committed occupancy
at the effect, not at the grant, would let a DMA hold begin between g
and e in the fast run and not in the exact one.

(k) *Somebody else applies it* (L1, G4). A loop that drains X's pending
quiet effect when it is convenient, or a master Y that applies it on its
way to the bus, does so at a host moment at which X may still accept a
reset before e.

(l) *An abandoned record* (L1). The numbers of ADR-0007 §5, scenario
(k), in clocks of the master: X accepted a reset at 35 with a cycle
whose effect is at 38 and whose `end` is 40. The record is abandoned
and nobody will take its result. It is applied at 38 under E1 and
discarded.

(m) *A hook that counts calls* (§8). A device hook that latches "an
effect happened on this edge" sees every effect in exact mode and only
the general-path ones in fast mode.

(n) *A cost ratio* (L5, h2). A 68000's ratio halves its cycle at a host
event at 500, so its lead halves. A lead computed before 500 is used for
a grant after it. h2 caps every horizon at 500, where the leads are
computed again.

(o) *A stop behind a lookahead* (L6). With a breakpoint armed, the
68000's effect at 126 is looked ahead and the Z80 then raises a stop at
90. The pass is provisional and is replayed for every such stop.
Correct, and slow enough to make a debugger session crawl.

(p) *A cut between a sample and a refused result* (§4.1, G6). A Z80
write is granted at 0, with its sample at 90 and its effect at 135. The
run target is 100. Exact mode returns `Bound` after the sample: record
unmarked, mode Running. A fast batch with a step left calls `finish`,
which is early, and L5 refuses. A port that marks the sample before it
decides, or a scheduler that stores Waiting for the refusal, writes a
different image at 100, and the difference is in machine state. A
68000 read granted at 42 with its effect at 126 shows the mode alone.
After both records retire the traces agree, so only a comparison at
the cut finds it.

(q) *A hold in a bridge's tail* (L3, C1, C2, I1). A Z80 read through
the bank window is granted at 0. It holds the main bus to 168 and the
sound bus to 270, and its effect is at 135. A DMA hold may begin at
168. Revision 1 said every route to work RAM or ROM holds the main bus
to `end`; this one does not, and must not be made to. A rule that
extended the main-bus reservation to 270 to make the old sentence true
would move the hold by 102 ticks in both modes. A rule that looked this
cycle ahead on the strength of "it uses the main bus" would be right
here only because 135 is before 168: with the effect at 180 the same
words would let the hold's first beat read at 170 a value from 180. The
cycle also appears in the bridge's stream, which no single bus bit
orders. It does not look ahead (C1). A 68000 write whose effect and
release are both 84 is the tie: a hold or a bridged grant at 84 sees
the written value in both modes.

(r) *A line called storage, and a third observer* (L2, S1). The 68000
writes a target twice, with effects at 84 and 168. The target drives a
line that a third master samples at 135. Suppose its entry were treated
as quiet. Both writes are applied early. The receiving record keeps one
previous level, so it now holds the level before 168 and has lost the
level before 84. The third master's sample at 135 happens to read the
right value from "previous", and a sample at 45 would not. Lockstep on
the sample at 135 alone passes. Under S1 the entry cannot be written:
a storage routine has no line. If a later edit hands the routine the
board, the audit's drive site names the first drive, whatever the
levels were.

(s) *The fetch that writes a second object* (L2, footprint). A 68000
fetch from ROM, effect at 84, also latches the bus residue. A later
68000 read of a partly driven target, effect at 168, mixes the residue
into its data. Revision 1's Q3 said a quiet effect is seen only by a
later effect on the same target, which this fetch breaks. It is still
safe, for a reason Q3 did not give: the latch is read and written only
by the 68000's own effects, which the 68000's single record orders. So
the latch is in the footprint with the rule `Private`. Had a second
master's read consumed it, V3 would refuse that rule and the fetch
would not be quiet.

*(r3.3, proposed. The last sentence is replaced by:)* Where a hold
engine's beat consumes it, V3 refuses `Private` and V3a asks that the
beat hold the main bus. The latch is then `Shared(68000, main bus)`,
and the fetch is covered when it holds that bus too. Had a master
consumed it from a route that reserves no main bus, V3a would refuse
the rule, the latch would be `Open` and the fetch would not be quiet:
scenario (z).

(t) *A reset already on its way* (L4, c1). A device D drives X's
reset and publishes its next change at 200. Master W has a granted
write to D's reload register with its effect at 20, which will move
D's change to 30. X's result is due at 40. W's frontier is 20 and its
lead from a new grant is 84. Revision 1's floor took the least of 200
and 104 and allowed 40. Exact mode captures the reset at 30. The write
at 20 is a scheduled change of a member of Dep(a), so c1 puts the
floor at 20 and the result waits. After it is applied D publishes 30
and the floor is 30.

(u) *A start that arrives late in a stream* (§3.4). Two masters reach
one latch over different buses. X looks ahead to 80. The peer starts on
its own bus at 20, with its effect at 100. No peer effect precedes 80.
The latch's stream now reads application at 80, then start at 20. And
a peer that only reads has no lead to a change at all, while its read
at 30 would see the value from 80. This is why the uncovered form is
withdrawn.

(v) *A master with a hook* (L7). A hold engine's beat is granted at
100 with its effect at 102. Taking the word at the grant moves the
engine to its next state, and the edge it publishes for its release,
before 102. A device hook called at 101 for another source's change
reads the engine in a state exact mode reaches one tick later.

(w) *A device that touches memory without a cycle* (L2, S2). A device
hook at 60 reads, or writes, a work RAM word that a 68000 write granted
at 0 changes at 84. With the write looked ahead the hook reads a value
from its future; with the hook writing, the looked-ahead sample at 84
missed it. The hook holds no bus, so nothing orders it against the
cycle. Under S2 the hook has no path to the store. If it declares a
foreign access, work RAM is no longer witnessed and no cycle on it
looks ahead.

(x) *A hook that reads the caller's record* (L7, G8, D1). A 68000 read
of work RAM is granted at 0 with its effect at 84. No reset and no
host event is pending, and the cut is after 84. A device has a
scheduled edge at 42, where its hook latches whether the 68000's
record is Granted. In exact mode it is. In fast mode the read was
looked ahead at 0 and its record retired, so the hook reads Idle. The
hook touched no store and the main bus is reserved to 84 in both runs,
so S2 and the door have nothing to report, and the latched bit is in
the image at the cut. The same hook at 84 would tell Effected from
Idle. A deadline query that published the record's effect edge plus
one would publish 85 in one mode and nothing in the other. Under D1
none of the three can be written. The view shows this cycle as the
reservation it made, the main bus owned by the 68000 to 84, which is
the same in both runs.

(y) *A hold engine at the residue* (r3.3; L3, C2, C3, G1). A 68000
fetch from ROM is granted at 0 with its effect and its release at 84.
A DMA hold is requested at 40 and begins at 84. Its first beat reads a
source word that nothing drives and takes the residue. With the fetch
looked ahead at 0, the latch already holds the word of 84 when the
hold is requested. The beat still reads that word in both modes,
because the hold could not begin before the release and a beat is
granted only inside a hold. A port that committed occupancy at the
effect and not at the grant (M11) would let the hold begin at 40: the
beat at 60 then reads, in the fast run, a word the exact run latches
24 ticks later, and the two beat streams differ in their data. The
tie is the hold at exactly 84: the change comes first in both modes.

(z) *A second master off the bus* (r3.3; V3a). Suppose a Z80 read of
its own address space consumed the residue, on the sound bus alone:
grant 0, effect 135. A 68000 fetch on the main bus is granted at 84
with its effect at 168 and is looked ahead at 84, before the loop has
reached 135. Nothing orders the two: they hold different buses. The
Z80's read at 135 then takes the word latched for 168, 33 ticks in
its future. The Z80 is neither m nor a holder of the main bus on that route, so
V3a refuses `Shared(68000, main bus)`, the latch is `Open` and no
fetch looks ahead. On main the Z80's partly driven reads take a
constant and never name the latch.

(aa) *The other side looks ahead* (r3.3; C3). The latch is
`Shared(68000, main bus)`. A master W other than the 68000 holds the
main bus from 0 to 168 for a cycle whose effect at 135 reads the
latch, and W is a CPU core, so L7 does not stop it. The 68000 has a
cycle into the Z80 aperture, on the sound bus alone, granted at 21
with its effect at 126, and that effect writes the latch. If W looked
ahead at 0 it would read the latch before the write of 126. Exact
mode applies 126 first. Both accesses are legal under the rule, and
only W's lookahead is wrong: the bus W holds does not order it against
an effect of m on another bus. C3 therefore covers a shared object
only for the caller m. On main no such W exists: the only other
accessor is a hold engine's beat. The case is in the rule so that the
next board cannot fall into it.

(ab) *The owner's cycle on another bus looks ahead* (r3.3; C3). The
mirror of (aa). A hold stands on the main bus and a beat with its
effect at 60 reads the latch. A 68000 cycle into the aperture, sound
bus alone, is granted at 0 with its effect at 105 and writes the
latch. Looked ahead at 0, the beat at 60 reads a word from 45 ticks in
its future. The caller is m, but the bus of its C1 is not b. On main
this cycle fails C1 as well, because it is in the bridge's stream, and
a 68000 is not granted an aperture cycle while a hold stands
(`earliest` in the merged scheduler). Neither fact is what the rule
relies on.

---

## 10. Tests

Each runs fast against exact on every composition it applies to, under
ascending and descending rank, and in the split plans of ADR-0004 §13.
They are added to ADR-0002 §11. A test names the mutant it must kill. A
mutant is one edit to the composition, as in R149. Tests 16 to 19 and
the parts marked r3 answer R-ADR8. Test 20 answers R-ADR8b. Test 21
and the parts marked r3.3 belong to the proposed amendment and bind
its landing PR (§11.3), not K1 or K2.

1. **The existing suites, with the lookahead on.** Every lockstep test
   on main, ZEXDOC and ZEXALL in the composition, both CPU corpora in
   all three plans, the oracle traces. No expected result changes. The
   split-independent counters are equal to their baselines.
2. **Reset sweep.** The 68000 writes the Z80 reset register while the
   Z80 runs fetches, reads and writes from RAM. The write's start is
   swept over the 315 ticks of the two clocks' common period. The test
   asserts, by the `lookahead` counter, that some alignment looks ahead
   and some refuses. Kills M1, M2.
3. **Host reset at every tick** across one 68000 cycle and one Z80
   cycle, from one tick before the grant to one after the `end`. Kills
   M3.
4. **Capture in flight**: scenario (i), and the same with the stage
   transition on the effect's edge. Kills M4.
5. **Undecided capture**: scenario (h); a 68000 inside its own `RESET`
   pulse with an external reset asserted; a master ahead of its pulse
   (ADR-0007 §5, scenario k). Kills M5.
6. **Cuts, images and split invariance** (r3: the image, not only the
   continuation). A cut at every tick across one cycle of each timing
   shape: a 68000 read, a Z80 fetch, a Z80 write (sample before
   effect). At each cut, three runs: exact, fast with a step budget of
   one, fast with a large budget. Asserted **at the cut**: the three
   images are byte-equal and hash-equal. Then each image is restored
   into a fresh instance in both directions (written by fast and
   continued by exact, and the reverse) and the continuation equals the
   uninterrupted run. Repeated with a reset of that master asserted and
   its capture undecided at the cut, and with a host reset pending
   after it. The hashes at these cuts are pinned on the tree before
   K2's engine edit and must be reproduced after it. Random bounds and
   random run targets give identical streams, hashes and
   split-independent counters. Kills M6, M17.
7. **A mislabelled table must fail** (r3).
   - **7a, at construction.** One table mutant at a time, each refused
     by §2.5 with the entry and the rule named: the bus-request
     register, the reset register, the Z80 bank register and a VDP port
     given the class `Store` (V2: each names a line, a map bit, a device
     or a latch that feeds one); a latch
     that the Z80 reaches over the sound bus declared `Witnessed` by
     the main bus (V4, by the route sweep); the residue latch declared
     `Private` while a second master's entry names it (V3); work RAM
     declared `Witnessed` while a device lists a foreign access to it
     (V3); a bridge timing whose main-bus release precedes its effect
     (V5). And S3's claim, tested: the reset register entered as `Store`
     over a latch whose feed into the reset line is also left out of the
     table. The composition builds, fast and exact agree, and the
     existing tests of that register fail in both.
   - **7b, a driver behind the routine.** On the three-master fixture,
     a test build hands one storage routine a back door through which
     its write also drives a line: the target of scenario (r), written
     at 84 and at 168, with a third master sampling the line. Under the
     audit table the run fails at the first drive, and the error names
     the line, the entry and edge 84. This is asserted with the sampler
     at 135 only, where fast and exact read the same level and lockstep
     alone passes. With a second sample at 45 lockstep fails too.
   - **7c, a hook at the store.** On the same fixture a device hook
     reads, and in a second case writes, a work RAM word at 60 while a
     68000 write granted at 0 changes it at 84 (scenario w). Declared
     as a foreign access: the composition is valid, work RAM is `Open`
     and the `lookahead` counter for cycles on it is zero. Undeclared:
     the access is refused in every build, and the audit names the hook
     and edge 60 whatever the value read.

   Kills M7, M8, M19, M20.
8. **Audit, positive.** The whole suite under the audit table reports
   no failure at any site of §6.
9. **Edge order.** A bus-request change on each side of a Z80 write's
   sample and exactly on it, with the effect looked ahead in `finish`.
   The per-master stream has `Seen` before `Cycle`. Kills M9, M10.
10. **Third master.** The DMA alignment sweep and the FIFO test on main
    with the lookahead on: no reservation overlaps a hold, the hold
    begins at the same edge fast and exact, a Z80 looks ahead on its
    RAM while the 68000 waits on the FIFO, and a Z80 bridge request
    stays posted behind that wait (R149, O8). A hold engine's beat
    never completes in its granting call: the stub's panic on an inline
    `Done` stays and is the oracle. A stub device whose hook counts its
    calls must fail. Kills M11, M12, M23 and R149's N6 as before.
11. **Counters.** The `lookahead` counter is non-zero on the both-CPUs
    manifest. The new baselines are pinned. `Play` and `Inspect` over
    the fast table make the same entries.
12. **The gate at the result.** In the rig: both corpora in all three
    plans, unchanged. The every-stop-point plan still saves and restores
    at the result's stop point. An early `Pending` spends no unit,
    marks no sample, consumes no scripted refusal of the test bus and
    returns `Bound`; the image before and after the call is equal.
    Kills M13, M17.
13. *Withdrawn with §3.4.*
14. **Stops.** With a stopping probe armed the `lookahead` counter is
    zero. The cut time found is equal under the fast and the exact table.
15. **Overclock.** A ratio that brings a lead to its one-clock floor,
    at every remainder of the cost accumulator. A cost-ratio event
    inside a looked-ahead cycle: scenario (n). At 1/1 the result is
    bit-identical to a build without the feature. Kills M22.
16. **The bridge's two ends** (r3). Scenario (q). A hold request swept
    across a bridged Z80 read from its grant to its `end`: the hold
    begins at the main-bus release in fast and exact, under both ranks,
    and the reservation streams are equal. The bridged cycle is never
    counted in `lookahead`. A 68000 write whose effect equals its
    release, with a hold and with a bridged grant on that edge: sample,
    change and start keep one order in both modes. Kills M18.
17. **A change already granted** (r3). Scenario (t) on the three-master
    fixture, with a stub device that drives a master's reset and a
    reload register: the reload granted before the receiver is entered;
    the device's own published change; a capture on the result's edge.
    On the Mega Drive: a 68000 write to the reset register granted and
    unapplied when the Z80 is entered. Kills M21.
18. **The route sweep** (r3). The decoder is run over every master,
    cycle kind, address class and map state (every bank value, both
    states of each select). Every route to an entry that names a
    witnessed object reserves its witness. Every aliasing window
    reaches the object it is declared to reach. Kills M8.
19. **I1 at every grant** (r3). Over the whole suite, in every build:
    each reservation's release is at or after its cycle's effect. A
    device response that breaks it is refused.
20. **A device at the caller's record** (r3.2). Scenario (x) on the
    three-master fixture, with a stub device that has a scheduled edge
    and keeps what it reads in its own state, which is in the image.
    - **20a, the view.** The 68000 read of scenario (x), with nothing
      pending that refuses the lookahead. The device's edge is swept
      over every tick from the read's grant to one after its `end`, so
      the grant, 42 and 84 are among them, under both ranks. At its
      edge the hook stores the whole view of the 68000 (the occupancy
      of both buses and the open wait), and its deadline query is
      computed from the view. Fast against exact,
      the stored values, the device's published edges and the image at
      a cut after the cycle are equal. The `lookahead` counter of the
      fast run counts this read, so the test cannot pass by never
      looking ahead. `ready` aimed at the 68000 at 42 is refused in
      both modes.
    - **20b, the back door.** A test build hands the device the record
      itself, which is the access main gives it today. Three devices:
      the hook of scenario (x) at 42, the same hook at 84, and a
      deadline query that publishes the record's effect edge plus one.
      Each must make fast and exact differ at the cut, in the device's
      state or in the edges it published.
    - **20c, the open wait is still seen.** Test 10's FIFO test with
      the stub's readiness written on the view. The 68000's open wait
      on the VDP data port is found and readied at the same edge fast
      and exact, while the Z80 looks ahead on its own RAM. No
      looked-ahead Z80 cycle ever shows as an open wait.

    Kills M24, M25.
21. **A hold engine at the residue** (r3.3, proposed). Scenario (y)
    on the three-master fixture. The DMA stub's beats read an address
    that nothing drives while the 68000 runs from ROM, with the hold
    request swept across the 68000's cycles as in test 10's DMA sweep,
    so that a request falls on every tick from one fetch's grant to
    one after its release.
    - **21a, lockstep.** Fast against exact and under the audit table,
      both ranks: equal streams, the data of every beat included, and
      equal hashes. The beats read more than eight distinct words, so
      a constant residue cannot pass. The 68000's `lookahead` counter
      is above zero, and so is its count of fetches completed in the
      call, so the test cannot pass by never looking ahead. Also supply a
      partly driven word on the mapper/device path. For example, with
      residue `0xa53c`, data `0x12ef` and mask `0xff00`, require
      `0x123c` in the beat stream and a residue read at its effect in
      audit. Check the door with an injected missing witness on that
      access even when the undriven lane already equals the latch.
    - **21b, the cut.** Test 6's three runs (exact, fast with a step
      budget of one, fast with a large budget) at every tick across
      one ROM fetch on this fixture, with the hold requested inside
      it: byte-equal images at the cut, restored both ways. Include a cut
      strictly after the fetch effect and before the first source effect.
      Require a successful fetch lookahead in the large-budget run at
      this cut, then compare the restored beat, status and subsequent
      image against uninterrupted execution. Test 6 has
      no fetch shape beside a hold engine, because before this
      revision none looked ahead there.
    - **21c, the view.** Test 20a with a ROM fetch as the cycle and
      the hold engine present: the device's stored view and published
      edges are equal fast and exact at every tick, and the fetch is
      counted in `lookahead`.
    - **21d, the off-bus accessor.** A test table in which a Z80 local
      read names the latch, scenario (z): refused when the composition
      is built, with V3a and the entry named. And a unit assertion on
      the table's own entries: a 68000 cycle into the aperture that
      names the latch is not covered, and no entry of a master other
      than the 68000 is covered on it. Exercise each half of C3 with
      C1 and C2 satisfied and every other footprint object admissible.
      Use the real coverage predicate with a synthetic single-bus
      route/caller if needed. The aperture already fails the bridge
      stream test, and the hold engine already fails L7. Neither veto
      can serve as the assertion on C3. Include a passing owner-on-b
      control. Mutate each conjunct separately.

    Kills M26, M27, and M11 a second time.

Three earlier tests gain a case when the amendment lands, because it
makes a 68000 fetch eligible on a composition where the tests could
not see one: test 2 and test 17 take a ROM fetch as the result that
the reset floor must refuse (on the fixture, with the stub device that
drives a master's reset), and test 14 asserts a zero `lookahead` count
with a stopping probe armed on a run whose fetches do look ahead
without it.

| mutant | the edit | killed by |
|---|---|---|
| M1 | the Z80's horizon ignores the 68000 | 2 |
| M2 | a lead one clock too long | 2 |
| M3 | the horizon ignores the host queue | 3 |
| M4 | the horizon ignores a pending stage transition | 4 |
| M5 | a lookahead with an undecided capture | 5 |
| M6 | the horizon ignores the run target | 6 |
| M7 | an `Other` entry given a storage class (four cases) | 7a |
| M8 | an object declared witnessed by a bus one of its routes does not reserve | 7a, 18 |
| M9 | `cycle` answers `Done` with a sample owed before the effect | 9 |
| M10 | `finish` looks ahead before the in-cycle sample is taken | 9 |
| M11 | occupancy committed at the effect | 10 |
| M12 | a lookahead of an abandoned record, or by the loop | 5, 10 |
| M13 | an engine calls `finish` with a decision pending and not due | 5, 12 |
| M14 | *withdrawn with §3.4* | |
| M15 | a looked-ahead effect is not counted, or its `Apply` pair is out of order | 1, 11 |
| M16 | the bound rises with the horizon: a start or a sample at or after `until` | 2, 9 |
| M17 | an early refusal marks the sample, or is stored as Waiting | 6, 12 |
| M18 | a bridged cycle looks ahead; or the main-bus reservation of a bridged cycle is extended to `end` | 16 |
| M19 | a storage routine is handed the board and drives a line | 7b |
| M20 | a device hook reaches a witnessed store outside the door | 7c |
| M21 | the floor ignores a granted, unapplied write to a dependency | 17 |
| M22 | a lead taken from the nominal length under a cost ratio | 15 |
| M23 | a master with a device hook looks ahead | 10 |
| M24 | a device hook or a deadline query is handed a record, a stored mode or the board | 20b |
| M25 | the device view shows something of a closed cycle: its phase, its `seq` or its effect edge | 20a |
| M26 *(r3.3)* | a `Shared` object named by another master's entry on a route that does not reserve the bus | 21d, by the sweep; 7a |
| M27 *(r3.3)* | a `Shared` object covers a cycle of its master on another bus, or a cycle of another master that holds the bus | 21d, by the unit assertion. On main no run reaches either case, scenarios (aa) and (ab) say why, so lockstep cannot kill it and the assertion is its only killer |

M11 (occupancy committed at the effect) gains test 21a as a second
killer: a hold that begins inside a looked-ahead fetch reads a residue
from its future. R-K12 did not run M11 against the prototype. The PR
that lands the amendment must.

A mutant that survives is a finding, as in R149. An equivalent mutant is
recorded with the reason it is equivalent on this board.

---

## 11. What code must change

No file below was edited by this ADR. prior discussion is on main. No
implementation code is given here.

### 11.1 Files

| crate or tool | files | change |
|---|---|---|
| `top-core` | `src/md/mod.rs` | `ResourceTable` gains the objects with their access rules and foreign accessors, the entries with their classes and footprints, the drives and reschedules relation, and per master the sources of each asynchronous input with their leads. The validation V1 to V6 (§2.5), constant where the table is. All of it joins the table fingerprint as the touch sets do |
| `top-core` | `src/md/board.rs` | the memories and the residue latch move behind one storage routine (S1, S2): `read` and `change` call it for storage entries and keep their present code for the rest. The routine is the only holder of the stores during a run, so `DeviceEdges::board` no longer exposes them. The foreign-access door. The audit sites of §6: the door, the drive sites, the decode inputs, the deadlines |
| `top-core` | `src/md/scheduler.rs` | the horizon with c1 and c2, computed with the bound at each entry; I1 checked at grant beside the timing's validity; `inline_target` keeps main's E1 list and the lookahead reads the table; the lookahead test (L1 to L7) in `cycle` for timings whose result comes first; in `finish`, the due and early cases of §4.1, with the sample mark set only on a due call or a lookahead; no lookahead under the exact or audit table, with a stopping probe armed, or for a master above the Z80; the `lookahead` counter |
| `top-core` | `src/exec.rs` | `MasterCounters::lookahead`; the stop-cause doc; `AuditError` gains the access-site variants |
| `top-core` | `src/md/scheduler.rs` (`Devices`) | the doc of `change`: edge-insensitive (§8); a device's foreign accesses and least response distance as associated constants; the device view (§8.1): `DeviceEdges::board` is removed, `DeviceEdges` and `next_change` hand out the view, built by one function from the reservations and the open waits |
| `top-bus` | `src/lib.rs`, `src/record.rs` | docs of `Bus::finish`, `Bus::until` and `Master::run` for §4.1. No signature changes. The record's transitions are unchanged: the port simply does not call `mark_sample_taken` on a refused early call |
| `top-m68000`, `top-z80` | `src/engine.rs`, `actions.txt` | at the result's stop point of a closed cycle the engine calls `finish` at or after the bound too, and returns `Bound` on `Pending` there; the decision comes first. No state changes |
| `top-vectors` | `src/test_bus.rs`, `src/rig.rs`, `src/toy.rs` | §11.2, K2 |
| `tools/md-bench` | `src/main.rs` | print the `lookahead` counter with the others |
| `../../crates/top-core/src/md/board.rs` | the resource table | the objects with their access rules, the entries with their classes; a note at "one compound transaction with two ends" that the effect lies inside both reservations (I1) |
| `top-time`, `top-state` | | none |

### 11.2 Landing order, with the fixtures and test buses

R-ADR8 (R6) found that revision 1's plan named the product code and
not the test code that pins today's behaviour. Each step now lists
both.

| step | lands together | fixture and test-bus work | gate |
|---|---|---|---|
| K0 | this ADR and its independent review | | documentation checks |
| K1 | the table, its validation, the storage routine and the door, the device view, I1, the horizon, the lookahead in `cycle` for timings whose result comes first, the audit sites, the counter. No engine changes | see K1 below | tests 1 to 5, 6 for result-first shapes, 7, 8, 10, 11, 14 to 20; R149's gates (CPU corpora, ZEXDOC and ZEXALL, MD integration tests, oracle traces unchanged); instruction counts |
| K2 | §4: both engines, the rig and its buses, the lookahead in `finish` | see K2 below | tests 6 (all shapes), 9 and 12; **every K1 gate again on the combined tree**; both corpora in all three plans; regenerated locks and the trusted-base check |

**K1, test code** (`crates/top-core/tests/support/scheduler.rs`,
`tests/md.rs`):

- *The DMA stub's panic stays.* `DmaStub::beat` panics on an inline
  `Done` ("the stub's beats are deferred"). Revision 1 made a beat
  eligible, which made gate 10 require exactly the path that panics.
  Under L7 a beat never completes in its granting call, so the panic is
  correct and becomes the oracle for M23. The stub is not taught an
  inline path. (If hold engines are enabled later, §14 says what the
  stub then needs.)
- *The stub answers to S2 and D1.* On main it reads the board through
  `DeviceEdges::board` for records, reservations and the bus-request
  line. Revision 3 kept all three, and R-ADR8b showed that the first
  is the leak. In K1 the stub is handed the device view. `fifo_ready`
  reads the open wait: it already asks for a Granted record with an
  open timing on the VDP data port, so its predicate does not change.
  `dma_change` and `hold_main` read occupancy. The bus-request line is
  reached as before. The stub gains nothing that reaches a store or a
  closed record.
- *New stub parts on the three-master fixture:* a line-driving target
  with a third sampler and the test-only back door (7b); a hook with a
  declared and an undeclared foreign access (7c); a device that drives
  a master's reset, with a reload register (17); a hold request that
  can be aimed into a bridge's tail (16); a device with a scheduled
  edge that stores the view, and its three back-door variants (20).
- *The pinned fast-table fingerprint* (`0x23f0_e386_7829_9caa` in the
  counters test) changes, because the table gains columns. It is
  re-pinned in this PR with this ADR as the reason. The exact and audit
  tables' fingerprints change with it.
- *The pinned counters.* `inline_completions`, `scheduler_entries` and
  `stops` change for both CPUs. `cycles`, `grants`, `posts` and
  `refusals` by cause must not, and the test says so separately so that
  a re-pin cannot hide a change in them.
- *The pinned image hashes of test 6* are recorded in this step, for
  the three shapes, so that K2 has something to reproduce.

**K2, test code:**

- *Generated locks.* CI regenerates the tables and compares
  `actions.lock`, `continuations.lock` and `schemas/*.lock`, and checks
  action revisions against the trusted base. The engine edit changes
  each CPU's behaviour digest in `actions.lock`, and `actions.txt`
  records the new `behaviour_rev` with its same-continuation reason.
  `continuations.lock` and `schemas/*.lock` must come out unchanged. The
  reason is written only after test 6 reproduces K1's pinned hashes:
  that reproduction is the evidence for "same continuation".
- *Every bus that keeps a result between calls is audited for early
  calls.* The rule each must meet: an early `Pending` changes nothing,
  and `Done` is answered only for a result the bus would hand over at
  that host moment anyway.

  | bus or master | where | what K2 does |
  |---|---|---|
  | `TestBus` | `top-vectors/src/test_bus.rs` | `finish` marks the sample and decrements its scripted `pending` count before it decides. Both move after the classification: an early call that is refused does neither. It answers `Done` only for an effect applied before the bound it enforces |
  | `Scripted`, `BusContender` | `top-vectors/src/toy.rs`, `rig.rs` | masters. They follow §4.1 or keep calling under the bound, which is conforming |
  | `LateBerr` | `top-m68000/tests/engine.rs` | `finish` hands back its grant unconditionally and `until()` is unbounded, so with K2 an early call can receive the bus error at or after the run limit. The bus is given the limit it runs under and answers an early call `Pending`; the test asserts the fault frame is the same |
  | `OpenWait` | same file | open waits are outside §4.1. Checked that it is never called early |
  | `Pins` | same file | completes in `cycle`. Unaffected, and asserted so |
  | `FuzzBus` (two) | `top-m68000/tests/fuzz.rs`, `top-z80/tests/fuzz.rs` | the save and restore points of each seed are compared before and after the engine edit. A bus that retains a result enforces the limit |
  | `BenchBus` | `top-vectors/examples/m68000/bench.rs` | not a gate. Rebuilt and run once |
  | `DmaStub` as a master | `top-core/tests/support/scheduler.rs` | calls `finish` only when entered at its effect. Unchanged |

- *The K1 gates are rerun on the K2 tree*, because K2 changes which
  cycles look ahead and so which paths tests 2 to 8 and 14 to 20
  exercise. K2 adds the cycles whose sample comes before their effect,
  so 20a is then also run on a Z80 write to its own RAM.

K1 needs no engine edit and takes most of the gain (§12). reference 163's fix 1
(a dormant master is free) is independent of every step. Its fix 3 (an
inline port path without the record) should follow K1, because K1 makes
the inline cycle the common case.

Revision 1's step K3, the uncovered form, is withdrawn with §3.4.

### 11.3 Revision 3.3: the shared residue

K1 and K2 are merged (prior discussion, `2420591`). The amendment lands as one
small PR after its review, step **K3a**. The name K3 stays withdrawn.
| crate or tool | files | change |
|---|---|---|
| `top-core` | `src/md/effects.rs` | `Access` gains `Shared(master, bus)`. `Object::access` gives the residue `Private(68000)` without a hold engine and `Shared(68000, main bus)` with one, where it gives `Open` today. `Entry::covered` accepts a shared object when the caller is the master and the route uses the bus. `Entry::validate` gains V3a: an entry of another master that names a shared object must be on a route that reserves the bus, including the final DMA routes and possible residue reads of non-storage entries. At the K1/K2 baseline the sweep calls `Map::route` before the engine rewrite and F1 names the latch on storage ROM entries only. The fingerprint covers the new rule |
| `top-core` | `src/md/scheduler.rs` | the shortcut in `can_look_ahead` that refuses a 68000 fetch beside a third master goes, with its unit assertion: the table no longer refuses it. The audit door accepts, for a shared object, an accessor that is the master or holds the bus at that edge, and reports any other |
| `top-core` | `src/md/board.rs` | check the actual residue access against the arbiter and record the DMA reader even for a floating or mapper-supplied response with no storage entry. A trace from the declared footprint alone misses this path |
| `top-core` | `tests/support/scheduler.rs`, `tests/md.rs` | test 21 with its four parts; the DMA stub reads an address that nothing drives; the added cases of tests 2, 14 and 17. The pinned fast-table fingerprint and the pinned counters (`inline_completions`, `scheduler_entries`, `stops`, `lookahead`) change and are re-pinned with this revision as the reason. `cycles`, `grants`, `posts` and `refusals` by cause must not change, asserted separately as in K1 |
| `../../crates/top-core/src/md/board.rs` | the access-rule table | the residue row: "Private on the CPU-only board. Shared between the 68000 and the main bus where VDP source DMA can merge it into a partly driven word" |
| `top-bus`, `top-m68000`, `top-z80`, `top-vectors`, `top-time`, `top-state` | | none. No engine edit, no lock changes, no image change |

**Gate for K3a.** Every K1 and K2 gate on the combined tree: the
workspace tests, both vector corpora in all three plans, ZEXDOC and
ZEXALL on the composed machine, the assembled-cartridge test, the
oracle traces, `top-run` digests and exported SRAM byte-identical to
main on the four cartridges of R-K12, the four bench state hashes, the
locks and the trusted-base check. Then test 21, M26, M27 and M11
against it, and the instruction counts of §12.1 measured on the
branch, replacing the `prototype` column. ZEX and the corpora were
not run on the prototype, so this gate is the first time they see the
rule.

prior discussion cached the eligibility verdict per grant before K3a. K3a
uses that cached verdict for the shared residue.

---

## 12. Expected saving

Nothing below is measured on an implementation.

**The model.** A script of about a hundred lines replays the phases of
R149's both-CPUs workload (`ADDQ.W #1,$FF0000` / `BRA.S` against
`INC (HL)` / `JR`) through the loop of prior discussion: least own bound first,
the bound from the other master and the next pending effect, a change
pass per pending effect. It counts passes and nothing else. It was
scratch and is not in the repository. Against R149's counters it gives
3.49 million entries per emulated second (measured 3.62), 1.49 and 0.78
million `EffectWait` stops (measured 1.51 and 0.78) and 16.8% of 68000
cycles inline (measured 14.7%).

| per emulated second, millions | today | K1 | K1 + K2 |
|---|---:|---:|---:|
| scheduler entries | 3.49 | 3.18 | 3.18 |
| change passes | 2.27 | 0.49 | 0.02 |
| loop passes, total | 5.76 | 3.67 | 3.20 |
| 68000 cycles completed in the call, of 1.79 | 0.30 | 1.79 | 1.79 |
| Z80 cycles completed in the call, of 0.78 | 0.00 | 0.29 | 0.76 |

**Reading.** Entries fall by 9%, not by 63%: the start bound still makes
the two CPUs alternate about once per phase. Loop passes fall by 44%,
because nearly every change pass goes. And every cycle that completes in
the call saves the engine one stop point and one re-entry at the result.

**Does revision 3 change the table?** The model was not run again; the
script no longer exists. It does not need to be, for this workload,
and the reason can be checked against the rule:

- every 68000 cycle of the workload is a ROM fetch or a work RAM read
  or write on the main bus alone. Each is a storage entry, covered by
  the main bus. The fetch's residue latch is private (§9, s). Had the
  residue forced fetches onto the general path, five of the 68000's
  seven cycles per iteration would have been lost; it does not;
- every Z80 cycle of the workload is a fetch, read or write of its own
  RAM on the sound bus alone;
- neither CPU writes the reset register, so c1 adds no clip and the
  two horizons are the ones revision 1 used;
- a refused early call returns `Bound` where revision 1 returned
  `Blocked`. The master is entered again at e either way: one entry in
  both countings.

So the three columns stand. What revision 3 removed is outside this
workload: bridged cycles, device targets, hold-engine beats and the
dual-port form.

**The estimate.** R149 puts 0.164 host s on the scheduler loop and
0.083 on the engines' excess over running alone.

- The loop: 44% fewer passes. If a pass costs the same whatever it
  does, 0.07. A change pass builds and applies an effect for every
  master and an entry pass runs a core, so this is a guess within
  about 0.05 to 0.08.
- The engines: the result's stop point goes for nearly every cycle
  (2.55 of 2.57 million complete in the call, against 0.30 today). The
  re-entries do not go. A third to a half of the excess: 0.03 to 0.04.
- The port: the inline path skips the record's wait. The horizon adds
  a compare, c1 adds one more per other master per entry, and I1 adds
  one per reserved bus per grant. About 0.01 either way.

**Total, on R149's workload: 0.10 to 0.13 host seconds per emulated
second, with the lower end more likely**, from 0.567 to about 0.45. K1
alone is about 0.08 to 0.10. Unchanged from revision 1.

**For other software the figure is a ceiling, and revision 3 lowers
what sits under it.** The saving is in proportion to the cycles that
complete in the call. Of the 2.25 million the model gains, 1.49 are
68000 cycles and 0.76 are Z80 cycles, so about two thirds of the
saving (0.07 to 0.09) comes from the 68000 and one third (0.03 to
0.04) from the Z80. R149's Z80 loop touches only its own RAM. A sound
driver also writes the YM2612 and reads samples through the bank
window, and revision 3 makes neither eligible (revision 1 would have
looked a bridged read ahead, and left the YM2612 to its spec). In the
worst case every Z80 read and write is one of those and only its
fetches look ahead: 0.29 of 0.76 million, which leaves about 0.01 to
0.02 of the Z80's third and a total of 0.08 to 0.10. So **for
software with a real sound driver the range is 0.08 to 0.13**, and
where in it a title falls depends on a share of Z80 cycles that is not
measured here. No single number is offered. The 68000's two thirds
is less exposed: its cycles to the VDP ports, the I/O area and the Z80
area were never eligible, and they are a small share of a game's
cycles next to ROM and work RAM.

During a DMA hold the 68000 is stopped and the hold engine does not
look ahead, so the saving there is the Z80's alone.

**Against the target of reference 163.** With fix 1 a third, idle master costs
what two cost: 0.57. With this ADR: about 0.45 on the synthetic
workload, and up to about 0.49 on a driver-heavy one. Fix 3 is then
worth more than R149 estimated, since nearly every cycle is inline. The
target of 0.35 is not reached by fixes 1 and 2 alone. What remains is
the 3.2 million entries, and only a rule for starts (R149's P4) removes
those.

**How to measure.** Host instruction counts through `perf_event_open`
and the `SIGPROF` sampler, as R149 did. Wall time on the shared runner
cannot gate a change of this size. The deterministic check is the
table above: the entries and the `lookahead` counter of the both-CPUs
manifest should land near the model's columns. A second manifest with
a Z80 loop that writes the YM2612 and reads through the bank window
should be added with K1, so that the lower figure is measured and not
argued.

### 12.1 Measurements on K1, K2 and K3a

Added in revision 3.3. Everything above this heading is the forecast
as revisions 1 to 3.2 made it. This section is what R-K12 measured.
Host instructions are `perf_event_open` counts in user mode over
emulated seconds 1 to 4 in `Play`, pinned to one CPU, and repeated to
the last digit. Wall times are medians of nine on a loaded host and
carry several percent of noise. `full` is the cartridge workload with
VDP traffic and a DMA master, `ordinary` the same machine without
device traffic, `both` the two-master island of R149, and
`both-three` is `both` with a dormant third master.

**The forecast held where the residue is `Private`, and missed where
it is not.** On `both`, K1 and K2 complete 1.771 of 1.771 million
68000 cycles and 0.722 of 0.778 million Z80 cycles in their call,
against the model's 1.79 and 0.76. Entries fall from 3.62 to 3.34
million, where the model said 3.49 to 3.18. Instructions fall 16.0%
and the wall time from 0.566 to 0.485 (`R-K12`). §12's range of 0.10
to 0.13 was for this workload and is met at its lower end.

On the full machine the latch is `Open`, and this is what the accepted
text costs there (`R-K12`):

| millions per emulated second, `full`, as merged | 68000 | Z80 |
|---|---:|---:|
| bus cycles | 1.843 | 1.089 |
| a device target, never eligible | 0.291 | 0.156 |
| storage on one bus | 1.552 | 0.934 |
| refused: the residue is `Open` | 1.420 | |
| refused: everything else together | 0 | 0.055 |
| taken | 0.133 | 0.878 |

K3a was measured against main at `28cb358` (includes prior discussion) on
x86-64 Linux. Both runs use the same release `md-bench` workloads,
pinned to one CPU, with one emulated second of warmup and three
measured seconds in `Play`. The PMU counts user-space retired
instructions. The 1 kHz `SIGPROF` figures are medians of three
alternating runs of each variant.

| Metric | `full` before | `full` K3a | `ordinary` before | `ordinary` K3a |
|---|---:|---:|---:|---:|
| Host instructions per emulated second | 12.063 G | 10.368 G (−14.1%) | 9.986 G | 8.552 G (−14.4%) |
| SIGPROF samples over three emulated seconds | 5,465 | 3,761 | 4,587 | 3,981 |
| Single-bus CPU storage effects taken / eligible over three seconds | 3,032,810 / 7,458,110 | 7,291,842 / 7,458,110 | 4,525,265 / 7,706,405 | 7,531,006 / 7,706,405 |
| VDP catch-up calls over three seconds | 6,978,752 | 1,927,571 | 4,058,788 | 423,866 |
| Calls rendering at least seven dots | 261,244 (3.74%) | 1,099,238 (57.03%) | 1,340,610 (33.03%) | 283,315 (66.84%) |
| Calls spanning at least 168 ticks (R-K12's H40 proxy) | 49,900 (0.72%) | 1,061,777 (55.08%) | 832,440 (20.51%) | 282,700 (66.70%) |

The storage denominator counts granted single-bus CPU storage effects
before C3 and the horizon checks. Taken effects resolve in the grant
or result call. The dot counter counts the dots delivered per catch-up.
The counters were gathered in separate instrumented runs.

In `Inspect`, the full workload's 68000 inline completions increased
from 397,693 to 4,656,726 over three seconds and its lookaheads from
1,130 to 4,260,335. The ordinary workload gained 3,005,741 inline
68000 completions. A completion can replace an effect wait with a
bound stop and skips a continuation step. Scheduler entries stayed
within 0.11% of baseline. Cycles, grants, posts, refusals, posted-stop
causes, offers, internal clocks and bus counters stayed equal. The
effect-table fingerprint records the new access rule and footprints.

The cartridge field comparison used 120 fields of `full-machine` and
150 each of `refresh`, `z80-bank` and `vdp-blank`. All 570 VID2 and AUD1
digests, the SRAM exports and the cut hashes matched the baseline.

---

## 13. Consequences and known risks

- **The table is a new place to be wrong, and it is bounded.** A wrong
  class cannot split fast from exact (S3); it is a wrong machine, which
  hardware tests find. A wrong access rule or witness is refused when
  the composition is built (§2.5) or named by the audit at the access
  (§6). What remains is an edit that breaks S1 or S2 themselves, by
  handing the storage routine more than its footprint or by exposing a
  store. The audit's drive sites and the door catch the first use on
  any path an audit run takes, and tests 7b and 7c keep both checks
  alive. A mapper or a save-RAM latch that turns cartridge writes into
  map changes is an `Other` entry, as main's comment already says.
- **K1 is larger than revision 1 said.** The storage routine and the
  door are a refactor of `board.rs`, and the table grows. That is the
  price of a quiet that is checked.
- **The hook interface changes in K1** (§8.1). A device written
  against `DeviceEdges::board` before K1 lands has to be rewritten on
  the view. On main at `41f5f40` the board is read through that
  interface only by the scheduler fixture's stub and by `DeviceEdges`'
  own operations.
- **`effect = end` is still a placeholder** (U-0120). If a spec moves an
  effect earlier, leads shrink and horizons with them. The rule does not
  change. If a Z80 read's effect moves before its sample, K2 matters
  less. If a spec moves a bridged effect past the main-bus release, I1
  refuses that timing and the bridge's reservation has to be decided
  again, in `../../crates/top-core/src/md/board.rs` first.
- **Engine edits in the trusted base** (K2). Small, and behind the
  corpora, the pinned cut hashes and the trusted-base check. K1 can
  ship without them.
- **More provisional passes if L6 is dropped.** L6 is there so that a
  debugger session is not replayed for every stop.
- **The remaining cost is the start bound.** This ADR does not touch it.
  For the 32X, with two SH-2s at three times the 68000's clock, the cost
  per entry matters more than here, and this rule alone will not be
  enough.
- **Sound drivers gain less than the synthetic loop** (§12). The YM2612
  and the bank window are where a Z80 driver spends its data cycles,
  and neither looks ahead.
- **A shared object has two orders, and only one of them is a bus**
  *(r3.3, proposed).* `Witnessed` could be checked by asking one
  question of every route. `Shared` asks two, and the answer for the
  master's own cycles is "its record orders them", which no sweep
  observes. What keeps it honest is that the rule covers only the
  caller m on bus b (C3), that V3a still sweeps every other master's
  routes, and that the audit door names an accessor that is neither.
  A board on which two CPU cores both reach such an object off the bus
  gets `Open`, as today.
- **The lookahead is invisible to hardware accuracy.** It moves no
  timestamp. A wrong effect offset or a wrong tie is shared by both
  modes as before (ADR-0002 §12).

---

## 14. Not decided here

- **A rule for starts and samples** (R149's P4, live private decode).
  Proposed since as ADR-0009.
- *(r3.3.)* **A shared object for a caller that is not its master**
  (scenario aa), and **an object shared with more than one master**.
  Neither has a user. The first needs an order between a bus holder
  and the master's cycles on other buses, which is E1 again.
- *(r3.3.)* **The SVP's own reservations and a cartridge whose DMA
  source is partly driven on purpose.** R-K12 did not examine either
  under the amendment. The rule does not depend on them: the SVP's
  buses are reservations beside the two physical ones and name no
  shared object, and a partly driven source word is exactly the read
  V3a sweeps. Both are for the review to confirm.
- **Targets reached over two buses** (§3.4, withdrawn). A future form
  needs a floor for observations as well as for changes, and an
  argument for every stream the target appears in, starts included.
- **A lookahead for hold engines** (L7, §8). It needs a way for the
  composition to check that the engine's hook, its published edges and
  its FIFO admissions do not move when a word is taken early. With it,
  the DMA stub would need one retirement path shared by the deferred
  and the inline case, publishing its next change from the effect's
  edge and not from the host moment.
- **More of a transaction in the device view** (§8.1). A device that
  must follow a closed cycle before its effect, as a bus snooper would,
  needs a field the view does not have. A field joins the view by
  amendment, with an argument that exact mode shows the same value at
  every call and with a sweep like test 20a. Until then such a device
  is the target of an `Other` entry and learns of the cycle at its
  effect.
- **A lookahead for device targets and for cycles that cross the
  bridge.** A device class would need the device's spec to show that
  advancing it reports no transition and that no answer depends on
  device time. A bridged cycle would need the bridge's stream ordered
  by a witness. Either is an amendment of this ADR with its own
  evidence. The second manifest of §12 says what it would be worth.
- **R149's A5** is implemented by `ResourceTable::closed` on main.
  Grant arbitration still relies on the validated influence sets.
- **R149's O4**: the order of the device hook against the effects of
  one instant. §8 only takes quiet effects out of the question.
- **R149's O2**: the frontier closure cannot be exercised on the Mega
  Drive.
- **Nine masters against the `u8` mask** for a 32X composition.
- **Which entries get which class.** That is the board table's, in
  `../../crates/top-core/src/md/board.rs`, with a citation where a class rests on a hardware claim.
  This ADR gives the test, and §2.2 says what it expects for the
  memories.
- **Whether a pending effect on a covered quiet target should stop
  bounding the other masters** (§15, the second alternative).

---

## 15. Alternatives considered

- **Extend the start bound itself** (R149's A4 as first written: "a
  start bound from a running influencer Y extends to `now(Y)` plus the
  least grant-to-effect offset"). Rejected as stated. A start reads bus
  occupancy, and Y can request a shared bus at `now(Y)` with no lead at
  all, so no start of X on a bus Y can reach may pass `now(Y)`. The lead
  is sound for changes, which is how h3 uses it.
- **A pending effect on a covered quiet target is not a change bound
  for the others** (R149's P1, part a). Sound, but it needs lazy
  application: the
  effect must be applied before the first grant on its bus at or after
  e, by someone other than its owner, which is scenario (k) unless the
  reset rule is carried along too. With §4 the owner applies it in
  `finish` in 97% of cases (`model`), so little is left to gain.
- **Leave the engines alone and let `until()` answer for the next
  phase.** The port can return a raised bound while the caller's next
  phases can only be the sample and the result of its open record. It
  works with today's engines and no trait change. Rejected: `until()`
  would stop being monotone within a run, `Limit.until` would have to
  become an envelope, and the soundness would rest on what each engine
  happens to do between two bus calls. §4 is one rule a core author can
  read.
- **Deliver the result before a sample that precedes it**, so that
  `cycle` could always answer `Done`. Rejected: it reorders a master's
  own stream against exact mode (scenario g) and withdraws ADR-0007 §3,
  rule 1.
- **A new `Bus` method** (`result_until`). Rejected: a second bound for
  cores to compare, where no comparison is needed.
- **Look ahead on lines, with a deeper receiving record.** A record that
  kept n previous levels would allow n early changes. Rejected: it is
  state, its depth is a guess, and line writes are a small share of
  cycles.
- **Narrow the touch sets by machine state.** That is P4. It needs its
  own evidence (ADR-0002 §3.4, rule 2).
- **Keep a declared `quiet` column and trust the audit window**
  (revision 1). Rejected after R-ADR8 (R3): a declaration separate from
  the behaviour can be wrong in ways a window over storage applications
  does not see (a direct drive of a receiving record, a hook that reads
  a store, a second object like the residue latch, an open response
  with no window at all). Deriving quiet from a class the board must
  implement through one routine removes the second description.
- **Record an early refusal as state** (mark the sample, store
  Waiting, and make exact mode do the same). Rejected: exact mode makes
  no such call, so it would have to invent one, and every image written
  so far would change meaning. Leaving no trace keeps main's images.
- **Make the old coverage sentence true by holding the main bus to the
  bridge's `end`.** Rejected: it moves a DMA hold by up to 102 ticks
  against `../../crates/top-core/src/md/board.rs` to save a definition.
- **Refuse a lookahead while a hook is scheduled inside [g, e]**
  (for R-ADR8b). Rejected: the hook does not run only at the device's
  own edge. Main calls it at every change edge of the loop, and the
  deadline query runs in every pass. A change edge inside (g, e) can
  appear after the lookahead, from a grant another master had not yet
  made at the call: a 68000 write to a VDP port granted at 21, with
  its effect at 105, inside a Z80 cycle on its own RAM from 0 to 135.
  A sound condition would need a floor over every source of a change
  edge, which is the start bound again, and it would refuse most of
  the cycles §12 counts.
- **Show the device a canonical record** (for R-ADR8b): keep the
  retired cycle beside the record until e and present it as Granted,
  then Effected. Rejected: it is a second description of the record
  that must match exact mode at every instant, including the order of
  the hook against the result at e, which is open (R149, O4). And it
  puts a copy back on the inline path that reference 163's fix 3 took the
  record out of. Showing less is cheaper than showing the same.
- **Give a device no access to a record at all** (for R-ADR8b).
  Rejected: a device must find the open wait it is to ready. The view
  is this alternative with that one exception.
- **Reserve the main bus for a 68000 cycle into the Z80 aperture**
  (for R-K12's finding; r3.3). The latch would then be `Witnessed` by
  the main bus and no new rule would be needed. Rejected: it changes
  the reservation streams, the arbiter's image at a cut and a sentence
  of `../../crates/top-core/src/md/board.rs` ("does not take the main bus") to save a definition. It
  is the same trade as holding the main bus to a bridge's `end`,
  rejected above.
- **Give the hold engine a copy of the latch, taken when the hold
  begins** (r3.3). The beat would read the copy and the latch would
  stay `Private`. Rejected: the copy is new machine state, and it
  duplicates a value the hold already protects. A 68000 cycle cannot
  be granted while the hold stands, so the latch does not change
  under the copy.
- **Call the latch `Witnessed` and list the aperture cycle as an
  exception** (r3.3). Rejected: an exception list is a second
  description of the table (S3), and the exception is not rare in
  kind. Every master has its own cycles on its other buses. Saying so
  in the rule is what `Shared` is.
- **Keep the latch `Open` and take the fetch shortcut in the port**
  (r3.3). That is the merged code. It costs 1.42 million cycles a
  second their lookahead on the full machine (§12.1).
- **Do nothing and rely on fixes 1 and 3.** They leave the change pass
  and the second entry per cycle, which are the largest scheduler cost
  R149 found.

## Supersession

None. This ADR amends passages of ADR-0002, ADR-0004 and ADR-0007. It
supersedes none of them.

## Revision history

- r1, 2026-11-30, fable-5.2: first proposal, for fix 2 of prior discussion.
- r2, 2026-11-30, gpt-6.2-astra: independent review (R-ADR8, request
  changes) and merged-main corrections.
- r3, 2026-11-30, fable-5.2: answers R-ADR8. §2 rewritten (objects,
  effect classes, witnesses, I1, dependencies, the closed floor, the
  validation list); L3 restated and L7 added; §3.4 withdrawn; §4.1
  added; §6 audit sites; §8 holds and hold engines; scenarios (p) to
  (w); tests 6, 7, 10, 12 revised, 13 withdrawn, 16 to 19 added;
  mutants M17 to M23; §11.2 lists fixtures and test buses; §12
  restated.

- r3.1, 2026-11-30, gpt-6.2-astra, R-ADR8b: made the withdrawn
  dual-port case explicit in C3 for shared streams of immutable objects.
- r3.2, 2026-11-30, fable-5.2: answers the finding R-ADR8b left open
  (H3, a device hook that reads the caller's transaction record). §8.1
  added (the device view, D1 to D3, and the other readers of a
  record); G8; L7 extended; scenario (x); test 20; mutants M24 and
  M25; §11 names the interface change; one bullet each in §6, §7, §13
  and §14, three in §15. No other rule changed.
- r3.3, 2026-11-30, fable-5.2: **proposed, pending second-voice
  review.** Amendment A1 of R-K12, the review of the merged K1 and K2
  implementation. The access rule `Shared(m, b)` (§2.1, §2.2, C3);
  V3a; two paragraphs in §3.1; the audit door; scenario (s) amended
  and (y) to (ab) added; test 21, added cases for tests 2, 14 and 17;
  mutants M26 and M27, M11's second killer; §11.3; §12.1 with the
  measured numbers; one bullet in §13, three in §14, four in §15. No
  passage of revision 3.2 is removed. Each change is marked *r3.3*.

## Revision 2 disposition

The independent review
records the verdict and the required changes by item. R2 corrects the
scheduler baseline, the A5 status, and the K1/K2 file inventory. The
state, coverage, horizon, audit and deferred K3 findings remain open for
the deciders. The timing estimate remains a model prediction.

## Revision 3 disposition

Each finding of R-ADR8 was first reproduced against main at `40abc6c`:
the Z80 engine's bound test and `await_result`, `Port::finish` and
`run_master`, `timing` and `main_free`, `BoardState::read` and `change`,
`DeviceEdges`, `Cost::charge`, the DMA stub and the test buses. All six
High and Medium findings hold. None is rejected. One remedy differs
from the one the review proposed (R6, the DMA stub), and the reason is
given.

| finding | what was reproduced | disposition | where |
|---|---|---|---|
| **H1** (R1) · an early refusal changes canonical state | `Port::finish` calls `mark_sample_taken` before it decides, and `run_master` stores Waiting for `Blocked`. With the Z80 write of the review (sample 90, effect 135, cut 100) exact mode's single step returns `Bound` and never calls `finish`. Record scalar 10 and board scalar 6 differ at the cut | **Accepted.** A call at or after the bound is *early*. A refused early call is not a phase: the port changes nothing, the engine returns `Bound`, the scheduler stores Running and settles as for `Bound`. The image at a cut is main's. Test 6 compares images at the cut for a step budget of one and a large one, fast and exact, restores both ways with a reset pending, and pins hashes before the engine edit so that cross-build compatibility is shown before a same-continuation reason is written | §4.1, §4.2, G6, §5 item 6, §7, scenario (p), tests 6 and 12, M17 |
| **H2** (R2) · the bridge releases the main bus before the cycle ends | `timing` gives a bridged Z80 read granted at 0 a main-bus end of 168, an effect at 135 and an `end` of 270; `hold_main` succeeds from `main_free`, 168. `resources` adds the bridge stream for a crossing in either direction. Revision 1's "holds b from grant to `end`" and G1 were false | **Accepted.** Coverage is stated on the reservation each bus actually holds: every reservation runs to a release at or after the effect (I1, checked at grant and at `ready`), a witness is a bus every accessor of an object holds through its own effect, and the caller's release is read from its reservation. A cycle that crosses the bridge appears in a second stream and does not look ahead (C1). The main-bus release at 168 is kept. The eligible cycles of the model were re-read under this rule and all survive | §2.2, L3, G1, §3.1, §8, scenario (q), tests 16, 18, 19, M18 |
| **H3** (R3) · the quietness audit misses observers and writers | `BoardState::change` latches the residue on every 68000 fetch and `read` mixes it into a partly driven 68000 read on another target; `DeviceEdges::board` hands a hook the whole board, stores included; lines are driven through `Receiving::drive` directly; an open response has no effect edge | **Accepted.** Quiet is no longer declared. Each entry has an effect class, and a storage class is implemented on every path by one routine that is handed only its footprint (S1). Stores have one door (S2), and a foreign access makes an object `Open`. The footprint is complete, residue included, with access rules `Immutable`, `Private`, `Witnessed`. The default is ineligible. Validation V1 to V6 runs when the composition is built, with the decoder swept for V4. The audit checks the door, the drive sites, the decode inputs, the deadlines and the response site, and reports the access, not a value. Test 7 fails on a mislabelled table (7a), on a driver behind the routine with two transitions and a third sampler whose value coincides (7b), and on a hook at a store (7c) | §2.1, §2.5, L2, §6, scenarios (r), (s), (w), tests 7, 8, 18, M7, M8, M19, M20 |
| **H4** (R4) · the reset horizon misses a write already granted | Revision 1's floor listed scheduled changes of the line and a lead from each master's frontier. A granted, unapplied write to a register that reprograms the line's driver is neither. With the review's numbers (published 200, reload at 20 moves it to 30, result at 40) the floor was 104 | **Accepted.** The floor is closed over Dep(a): the line and everything that can change or reschedule it. c1 clips at the edge of the first scheduled change of any member, including a granted write and an open wait; c2 keeps the lead for grants not yet made. Leads are lower bounds over every cost remainder, with extensions ignored and device timings declared and checked. The known-stage and undecided-capture vetoes stay | §2.3, §2.4, V6, L4, §5 item 2, scenario (t), tests 15 and 17, M21, M22 |
| **M1** (R5) · the deferred dual-port rule does not keep every stream | A peer's start at 20 is appended to the target's stream after X's application at 80; a read-only peer has no lead to a change | **Accepted, by withdrawal.** §3.4 no longer decides a form. Such an object has no witness, C3 fails and its cycles take the general path. K3, test 13 and M14 go with it. No K1 or K2 user needed the permission | §3.4, §14, scenarios (f), (u) |
| **M2** (R6) · K1 and K2 need fixture and test-bus changes | `DmaStub::beat` panics on an inline `Done`; the counters test pins the fast-table fingerprint; CI diffs the generated locks; `LateBerr::finish` returns its grant unconditionally; `TestBus::finish` marks the sample and decrements its scripted refusals before deciding | **Accepted, with one remedy changed.** §11.2 lists the fixture and test-bus work of each step: fingerprint and counter re-pins, the pinned cut hashes, the lock regeneration and its order, the audit of every result-keeping bus with what each needs, and the K1 gates rerun on the K2 tree. **The stub is not taught an inline path.** The review's own condition for a beat to take its word early (every FIFO, deadline and hook observation stays at its edge) cannot be checked through today's `Devices` trait, so L7 excludes hold engines and the stub's panic stays as the oracle for that. What enabling them would need is in §14 | §11.2, L7, §8, scenario (v), test 10, M23, §14 |
| Low (R7) · documentation baseline | | Fixed in r2. Rechecked against `40abc6c` | header |

Of the cases the review found already sufficient (host events and
stopping probes, offers and BUSREQ, FIFO waits and holds, the landing
decision), three sentences changed anyway: the hold's edge is the
main-bus release and not the cycle's `end` (§8), a DMA source beat no
longer looks ahead (§8), and K1 is larger than stated (§13).

**Expected saving after revision 3.** Unchanged on R149's workload,
0.10 to 0.13 host seconds per emulated second with the lower end more
likely, because no cycle of that workload loses eligibility. Lower for
software with a real sound driver, 0.08 to 0.13, because bridged and
YM2612 cycles do not look ahead (§12). Still a model prediction.

## Revision 3.2 disposition

R-ADR8b confirmed five of the six findings closed and left H3 open on
one point. Its witness was reproduced against main at `41f5f40`:
`DeviceEdges::board` returns the whole `BoardState`, `next_change` is
passed it, and the fixture's `DmaStub::fifo_ready` reads a CPU record's
phase, timing and route through it. With the lookahead of §3 the port
retires the record of a quiet, covered read in the granting call, so a
hook at any edge in (g, e] reads Idle where exact mode has Granted or
Effected.

| finding | what was reproduced | disposition | where |
|---|---|---|---|
| **H3**, remaining witness · a device hook tells a looked-ahead record from a waiting one | A 68000 work RAM read granted at 0, effect at 84, a device edge at 42. The record is Granted in exact mode and would be Idle after the lookahead. The reservation ends at 84 in both. No store is touched, so S1, S2, V2 to V4 and the audit's door do not see it | **Accepted.** A device reads transactions only through a device view: occupancy from the reservations, and an open wait. A closed cycle shows nothing but the reservation it made, in any phase, so the difference cannot be read (D1, D2). The interface that handed out the board goes (D3). The open-FIFO case is kept, because an open wait is never retired early. The stored mode and scheduled pin changes of a master are left out of the view for the same reason, and `wake` is limited to the device's own master | §8.1, G8, L7, §3.1, scenario (x), test 20, M24, M25, §11.1, §11.2 |
| The other readers of a record | `ready`, the hold operations, another master's port, target devices, the loop, counters, observers and probes, save and restore, the audit table | **No further leak found.** Each is listed with the reason in §8.1. Two were stated where they belong: counters and probes are one-way (§6), and an Idle record has one encoding, so save and restore see the same record however it was retired (§7) | §8.1, §6, §7 |

Of the three remedies the review's closing paragraph allows, the view
was chosen over refusing the lookahead near a hook and over showing a
reconstructed record. §15 gives the reasons. The hold-engine exclusion
stands as written, as the review said it could.

**Expected saving after revision 3.2.** Unchanged. No condition of the
lookahead rule became stricter, so no cycle loses eligibility. The
view can be a restricted borrow of the board and not a copy, so it is
not expected to add work to a pass. That was not measured.

**Not changed, and now stale.** §11.2 says reference 163's fix 3 "should follow
K1". It was merged first, by reference 167. K1 therefore lands on a port that
already has a direct inline path, which changes nothing in this ADR's
rule. The sentence is left as revision 3 wrote it.

## Revision 3.3 disposition

**Status of this revision: proposed amendment, pending second-voice
review.** The ADR stays accepted at revision 3.2. K1 and K2 were
implemented and merged against that text (prior discussion), and R-K12 found
the implementation conforming. Nothing in revision 3.3 is implemented.

**What was reproduced.** R-K12's finding was checked again against
main at `b68dcb8`, which has K1 and K2. `Object::access` in
`effects.rs` gives the residue `Private(68000)` only without a DMA
master and `Open` with one. The table's DMA source entry names the
latch (R-K12's fix F1), so V3 refuses `Private` there by derivation.
`Map::route` in `decode.rs` gives a 68000 cycle into the Z80 aperture
the sound bus alone, so V4 refuses `Witnessed(main bus)`. And
`can_look_ahead` refuses every 68000 fetch beside a third master
before it consults the table. So on the full machine the accepted
text leaves the latch no rule but `Open`, as scenario (s) said it
would.

| finding of R-K12 | disposition | where |
|---|---|---|
| **The exclusion is required and over-conservative.** A DMA beat is ordered against a looked-ahead 68000 fetch by the main-bus reservation, as it already is on work RAM. The accepted rules have no way to say "one master, or whoever holds this bus" | **Accepted as a proposed amendment.** The access rule `Shared(m, b)`, covered only for the caller m on bus b. V3a keeps the sweep for every other master. The audit door names an accessor that is neither | §2.1, §2.2, C3, V3a, §3.1, §6 |
| A1 as R-K12 wrote it did not say whether a holder of b other than m is covered on the object | **Decided: it is not.** An effect of m on another bus is ordered against that holder by no reservation. Scenario (aa) is the witness, and M27 the mutant. On main the question does not arise: the only other accessor is a hold engine's beat, which L7 already excludes | C3, scenarios (aa), (ab), M27 |
| Test 21 "should also be a second killer of M11", not run | **Kept as a gate** for the landing PR | §10, §11.3 |
| F5 to F8, C1, C2 and P1 of R-K12 (test 16 is a unit test; three refusals never provoked; the reset sweep cannot tell a lead from none; the undocumented Z80 clock-edge condition; S1 by convention at the dispatch; the dropped refusal reason; the repeated table lookup) | **Not in this revision.** They are findings on the implementation, and none needs the text changed. They stay open on reference 163 for the author. This revision makes two of them matter more: with fetches eligible, F7 (the lead) and P1 (the lookup) are on the path of 1.4 million more cycles a second | §11.3 names P1 |

**The earlier findings, under this revision.** The rule adds a kind
of accessor to one object. Each finding R-ADR8 and R-ADR8b raised was
gone through again with a 68000 ROM fetch beside a hold engine as the
looked-ahead cycle, which is the cycle revision 3.3 makes eligible.

| finding | its trace, with the newly eligible cycle | still forbidden by |
|---|---|---|
| **H1** · an early refusal changes canonical state (scenario p) | A fetch is result-first, so its lookahead is decided first in `cycle`. When that refuses (a cut at 50 inside a fetch granted at 0 with its effect at 84), the engine's early `finish` is refused on the same conditions and leaves no trace: record Granted, mode Running. That is the 68000 read of scenario (p), "the mode alone", with a fetch in its place, and the merged code already takes this path for every fetch beside a hold engine, because all of them are refused today. Revision 3.3 adds no kind of early call. It changes which succeed. The cycles with a sample before their effect, Z80 reads and writes, do not name the latch. The image at a cut inside a fetch that looks ahead beside a hold engine is new ground, and test 21b pins it | §4.1 and G6, unchanged; test 21b |
| **H2** · the bridge releases the main bus before its `end` (scenario q) | A bridged Z80 cycle holds the main bus from 0 to 168 with its effect at 135. If a board made it read the latch, V3a would accept it as a holder of the main bus, by I1, and C1 would still keep it from looking ahead. A 68000 fetch cannot be granted on the main bus before 168, so its lookahead falls after the bridged effect. A hold that begins in the tail, at 168, has its first beat after every effect of the bridged cycle and before any 68000 grant. The rule reads the release from the reservation (C2), as before | I1, C1, C2, unchanged; tests 16 and 19 |
| **H3** · observers and writers the audit missed (scenarios r, s, w) | The latch is still reachable only through the storage routine (S2): F1 names the ROM storage beat's read. K3a must also cover the merge on non-storage routes (§11.3). A hook that reads it is a foreign accessor and makes it `Open` (V3), as for work RAM. A master that reads it off the bus is refused by V3a, scenario (z). The audit door checks the accessor at the access, from the arbiter, and reports by access and not by value. The storage routine is handed no line, so a fetch that latches the residue can drive nothing (S1) | S1, S2, V3, V3a, the door; tests 7b, 7c, 21d |
| **H3**, remaining witness · a device reads the caller's record (scenario x) | The hold engine is a device with a hook, and it is now also an accessor of an object the caller writes early. Its hook at 42 sees the 68000 through the device view: the main bus owned to 84, and no open wait, in both modes (D2). Its beat reads the latch only at its own effect edge, on the general path under E1, inside a hold that begins at or after 84. So neither the view nor the latch shows it a retirement. Test 21c sweeps the hook over the fetch | §8.1, G8, L7, unchanged; C2; tests 20a, 21a, 21c |
| **H4** · the reset floor misses a write already granted (scenario t) | The floor is computed for the caller's asynchronous inputs and does not read the access rules. On the Mega Drive the 68000's reset comes from the host only (h2). On the fixture, the stub device that drives a master's reset must now refuse a looked-ahead fetch whose result falls after the capture. That case is added to tests 2 and 17 | §2.3, L4, unchanged; tests 2, 17 |
| **M1** · the dual-port form (scenarios f, u) | `Shared` is not a second port. Every access by a master other than m holds b, so there is still one bus that orders them, and m's own cycles are ordered by its record. A peer that starts on another bus and reaches the object, scenario (u), is exactly what V3a refuses. The withdrawn form stays withdrawn | §3.4, V3a; scenario (z) |
| **M2** · fixtures and test buses | No engine and no test bus changes. The DMA stub keeps its panic on an inline `Done`: a beat is still never looked ahead (L7). The stub gains a source address that nothing drives. The fingerprint and four counters are re-pinned | §11.3 |

**What the second voice is asked to confirm.**

1. That C3's two conditions, caller is m and the bus of C1 is b, are
   sufficient, and that scenarios (aa) and (ab) show each is needed.
2. That "m's one record orders m's accesses" holds across a reset: an
   abandoned record whose effect names the latch, followed by the
   master's first fetch after the reset (§3.1, the r3.3 paragraph).
3. That V3a can be derived by the sweep for a hold engine, whose
   "route reserves b" is "granted only inside a hold of b", and that
   no second description of the table is introduced.
4. Whether anything else on main reads the latch outside the storage
   routine. I found the three accessors §2.2 lists and no other, in
   `board.rs` and `effects.rs` at `b68dcb8`.
5. The two items §14 leaves to the review: the SVP's reservations and
   a deliberately partly driven DMA source.

**Expected saving after revision 3.3.** On the full machine, 1.72 G
of 12.33 G instructions per emulated second, and 0.25 host seconds
per emulated second on the loaded host of R-K12, from 1.37 to 1.12
(`prototype`). Nothing on the two-master island. Scheduler entries
unchanged at 3.97 million a second. The landing PR replaces the
`prototype` figures with measured ones.

