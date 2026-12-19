<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0009 — The start rule

- Status: **J1 implemented; J2 parked; J3 (closed starts) deferred.**
  Revision 3.1 was accepted for J1 and J2 on 2026-11-30 by the
  orchestrator under the owner's delegation after the gpt-6.2-astra
  confirmation (R-ADR9b). See the
  [revision 3 disposition](#revision-3-disposition).
  J1 is implemented in prior discussion.
  J2 was implemented, found exact in review, and parked on
  `parked/adr9-j2`.
  It increased host instructions by 1.9–2.5% over J1 while reaching
  2.370 million scheduler entries per emulated second on `both`
  (model 2.378 million). The measured per-entry savings put J3's ceiling
  near 3% on `full` before its own overhead. See §14.6 for attribution
  and the estimated cost of a lean J2 rework.
- Date: 2026-11-30
- Author: fable-5.2 (design sub-agent, tasks ADR9 and ADR9-r3).
  Deciders: owner, delegated to the orchestrator. The independent review
  is `docs/research/reviews/adr-0009-review-astra.md` (R-ADR9,
  gpt-6.2-astra).
- Amends, when accepted: ADR-0002 r4 (§3.2, §3.4 rule 2, §4.4, §5 and
  its guarantee 3, §10), ADR-0004 r3 (§2.2, §2.3) and ADR-0008 r3.3
  (§2.3 c1 and c2, §8.1). ADR-0007 §5 is not changed; §5 below says how
  the rule meets it. The lookahead rule of ADR-0008 §3 is not changed,
  and from revision 3 on its G5 stands as written.
- Inputs: prior discussion; `docs/research/reviews/adr8-k12-review-fable.md`
  (R-K12, plan item 2, and its measurements);
  `docs/research/reviews/3j-md-machine-review-fable.md` (R3j, plan
  item 4); `docs/research/reviews/149-scheduler-review-fable.md` (R149,
  P4 and amendment A4); R-ADR9; ADR-0002 r4 §3 to §7.1; ADR-0007 r5.2 §3
  and §5; ADR-0008 r3.3, accepted; the scheduler on main at `a504b3b`,
  whose crates are those of `b68dcb8` (`crates/top-core/src/md/`
  `scheduler.rs`, `effects.rs`, `decode.rs`, `mod.rs`, `board.rs`,
  `chips.rs`; the two engines); `../../crates/top-core/src/md/board.rs` ("Z80 arbitration
  in both directions", "Scheduler-facing rules"); U-0005, U-0059,
  U-0120.

**Evidence tags.** As in ADR-0002 and ADR-0008. This ADR makes no
hardware claim. Every timing it uses is the `placeholder` of ADR-0002
§4.1, U-0120 and `../../crates/top-core/src/md/board.rs` as main implements it: a 68000 cycle of four
clocks with its effect at `end`; a Z80 fetch of four clocks with its
effect two clocks before its `end`; a Z80 read or write with its effect
at its `end`; every Z80 cycle with its bus-request sample one clock
before its `end`; a bridged Z80 cycle with its effect 135 ticks after
its grant; and an arbiter that grants a request at the first edge of
the requester's clock at which the bus is free. Numbers tagged `R-K12`
were measured in that review. Numbers tagged `trace` were measured for
revision 3 on main at `a504b3b`: the counters of `md-bench both`, and a
scratch build that printed every scheduler entry. Numbers tagged
`model` come from the phase-count model of §14, which revision 3
rebuilt and checked against that trace. Nothing here was measured on an
implementation of this ADR, because there is none.

**How to read this.** Same form as ADR-0007 and ADR-0008. This ADR
replaces the quoted passages and nothing else. No code was changed for
it; §13 lists what must change. Every statement about the merged code
was checked against main at `a504b3b`.

---

## 0. Decision in brief

1. **A CPU core may execute a start, or take a sample, at an edge the
   other masters have not reached, when nothing can change what that
   phase reads at or before its edge and nothing can observe what it
   writes before the caller's next shared phase.** The phase still
   happens at its edge. Only the host order changes.
2. **A sample reads lines.** A master Y changes no line of X before
   Y's *start frontier* plus its *lead*, and a change that is already
   scheduled clips at its own edge. This is the change floor of
   ADR-0008 §2.3, used there for the reset input alone, now used for
   every input. It gives the core a **private bound** P. The bound of
   ADR-0002 §5 stays what it is and is called the **shared bound** B.
   A core compares a sample, an asynchronous decision and a stop point
   that touches no bus against P, and a start against B.
3. **A start reads three things and writes one.** It reads the map
   bits of its decode, the occupancy of its bus and its target's
   response. It writes a reservation. A start is **closed** when its
   cycle is quiet and covered (ADR-0008), its decode is settled, its
   response reads nothing another master can change, no other master
   or device can be granted, can inhibit it, can claim or can look at
   its bus at or before its edge, and the reservation it replaces is
   its own or is spent.
4. **The start frontier.** A master inside a closed cycle starts
   nothing before that cycle's `end`. A master that is not inside one
   starts nothing before its `now`, and a master that waits starts
   nothing before the present edge.
5. **The grant floor.** What keeps another master off a bus is not
   only where that master stands. It is also the reservation that
   stands on the bus: no request is granted inside it. The floor reads
   that one bus and nothing else, so no release, re-decode or reset can
   lower it. It holds only on an arbiter whose waiting requests do not
   inhibit a grant. On any other arbiter it is the start frontier.
6. **The bus gates a start, as it gates a result.** At a start at or
   after the shared bound a core calls `cycle` having announced
   nothing. The bus grants it if the start is closed, and announces it
   for the core. Otherwise it answers `Posted` and the core returns
   `Bound`. A refusal leaves nothing behind, in the port or in the
   core.
7. **A device sees a bus only as a hold.** The device view of ADR-0008
   §8.1 loses the owner and release of a master's cycle. A device that
   takes a bus says so first, by a claim with the reservations its
   acquisition reads. A device that cannot say so is declared a
   watcher, keeps the row it has today, and no start it could see is
   early.
8. **Nothing joins the machine state.** Frontiers, floors and the
   private bound are recomputed at every scheduler entry. No early
   phase lies at or after the run target, and a refused early call
   leaves no trace. The image at every cut is the one main defines
   today.
9. **Exact mode does not change.** Under the collapsed table no start
   is early and the private bound is the shared bound. Fast against
   exact, the audit table and the mutants of §12 are the proof.
10. **Never early:** a start on a device target, a cycle that crosses
    the Z80 bridge, a `Pin`, a hold engine's beat, the grant of a
    request that is already Posted or announced, a start with an
    undecided capture, a start that would replace another master's
    unspent reservation, any start while a stopping probe is armed.
11. **Expected saving** (`model`, calibrated on `trace`). The private
    bound alone (J2) removes 21% to 34% of scheduler entries on the
    four workloads of the model. The whole rule (J3) removes 48% to
    69%. On the two workloads with device traffic, which are the ones
    that resemble a game: 21% to 26%, and 48% to 51%. If `../../crates/top-core/src/md/board.rs`
    gives the bridge a handover, J3 falls to 37% to 41% there. In host
    time on `full`, from 1.12 seconds per emulated second on the
    loaded host of R-K12: about 0.05 to 0.08 for J2 and 0.10 to 0.15
    for J3. The host figures are estimates built on the model and are
    the least certain numbers here (§14).
12. **What to land.** J1 and J2 need no change to the device
    interface, no reach, no grant floor, no claim and no early call.
    Four of the five high findings of the review are about the closed
    start and none of those touches J2. This revision specifies all of
    it and recommends landing J1 and J2, measuring, and deciding J3 on
    the counters and on U-0005 (§18).

---

## 1. Context

ADR-0008 let a master apply its own storage effect ahead of the other
masters. R-K12 measured the result. On the two-master island the rule
delivered what was forecast, and with the proposed revision 3.3 a
prototype recovered the forecast on the full machine. One number did
not move: **3.97 million scheduler entries per emulated second on
`full`, with or without revision 3.3** (`R-K12`). ADR-0008 §1 had said
so: the lookahead removes the loop's change pass and the stop at the
result, and "the caller's *starts and samples* are still bounded by
the other master's next phase".

After revision 3.3 the profile of `full` is 1.12 host seconds per
emulated second on a loaded host, of which the scheduler loop, the
port, decode and the line records are 0.45, before what a re-entry
costs the two engines (`R-K12`). R3j's plan said to decide a rule for
starts on K1's numbers. R-K12 said: these are the numbers.

**Why the entries stay.** ADR-0002 §5 allows a phase of X at edge e
only when e is at or before the frontier of every influencer that is
Running. The 68000 and the Z80 influence each other, so each is run to
the other's next phase and no further. A Z80 memory cycle has a start
and a sample 90 or 135 ticks later, and a 68000 cycle starts every 84
ticks. The two interleave almost perfectly, and each interleaving is
an entry (§14).

**What ADR-0008 already rejected, and why this is not that.** R149's
A4 proposed that "a start bound from a running influencer Y extends to
`now(Y)` plus the least grant-to-effect offset". ADR-0008 §15 rejected
it: "A start reads bus occupancy, and Y can request a shared bus at
`now(Y)` with no lead at all, so no start of X on a bus Y can reach
may pass `now(Y)`." That objection stands, and this ADR is built on
it. A lead is sound for a *change*. It is not sound for *occupancy*.
So the rule below treats the two separately: a floor with a lead for
what a phase reads through lines and map bits, and a floor without one
for the bus, taken from what the arbiter itself could grant.

**ADR-0002 §3.4 rule 2** says capability sets are static in v1 and
that "narrowing them by machine state is an optimisation that needs
its own lockstep evidence". This ADR is that optimisation, and §12 is
the evidence it asks for.

**What an entry is, measured.** Revision 3 printed every entry of
`both` on main (`trace`). A master is entered 3.34 million times a
second. 0.19 million of those entries are a Z80 entered again at the
edge of its own effect, which it had just applied: the loop had clipped
its bound at that effect before the entry (`trace`, counted). About
0.34 million exist because of a stop point that touches no bus: the
68000's idle clocks and the start of a Z80 internal machine cycle,
which the engines compare against the bound as they compare a phase
(`model`, with and without those stop points). The rest is the
interleaving above. The first model of this ADR counted neither kind
(§14).

**Not in this ADR.** A lookahead for device targets, bridged cycles
and hold engines (ADR-0008 §14). The cost of one entry, which R-K12's
plan items 3 and 5 address without an ADR.

---

## 2. Definitions

All of these are properties of the board tables and of the state at a
scheduler entry. Like the touch and influence sets they are execution
policy: they change the host order and never the result. A composition
validates the static part when it is built (§2.8), and that part joins
the table fingerprint.

### 2.1 The start frontier

ADR-0002 §3.1 gives every master a frontier F(Y): a lower bound on the
time of its next *phase*. A start needs a different question answered:
when can Y next *begin a cycle or publish a request*?

The **present edge** e₀ is the edge of the scheduler entry in which a
floor is computed. The loop's edge never decreases, so nothing in the
machine happens at an edge before it: no grant, no change, no hook and
no reset decision.

The **start frontier** SF(Y) is a lower bound on the edge of Y's next
grant or publication:

| state of Y | F(Y), as today | SF(Y) |
|---|---|---|
| Running, not inside a cycle | `now` | `now` |
| inside a closed cycle: its record is Granted with a closed timing or Effected, or the cycle was completed in its call and its `end` is still ahead | its next in-cycle sample, or its effect | that cycle's `end` |
| Posted | the closure of ADR-0002 §3.1 | the later of its request's edge and e₀ |
| in an open wait, Dormant, or Granted on a `Pin` | the closure of ADR-0002 §3.1 | the later of its `now` and e₀ |

**Lemma (start frontier).** Y is granted no cycle and publishes no
request at an edge before SF(Y). For the first row this is the
frontier of ADR-0002. For the second: a master inside a transaction
cannot start another before its `end` (ADR-0002 §4.4), a closed timing
is latched at grant and never shortened (§4.3), and a reset accepted
inside the cycle frees the master no earlier than that `end`
(ADR-0007 §5, step 4 of `abandon`: "the later of `at` and the `end`
of … a cycle completed inline whose `end` is still ahead"). For the
last two rows it is the present edge: a request that is already
published is granted at or after its own edge, and nothing is granted
before e₀.

**The second row reads a reservation, and something must keep it
there.** The `end` of a cycle that retired in its call is in no
record. `abandon` reads it from the reservation the cycle left, and on
main an arbiter keeps one reservation per bus. An early start on that
bus replaces it. T4 therefore forbids a closed start that replaces
another master's reservation before it is spent (§3, scenario (aa)).
That clause is what makes this row true after an early start.

**The last two rows are not F(Y), on purpose.** Revision 1 used F(Y)
there. The closure of ADR-0002 §3.1 is sound, but main does not compute
it where the floors read it: for a Posted master `source` in
`scheduler.rs` returns the `earliest` of the one decoded request,
under the holds and locks that stand. A hold released, a TAS that
completes, a re-decode or a reset lowers that value, and under a hold
or a lock it is `NEVER`. A floor built on it is not a lower bound
(scenario (ae)). An implementation may use any proven later bound for
these rows. It may not use a request's concrete `earliest`.

SF(Y) never decreases: `now` and e₀ do not, a master leaves the second
row at its `end` or later, and a request is published at or after its
master's `now`.

### 2.2 What a start reads and writes

| | what | who else can change it, or see it |
|---|---|---|
| reads | the **map bits** of its decode (ADR-0002 §3.4, rule 3) | the effect of any cycle that writes one; a device that drives one |
| reads | the **occupancy** of every bus of its route, and the other requests that could be granted at the same instant (E4) | a start of any master that can reach the bus; a hold |
| reads | its target's **response** at the grant edge | whatever the target's `respond` reads |
| writes | a **reservation** of each bus, from the grant to its release | a later start on the bus; a hold that waits for the bus; the device view; the bus's application stream |
| replaces | the **reservation that stood** on each bus, where the arbiter keeps one | a reset of the master that made it, which reads its `end`; a claim's acquisition predicate; a watcher |
| writes | its own record | the readers ADR-0008 §8.1 lists, none of which sees a closed cycle |

A sample reads the receiving records of its master's lines and writes
nothing outside the core. A pin a core drives from a sample is a
change the composition schedules at a later edge, with a table offset.

### 2.3 Reach, the reach floor and the grant floor

**Reach.** The board table says, for each master Y and each physical
bus b, one of:

| reach | meaning |
|---|---|
| `Never` | no route of Y uses b, in any map state |
| `Gated(S)` | a route of Y uses b only while the lines or map bits S are in a stated state (the *gate is open*). Any necessary condition will do: S need not be the whole condition |
| `Always` | anything else. The default |

Reach is checked by the decoder sweep that ADR-0008 §2.5 V4 already
runs: over every cycle kind, address class and map state of Y (§2.8).

**The reach floor** ρ(Y, b) is a lower bound on the edge of Y's next
request whose route uses b:

- `Never`: infinite;
- `Gated(S)`, gate closed: the change floor C(S) of §2.6, which is at
  or before the earliest edge at which the gate can open; gate open:
  SF(Y);
- `Always`: SF(Y).

There is no lead in it. A master can request a bus at its start
frontier.

**The grant floor** γ(Y, b) is a lower bound on the first edge at
which a request of Y, one that is already Posted or one that is not yet
published, can be granted on b **or can change what the arbiter
answers another master on b**. It is defined while the reservation
that stands on b is closed: it has an `end`, and no hold and no lock
stands on b. T4 asks for that anyway. Then

    γ(Y, b) = the first edge of Y's clock at or after
              the later of ρ(Y, b) and R(b)

where R(b) is the release of the reservation that stands on b. This is
a relaxation over one bus. It reads no route, no other bus, no hold
and no lock, so it needs no request to probe with.

It is valid only on an arbiter that declares that **waiters do not
inhibit**: a request that has not reached an edge at which it could
itself be granted changes nothing in the answer to another master's
request. Main's `placeholder` arbiter has the property (`../../crates/top-core/src/md/board.rs`: "A
blocked request occupies neither main-bus grant position nor target
state"; `earliest` in `scheduler.rs` reads reservations and no Posted
record). On an arbiter that does not declare it, γ(Y, b) = ρ(Y, b): a
request cannot inhibit before it is published, and one that is already
published has ρ at the present edge.

Revision 1 defined γ as `Arbiter::earliest` asked for a hypothetical
request. R-ADR9 showed that this is not a lower bound: the probe needs
one route, and under a hold or a lock on another bus of that route it
answers `NEVER`, which a release then lowers (scenario (ae)). The
sentence it quoted from ADR-0002 §4.2, "For one decoded target it only
moves later as other cycles commit", is about commits. It says nothing
of a release, a reset or a re-decode.

**Lemma (grant floor).** Y is granted no cycle on b, and inhibits no
grant on b, at an edge before γ(Y, b).

- *Publication.* Y publishes no request whose route uses b before
  ρ(Y, b) (start frontier lemma; for a closed gate, the floor lemma of
  ADR-0008 §2.3). A request that is already Posted is granted at or
  after its own edge and at or after e₀, and the later of the two is
  its ρ when its reach is `Always`. If a change of map bits re-decodes
  it onto b (ADR-0002 §3.4, rule 4), that change is the opening of a
  gate and is at or after ρ.
- *Grant.* A grant of Y on b is at an edge of Y's clock, at or after
  the request's edge, at which b is free (ADR-0002 §4.4). Take the
  reservation that stands on b at the host moment of that grant. It is
  the one that stands now, or one made since. The one that stands now
  is closed, and a closed reservation is never shortened: a reset keeps
  its `end` (ADR-0007 §5, step 4) and a device readies only an open
  one (`ready` in `scheduler.rs`). One made since began at an edge at
  which b was free, so at or after R(b), and ends later. Either way b
  is not free before R(b).
- *Other buses.* A route that uses a second bus, a hold released on
  that bus, a second legal route to b: each can only add a condition
  to the grant. None is read, so none can lower the bound.
- *Inhibit.* By the arbiter's declaration, a request of Y changes no
  answer on b before an edge at which it could itself be granted.

**What this buys, and what it rests on.** When X holds b from g₀ to a
release r, γ(Y, b) is at or after r on Y's clock. If X's next start is
at r, back to back, and r is not an edge at which Y could be granted,
then that start is before γ(Y, b) wherever Y stands. This rests on the
one declared property. K's measurement in `../../crates/top-core/src/md/board.rs` says the real
bridge waits for one 68000 cycle and then takes the bus. If the spec
adopts a handover in which a waiting request stops the holder's next
cycle, main's arbiter stops declaring the property, γ(Y, b) is ρ(Y, b),
and a 68000 start is closed only while it is before SF(Z80). The rule
then gives less and stays correct. §14 has that column. U-0005 is
therefore a performance dependency of J3 and of nothing else here.

### 2.4 Claims, watchers and the claim floor

A hold engine or a device takes a bus by a hold (ADR-0002 §4.2,
`Arbiter::hold`). On main a device finds the edge by reading occupancy
through its view and calling `hold_main` when the bus is free. A start
that ran ahead would show that device a reservation from its future.

**Claim.** A device that can take bus b has a **claim** on it: a pure
function of the device's state, true from the change edge at which the
device decided to take the bus until its hold begins. A claim is
treated as a line the device drives, the bus request of that device.
It is declared in the board table with three things:

- its **dependencies**, like any line a device drives;
- its **acquisition predicate**: a pure function of the arbiter's
  reservations that gives the first edge at which the hold may begin;
- its **read set**: the pairs (bus, owner) whose reservations that
  predicate reads.

The predicate is the composition's, not the device's. On main it is
`main_free_from` in `scheduler.rs`, and it is compound. It reads every
reservation of the main bus, its hold and its TAS lock. It also reads
the sound bus while the 68000 owns it, because an admitted 68000 cycle
into the Z80 aperture reserves the sound bus alone and occupies the
68000's pins to that reservation's end. It does not read a sound-bus
reservation the Z80 owns: a bridged Z80 cycle granted at 0 has its
effect at 135, releases the main bus at 168 and ends on the sound bus
at 270, and a DMA hold may begin at 168. So the read set of the DMA
claim is (main bus, any owner) and (sound bus, 68000). A predicate that
read the main bus alone would begin a hold inside an aperture cycle. A
predicate that waited for all sound-bus traffic would begin it 102
ticks late after a bridged cycle. Scenario (ad).

**The claim floor** K(b, X) is the change floor (§2.6) of the claims
whose read set holds (b, X): the least edge at which such a claim can
become true. While one stands, K(b, X) is its edge, which is not after
the present edge.

**Watcher.** A device that reads reservations, or takes a hold,
without a claim is declared a **watcher**, with a read set. It keeps
the occupancy row of the buses it names (§7) and takes its hold as on
main. No start whose reservation a watcher reads is early (T4). That
is a working conservative path, not a refusal: every reservation the
watcher reads is then made in edge order, so it reads what it reads on
main and behaves as on main. On main the SVP is a watcher of its two
resources.

**Neither.** A device that declares no claim and is no watcher has no
row to read and no call to take a hold with. A composition in which
such a device reads or takes a bus does not build (W5). There is no
third state: revision 1 let an undeclared taker exist on a "watched"
bus and then refused its hold for ever, which R-ADR9 pointed out is
neither conservative nor working.

### 2.5 Decode dependencies and the closed response

**Decode dependencies.** For master X and a request q, δ(X, q) is the
set of map bits whose value can change q's route. The board table
gives it per master and address class. The decoder sweep validates it:
flipping a bit outside δ leaves the route of every request of the
class unchanged (§2.8). A class the table does not list depends on
every map bit X's decode reads.

On main's decoder: a Z80 address below `$8000` outside `$7F00–$7F1F`
depends on no map bit. A 68000 address in work RAM depends on none. A
68000 address in `$000000–$3FFFFF` depends on the boot select. A 68000
address in `$A00000–$A0FFFF` depends on the bit that says the sound
bus is accessible (`Map::route` and `Map::main` in `crates/top-md/src/decode.rs`).

**Closed response.** An entry has a closed response when its
`respond` is computed by a timing routine whose inputs are the
request, the route, the grant edge, immutable configuration, and
objects that are `Immutable`, `Private` to the caller, `Witnessed` by
the route's bus or `Shared` between the caller and that bus (ADR-0008
§2.1, r3.3). The routine is handed nothing else, as the storage
routine is (ADR-0008 §2.1, S1). A device target's response reads the
device, so it is not closed. On main every storage entry's timing is a
function of the route, the request, the grant edge and the board
configuration (`timing` in `scheduler.rs`, with the refresh penalty a
function of the grant edge), so it is closed.

### 2.6 The change floor, with start frontiers

ADR-0008 §2.3 defines, for an asynchronous input a, the dependencies
Dep(a), the lead λ(Y, S) and the change floor C(a). This ADR uses the
same three for any set of objects S: a sampled line, a set of map
bits, a claim.

One term is tightened. **ADR-0008 §2.3, c2 — replace with:**

> - **c2.** for every master Y that can change a member, for what it
>   has not yet begun: `SF(Y) + λ(Y, Dep(a))` where the change is the
>   effect of a cycle Y has not been granted, with λ that cycle's least
>   grant-to-effect distance; and `F(Y) + λ(Y, Dep(a))` where the
>   change follows a sample or a decision of Y (a pin driven from a
>   sample, a pin `abandon` returns to its reset level), with λ that
>   offset. SF is the start frontier of ADR-0009 §2.1.

The floor lemma of ADR-0008 §2.3 holds as proved, with "a grant not
yet made is at or after `F(Y)`" read as "at or after `SF(Y)`", which
is the start frontier lemma. The effect horizon H(X) of ADR-0008 §2.4
is unchanged in form and is never lower than before.

A lead that follows a sample may be zero. On main the Z80's release of
BUSACK is scheduled at the edge at which the Z80 is entered
(`run_master`). The floor is then F(Y), which is today's bound.

**Semantic deadlines. ADR-0008 §2.3, c1 — replace "the published next
change of every device in Dep(a)" with:**

> the **semantic deadline** of every device in Dep(a) (ADR-0009 §2.6)

A device publishes one edge to the loop today: the next edge at which
it must be called (ADR-0002 §3.4, rule 8). Call it the **service
deadline**. It depends on how the run is observed. On main,
`Chips::next_change` is asked with `deferred` false under an observer
and in exact mode, and then answers the next dot; in `Play` it answers
a later edge, the next dot that can matter
(`video_frontier` in `chips.rs`). A floor built on it would be
different in `Play` and under an observer.

The **semantic deadline** of a device is the earliest edge at which,
left alone, it can change a line it drives, make a claim true, or
ready or change an open wait. "Left alone" means no cycle reaches it
and no host input arrives. It is a function of the device's state and
configuration. It does not depend on the observer, on the table, or on
how often the loop calls the device. It is never before the service
deadline, and the loop keeps using the service deadline for its own
sources. Floors read the semantic deadline and nothing else of a
device's schedule.

On main the VDP adaptor's semantic deadline is what `next_change`
computes with `deferred` true, less its acquisition term, which becomes
the claim (§7): a light gun or an open VDP wait brings it to the next
dot, because then a dot does change a line or ready a wait. J1 and J2 retain the acquisition term in the existing service
query. They may keep it as a conservative clip in the floor as well.
A fallback service deadline used for floors must be safe in every
observer mode and use the same value in each (W7).

The floor lemma holds with the semantic deadline in c1. A hook the
loop runs before that deadline changes no line, no claim and no wait,
by the deadline's definition, and whatever else it does is the
device's own state, which no floor reads.

### 2.7 The private bound

For master X at one scheduler entry at edge `at`, with B(X) the bound
of ADR-0002 §5 (from here on the **shared bound**), the **private
bound** P(X) is the least of:

- **p1.** the run target T, as lowered so far;
- **p2.** the time of the earliest pending host event;
- **p3.** for each input a of X, sampled or asynchronous: the change
  floor C(a), and the next stage transition pending in X's receiving
  record for a;
- **p4.** for each input a whose value the entry hands the core **by
  value**: the end of that value's validity.

and never less than B(X). It is B(X) itself when X has an undecided
capture, when X is not a CPU core, under the exact or audit table, and
while a stopping probe is armed (§3, T7 and T8).

**p4, the validity of a handed value.** A sample at edge s reads its
line as it stood strictly before s (E3). So a change applied at edge c
is not in a read at c and is in a read at c + 1. The record does not
change between the two, and no stage transition need be pending. If
the entry reads a line once, at `at`, and hands the core that one
value for the whole run, the value is right for a sample at s only if
a read at s would return the same level and the same edge metadata.
For a line whose last change is at `at`, that ends at `at` + 1. Main
hands the Z80 its bus request and its interrupt, and the 68000 its
interrupt level, each as one `Received`, and already clips the run for
exactly this: `run_master` lowers the bound to `at` + 1 when the bus
request changed at `at`, and when the interrupt level or line reads
differently at `at` and at `at` + 1. p4 keeps that clip and states it
as a rule. Revision 1 lost it, and R-ADR9 found the sample that goes
stale: scenario (ac). An input that the core reads from its record as
of each sample's own edge has no p4 term. On main that is the reset.

P(X) is exclusive, like the bound, and is valid for the whole run for
the reasons ADR-0008 §2.4 gives for H(X). Two things lower it inside a
run, and both are bus calls: a lowered run target, read when the bound
is used, and the grant of a cycle of X whose effect is not quiet, which
lowers both bounds to that effect's edge, as main lowers the bound
today. Nothing raises it inside a run.

Each term of p1 to p3 is at or after a term of B(X): every scheduled
change in c1 is a change bound of ADR-0002 §5, and SF(Y) plus a lead
is at or after F(Y). p4 is `at` + 1 at the least, which is main's
bound after its clip. So P(X) ≥ B(X) without the clause that says so.
The clause is there for an implementation that computes less.

**What is compared against P.** A sample; an asynchronous decision; and
a **stop point that touches no bus**: internal clocks, an instruction
boundary, a fault the core raises without a cycle. Main's engines
compare all of these against the one bound they have, and on `both`
those stop points account for about a tenth of all entries (§14). Such
a stop point reads no line and no bus. Executed at an edge t < P it is
executed at an edge before the run target, which is where exact mode
executes it, so every image agrees. **A start is compared against the
shared bound**, and so is the core's announcement of it (§4).

A pending effect of another master on a quiet, covered target is in
no Dep(a), so it does not lower P(X). It still lowers B(X). That
settles the last item of ADR-0008 §14 for samples. For starts, T4
settles it.

### 2.8 Validation when a composition is built

Added to ADR-0008 §2.5. A composition is refused unless:

- **W1.** every (master, bus) pair has a reach, and a pair without one
  is `Always`;
- **W2.** `Never` and `Gated(S)` hold under the decoder sweep: over
  every cycle kind, address class and map state of that master, no
  route uses the bus (`Never`), or none does while the gate is closed
  (`Gated`);
- **W3.** δ is complete: for every address class and every map bit
  outside its δ, the sweep finds the same route with the bit in either
  state;
- **W4.** an entry with a closed response names only objects §2.5
  allows, and every `Fixed` or `Store` entry has one;
- **W5.** every device that reads a reservation or takes a hold is
  declared: with a claim, its dependencies, its acquisition predicate
  and its read set, or as a watcher with its read set (§2.4). The view
  and the hold call exist only through one of the two declarations, so
  a device with neither does not build. Dep of each claim is closed
  (ADR-0008 §2.5, V6);
- **W6.** every lead that follows a sample or a decision is declared
  with its offset, and an undeclared one is zero;
- **W7.** every device in some Dep(a), and every device with a claim,
  declares a semantic deadline (§2.6), or uses the same conservative
  service bound across observer modes;
- **W8.** the arbiter of every bus declares whether waiters inhibit
  (§2.3). Undeclared, they do, and γ is ρ on that bus;
- **W9.** every input of every core is declared as read per sample or
  handed by value (§2.7, p4). Undeclared, it is handed by value.

W1 to W5 and W8 are needed by a start. W6, W7 and W9 are needed by a
sample. A table that states less is valid and goes less early.

---

## 3. The rule

**ADR-0002 §5 — replace the definition of the bound, down to "On a tie
between the two kinds the bound is a change bound", with:**

> The **shared bound** B(X) of master X is the first of its own edges
> at which a phase is not allowed under the ordering rule alone:
>
>     a phase of X at edge e is before B(X) iff
>         e is before the run target T (§7), and
>         e ≤ b for every start bound b among X's influencers, and
>         e < b for every change bound b among them
>
> A start bound and a change bound are as before. On a tie between the
> two kinds the bound is a change bound.
>
> A phase of X at an edge at or after B(X) is allowed only under
> ADR-0009: a sample or an asynchronous decision before the private
> bound P(X), a start that is closed, and a result under ADR-0008.
> `until` is B(X), as before. `sample_until` is P(X).

**ADR-0002 §3.2 — add after E1a:**

> - **E2a. A start that nobody can disturb or observe before its edge
>   need not wait for the other frontiers** (ADR-0009 §3). The
>   conditions there imply what E2 and E4 ask: every change at or
>   before its edge on anything it reads has been applied, and no
>   other request can be granted on its bus, or can inhibit it there,
>   at or before its edge.
> - **E3a. A sample before the change floor of its lines need not wait
>   for the other frontiers** (ADR-0009 §2.7).

**ADR-0002 §3.4, rule 2 — add:**

> Reach narrowed by map state (ADR-0009 §2.3) is the one narrowing
> allowed, with the tests of ADR-0009 §12 as its evidence.

**ADR-0002 §4.4, first bullet — add:**

> A request of a CPU core for a closed start (ADR-0009 §3) is granted
> at t without the other touchers' positions being consulted: T4
> implies that none of them can be a contender on that bus, or
> inhibit a grant on it, at or before t.

**The start rule.** Master X stands at a start's stop point at edge g,
at or after B(X), with request q. The composition may grant q inside
X's own `cycle` call, whatever the frontiers of the other masters,
when all eight conditions hold at the call. The start is then
**closed**.

| # | condition | what fails without it (§11) |
|---|---|---|
| T1 | **Own call, fresh request.** The call is X's, for a `seq` whose record is Idle and which the core has not announced (§4). A request that is already Posted is granted by arbitration (ADR-0002 §4.4), never early. Every phase of X before g has executed | (k), (m), (ab) |
| T2 | **Quiet, covered, closed response.** The route q decodes to, under the map as it stands, has one bus b. Its entry is quiet and covered (ADR-0008 §2.1, §2.2 C1 and C3) and has a closed response (§2.5) | (l), (n), (o) |
| T3 | **Decode is settled.** g < C(δ(X, q)): no map bit that can change q's route can change at or before g | (c) |
| T4 | **The bus is X's to take.** (a) b is free at g under committed state: the reservation that stands on it is closed and released at or before g, and no hold and no lock stands on b. (b) That reservation is X's own, or it is **spent**: its release is at or before the present edge e₀. (c) Every reservation another master made on b has had its effect applied. (d) For every other master Y: g < γ(Y, b). (e) g < K(b, X). (f) No watcher's read set holds (b, X) | (a), (b), (d), (e), (f), (q), (z), (aa), (ad), (ae), (af), (ag), (ai) |
| T5 | **No capture before the start.** X has no undecided capture, and g is before the next stage transition and the change floor of each asynchronous input of X (h3 of ADR-0008 §2.4) | (p), (r) |
| T6 | **Before the cut and the host.** g < T and g is before the earliest pending host event | (s), (t) |
| T7 | **Fast table, no stopping probe armed** | (u) |
| T8 | **Private caller.** X is a CPU core, as in ADR-0008 L7. A hold engine does not start early | (v) |

T5 and T6 together are g < H(X), the effect horizon of ADR-0008 §2.4.
A start is not bounded by P(X): it does not read a sampled line.

**T4 (b), the spent reservation.** An arbiter may keep one reservation
per bus, and main's does. A grant then replaces what stood there. The
reservation another master Y left is still read after its release has
passed for X: by `abandon` when Y is reset inside the interval, to
find the edge at which Y is free; by a claim's acquisition predicate;
by a watcher. Abandonment and acquisition at or after e₀ have the
same effective free edge with or without an expired ordinary
reservation. A watcher's raw row is protected separately. So a reservation
released at or before e₀ can pass the spent test. A watcher that can
inspect the raw owner or release watches every writer of that bus row:
T4 (f) excludes the replacement even when the old reservation is spent. X's own
reservation can always be replaced by X: T5 keeps a reset of X after
g, and the claims and watchers that read it are kept away by (e) and
(f). On the Mega Drive this clause costs nothing that was measured:
the first 68000 start after a bridged cycle and the first Z80 start
after an aperture access are granted by arbitration today.

**A device stop needs no condition.** A device that can stop the run
at its own edge (strict video) makes every run provisional on main:
the image is saved before the run and the run is replayed to the stop
edge (`run_unobserved` in `exec.rs`). The replay has that edge as its
target, so T6 and p1 keep every early phase before it.

A closed start is granted at g with the timing its closed response
gives, reserved as any grant is (ADR-0008 §2.2, I1). Its effect is
then a matter for ADR-0008: looked ahead under L1 to L7, or left
pending.

**The sample rule.** A sample, an asynchronous decision or a stop
point that touches no bus, at edge s, executes when s < P(X). There
is nothing else to it: the core compares against `sample_until`, which
is P(X).

Both are permissions. A composition that refuses one takes the path
it takes today and is conforming. A refusal changes nothing (Q5).

### 3.1 Why it is sound

A phase executed early in host order can go wrong in four ways.

*Something it reads changes at or before its edge, and the change is
applied later in host order.*

- A sample at s reads the receiving records of X's lines, each as it
  stood strictly before s (E3). No member of Dep(a) changes before
  C(a) (floor lemma), s < P(X) ≤ C(a), and no stage transition of the
  record lies before P(X). So the record at every edge before P(X) is
  the one the entry found. That is not yet enough: a constant record
  read at two edges can give two values, when its last change is at
  the first of them. Where the core reads the record as of s, it reads
  the right one. Where the entry handed it a value read at `at`, p4
  ends the run at the first edge at which a read would differ. So what
  the core uses at s is what exact mode reads at s. This is the
  argument ADR-0008 §3.1 makes for the reset input, made for every
  input and for the value as well as the record.
- A start at g reads the map bits in δ(X, q). None changes at or
  before g (T3, floor lemma), so the route computed now is the route
  exact mode computes at g. It reads the response of an entry with a
  closed response: a function of the request, the route, g, immutable
  configuration, and objects that only X or a holder of b can write.
  A holder of b other than X wrote them inside a reservation that
  ended at or before g, with its effect applied (T4, I1), or will
  write them inside one that begins after g (T4, γ and K).
- It reads the occupancy of b. Every reservation made on b at an edge
  before g is in the arbiter: X's own are, and another master's
  cannot be missing, because no master is granted on b before
  γ(Y, b) > g and no hold begins before a claim, which cannot exist
  before K(b, X) > g. So "b is free at g" is true in exact mode
  exactly when it is true here. At g itself no other request is a
  contender and none inhibits (grant floor lemma, strictly), and no
  hold begins (T4), so E4 has one request to choose from and the
  arbiter gives it the answer exact mode gives.

*Something that executes later in host order, at an earlier edge,
observes what it wrote.*

- A sample writes nothing outside the core. A pin the core drives
  from a sample is scheduled by the composition at an edge after it,
  which is a scheduled change (c1) for everyone else.
- A start writes a reservation of b from g. Its readers are a start
  of another master on b, which cannot come before γ(Y, b) > g; a
  hold, which cannot begin before a claim that reads X's reservation
  on b, which cannot exist before K(b, X) > g; a watcher, of which
  there is none (T4 f); and the device view, which no longer shows it
  (§7, D4). It writes X's record, which a device sees only as an open
  wait, and a quiet cycle has a closed timing (ADR-0008 §8.1). It
  appends a `Start` to the stream of b and to no other resource's
  stream (C1). Every other entry of that stream is from a reservation
  that ended at or before g and was appended earlier, or from one that
  begins after g.

*It destroys something that is read later in host order, at an earlier
edge.*

- A sample destroys nothing.
- A start replaces the reservation that stood on b. If that was X's
  own, its readers are a reset of X, which T5 puts after g, and the
  claims and watchers that T4 (e) and (f) keep away. If it was another
  master's, it is spent (T4 b): every read still to come is at an
  edge at or after e₀, so at or after its release. `abandon` returns
  the later of its edge and the `end`, which is its edge either way.
  An acquisition predicate returns the later of the releases it reads
  and its own edge, which is the same either way. So the start
  frontier lemma, which reads a retired cycle's `end` from its
  reservation, still holds after the start: scenario (aa).

*The caller itself.* X executes its own phases in edge order (T1), so
its event stream is unchanged. What could change what X does at g is a
reset decided at or before g. T5 excludes it as L4 does for a result:
the first decision edge is after g, so in every conforming run the
start comes first.

*The cut.* g < T and s < T, so a cut never follows an early phase
that it should precede. A refused early call leaves the record, the
board, every stream and the core as they were, and the master Running
at its start's stop point (§4, Q5). That is the state ADR-0002 §7
defines.

**The other masters need nothing new.** Y, behind X, is still run
under its own bounds. An effect of Y at an edge X has passed is
applied under E1, which asks that X's frontier be at or after it. It
is. What X did past that edge could not observe it: X's samples lay
below the floor of everything Y's effect could change, and X's starts
were on a bus Y's cycle did not hold, or held and had released with
its effect applied (T4).

### 3.2 Whose frontier is needed, and how far ahead

- **For a sample:** the start frontiers of the masters that can
  change the sampled lines, and the semantic deadlines of the devices
  that drive them.
- **For a closed start:** the grant floor of each master that can
  reach its bus, the claim floor of the claims that read it, the
  sources of X's asynchronous inputs, and the present edge, for the
  reservation it replaces. Nobody else.
- **On the Mega Drive, the Z80.** Its reach of the sound bus is
  `Always`. The 68000's is `Gated` by BUSACK: the map bit that routes
  an aperture address to the sound bus is true only while BUSACK is
  asserted (`BoardState` in `board.rs`; `../../crates/top-core/src/md/board.rs`: "The usable access
  window is grant plus RESET released"), and BUSACK is a pin the Z80
  drives from its own sample. The DMA claim reads the sound bus only
  while the 68000 owns it (§2.4), so it does not read a Z80 start
  there. A reservation the 68000 left on the sound bus is spent by the
  time the Z80 runs again in every sequence I traced, because the Z80
  resumes only after a later 68000 write releases the bus request, and
  where it is not spent T4 (b) refuses. So while the Z80 runs, every one of its starts
  on its own RAM is closed under T4 without reading the 68000's
  position. A table that gates on the whole map bit instead, which
  also depends on the bus-request and reset registers, gets SF(68000)
  plus 84 for the floor and loses nothing: the Z80's reset floor (T5)
  is that number already. What bounds the Z80 is its samples: the bus
  request on the last clock of every cycle, the interrupt and the
  reset. Their floor is SF(68000) plus 84 ticks, the lead of a 68000
  write (`placeholder`, effect at `end`), clipped by a write already
  granted and by the VDP's semantic deadline.
- **On the Mega Drive, the 68000.** Its reach of the main bus is
  `Always`, and so is the Z80's, through the bank window. A 68000
  start on ROM or work RAM is closed while g is before the first edge
  of the Z80's clock at or after the later of SF(Z80) and the release
  of the 68000's own standing reservation. So the 68000 runs its
  back-to-back cycles one after the other. It stops at a start that
  falls on an edge of the Z80's clock at or after SF(Z80), which is a
  tie that arbitration must see (once in fifteen 68000 clock edges:
  the two periods are 21 and 45 ticks), and at a start that follows
  idle clocks in which such an edge falls. Two more floors end the
  chain, both at SF(Z80) plus 135 ticks, the lead of a bridged write:
  the decode floor of a ROM address, which depends on the boot select
  (T3), and the claim floor of the main bus, because a bridged write
  to a VDP port can arm a DMA (T4 e). The claim floor is also clipped
  by the VDP's semantic deadline and by a write to its ports that is
  already granted. The 68000's samples have the same floor. So on the
  Mega Drive a 68000 start beyond its private bound is rare: the
  model gives the reach beyond P two or three points of the saving
  (§14), where revision 1, which had modelled neither T3 nor the
  claim, said a quarter.
- **Never beyond what was checked.** A closed start is at most one
  cycle ahead of the last check, because each start is checked. The
  private bound is fixed at the entry and only falls.

### 3.3 What the bus port must guarantee

- **Q1. The same grant.** A closed start is granted with the route,
  the timing, the reservations, the `Start` entry and the charge that
  the general path gives the same request at the same edge. One
  function computes them under every table.
- **Q2. Checked per start.** T1 to T8 are evaluated for each start,
  in the call, against the state the call finds. γ is read after the
  caller's previous reservation was made.
- **Q3. The shared bound still judges E1 and every due start.**
  `until()` is B(X). An effect applied inline under E1 (ADR-0002
  §4.1) and a start that publishes are judged against it, as on main.
  `sample_until()` is P(X) and judges nothing a bus call does.
- **Q4. Neither bound rises inside a run.** Both are computed at the
  entry. A bus call may lower them. Nothing raises them.
- **Q5. A refusal changes nothing, anywhere.** After a refused early
  `cycle` the image is bit for bit what it was before the call. In the
  port: the record is Idle, no request is published, nothing is
  reserved, charged or counted that a cut can see, and no event was
  emitted. In the core: no announcement flag is set, no probe was
  emitted, no clock was charged and no fault was taken. §4 gives the
  order that makes the second half true.
- **Q6. Early permissions are functions of machine state, the host
  queue, the run target and the table.** Floors read semantic
  deadlines and never a service deadline (§2.6), so they do not depend
  on observation, counters or how earlier runs were split: `Play` and
  an observed fast run are permitted the same early phases. They do
  **not** make the same scheduler entries. Under an observer the loop
  has a source at every dot and the shared bound falls at each, so the
  same phases are spread over more entries. Entry counts are compared
  only between runs with the same table, the same observer setting and
  the same split plan (§8, test 11). None of it is state.
- **Q7. An early start cannot be observed.** From the call to the
  edge at which the other masters reach g, the arbiter holds a
  reservation that exact mode has not made yet. Nothing that feeds
  machine state may read it. T4 keeps the other masters, the holds and
  the watchers away, and D4 keeps the devices away (§7).
- **Q8. An early start cannot erase what is still read.** The
  reservation it replaces is its own or is spent (T4 b).

---

## 4. Two limits, and the bus gates a start

Revision 1 gave the engines one limit, `until`, set it to P(X), and let
a core call `cycle` at any start. R-ADR9 found two things wrong with
that. A core announces a start before it calls: the Z80's `request`
emits the `Before` probe and sets `before_probed`, the 68000's `start`
sets `announced` and emits the same probe, and both flags are
serialized (`state.rs` of each core). A refused call cannot take them
back, and exact mode never made the call. And the 68000's `start` has
two arms that never reach the bus: a micro-operation with no request
charges its clocks and commits, and an odd word address raises the
address error. Treating every start position as a call would run both
past the gate. Scenario (ab).

The cause is that one limit cannot tell a core two things. So there
are two.

### 4.1 The two limits

| limit | value | what a core compares against it |
|---|---|---|
| `until()` | the shared bound B(X) | a start, and the announcement of it. Unchanged from main |
| `sample_until()` | the private bound P(X) | a sample, an asynchronous decision, and a stop point that touches no bus |

`Limit` gains the second value and `Bus` gains `sample_until()`, whose
default answer is `until()`. A bus that does not know the rule answers
the default, and a core on it behaves exactly as on main. That covers
the rig and every test bus without an edit (§13.2).

**The order at a start's stop point.** A core that stands at a start
at edge g does these in order.

1. **A pending capture is decided first**, as ADR-0004 §2.3 says. With
   a capture whose decision is not before `sample_until`, the core
   returns `Bound`.
2. **An arm that touches no bus is not a start.** A micro-operation
   with no request, and a request the core itself faults, are stop
   points that touch no bus. They execute when g < `sample_until`,
   whatever the bus would say, and never otherwise.
3. **g < `until`: the start is due.** The core announces and calls
   `cycle`, exactly as on main. The `Before` probe comes before the
   access, a stopping probe that lowers the target is replayed as
   today, and the answers mean what they mean today.
4. **g ≥ `until`: the start is early.** Under J2 the core returns
   `Bound`, as on main. Under J3 it may call `cycle`, once, and only
   for a request that is **fresh**: a physical request, for a `seq`
   whose record is Idle, that the core has not announced. It announces
   nothing and changes nothing before the call.

**The early call (J3).**

| answer | the port did | the core does | mode stored |
|---|---|---|---|
| `Posted` | nothing at all (Q5) | nothing, and returns `Bound` | Running |
| `Done` or `Granted` | found the start closed (T1 to T8). **Emitted the request's `Before` probe itself, first**, then granted as a due grant at g: the reservation, the `Start` entry, the charge | marks the request announced, emits nothing, and goes on as from a due grant | by its stop |

The core tells the two `Posted` answers apart by what it knew before
it called: a call it made at or after `until` was early. No signature
of `cycle` changes, and the port lowers nothing to send a message.

**One announcement per issued request, before the access.** The fields
of the `Before` probe are the request's master, address, kind and edge,
so the port has them. For a due start the core emits it. For an early
grant the port emits it. No request has two, and none is emitted for a
request that is not issued. A stopping probe never meets an early
grant: none is made while one is armed (T7). The serialized flag is set
on a due announcement and on an early grant. Exact mode announces a
start at the start's edge. An early grant is at that edge, and a
refused early call sets nothing. So at every cut the flag has the value
exact mode gives it: clear before the edge, set from it on.

**An early `Posted` is not a phase.** Nothing is published and nothing
is spent. The scheduler stores Running. The master's own bound is g,
as it was. When the loop has brought the other masters to g, the
master is entered at g with g before B(X), and its start is due. This
is exact mode's path for the same start. Under the exact table a
master is entered only at its own next phase with one step, so no call
is early and `sample_until` is `until`.

### 4.2 The replaced passages

**ADR-0002 §5, guarantee 3, as ADR-0008 §4.2 wrote it — replace
with:**

> 3. **Bound discipline.** A core runs under two limits. A start, and
>    its announcement, executes only if its edge e < `until`, which is
>    the shared bound. A sample, an asynchronous decision or a stop
>    point that touches no bus executes only if e < `sample_until`,
>    which is at or after `until` (ADR-0009 §2.7). **A start at or
>    after `until` and a result are gated by the bus.** When a fresh
>    start is the core's next phase and its edge is at or after
>    `until`, the core may call `cycle` having announced nothing; a
>    `Posted` answer published nothing and changed nothing, and the
>    core returns `Bound`; a grant was announced by the bus (ADR-0009
>    §4). When the result of a closed cycle is the core's next phase
>    the core calls `finish` whether or not the effect's edge is before
>    `until`; a `Pending` answer to a call at or after `until` changed
>    nothing, and the core returns `Bound` (ADR-0008 §4.1). The core
>    re-reads both limits after every bus call. Work between phases is
>    not bounded: a step that starts before its limit may end after
>    it. There is no first-step exception.

**ADR-0004 §2.2 — add after the bullet ADR-0008 §4.2 amended:**

> At a start's stop point at or after `until` the engine may call
> `cycle` for a fresh request: a physical request for an Idle `seq`
> that it has not announced. It announces nothing before the call.
> After a `Posted` answer it returns `Bound`, has changed nothing and
> has spent no unit. After a grant it marks the request announced and
> emits no probe for it: the bus has.

**ADR-0004 §2.3 — the sentence ADR-0008 §4.2 added becomes:**

> At a start's or a result's stop point the decision comes first. With
> a capture pending whose decision is not before `sample_until`, the
> engine returns without calling `cycle` or `finish`.

**ADR-0002 §10 — add:**

> Each master counts `early_starts`: cycles granted in its own call at
> an edge at or after the shared bound. Like `lookahead`, that counter
> depends on the split schedule. So, from ADR-0009 J3 on, do `posts`
> and the refusals counted `PostedTie`: a tie that exact mode
> discovers by publishing a request is not discovered when one of the
> two masters passed the edge with a closed start. `grants`, `cycles`,
> effects resolved and the refusals counted `PostedBusy` stay
> independent of the schedule. Early calls that were refused are
> counted by cause, outside the image.

**Why a tie's `Posted` may go.** A request published only to discover
a tie is granted at the same edge once the other master has had its
turn (ADR-0002 §4.4). No cut can fall between the two: both are
before any target after that edge, and neither is before a target at
or before it. So the published request of a tie is in no image, and
removing it changes none. A request published because the bus is
occupied is in images, and a closed start is never one of those: T4
asks for a free bus.

**Who knows the bounds.** The port has B(X) and P(X) and answers each
by its own call. The engine has the two limits and nothing else.

---

## 5. Offers, settlement and reset (ADR-0007 §5)

ADR-0007 §5 stands as written. The rule meets it in eight places.

1. **No early phase across a capture.** With an undecided capture
   P(X) is B(X) and no start is closed (T5). The offers of ADR-0007
   §5 are made and settled exactly as today.
2. **A capture that could still occur bounds everything.** The reset
   input is among the inputs of p3, so P(X) is at or before its next
   stage transition and its change floor. It is also in T5. So X
   takes no sample, makes no decision and starts nothing at or after
   the first edge at which a reset of X could be captured. This is
   L4 of ADR-0008, for every phase.
3. **The receiving record is constant inside the limit.** ADR-0007 §5
   settles "every edge before its limit" because "inside its limit
   the record is constant". For an asynchronous decision the limit is
   `sample_until`, which is P(X), and p3 is what makes the record
   constant before it. The sentence holds with the larger limit. The
   reset is read from its record at each edge, so p4 does not enter.
4. **Settlement is by the limit the run reached.** For a run whose
   inputs carry an undecided capture, item 1 takes precedence: take any
   existing grant receipt first and apply ADR-0007 §5 at B, including
   its settling returns for blocked and dormant offers. Otherwise a run settles the
   edges before `sample_until` when the master's `now` reached it. A
   run that ends at a start at g, due and published or early and
   refused, with g below `sample_until`, settles the edges before g:
   the core has made every decision before its own `now` and none
   after. A run that returns `Bound` because the step budget ran out
   settles nothing, as today. None of it is state: from a cut the
   limit of the last settling run is the cut (ADR-0007 §5).
5. **`abandon` of X after X's early starts.** T5 places each early
   start of X before the next asynchronous transition and the reset
   change floor of X. In exact mode they were granted before that
   edge too. `abandon` finds the record and the reservations exact
   mode has.
6. **`abandon` of Y after X's early starts.** A reset of another
   master Y, accepted at an edge X has passed, reads Y's record and
   every reservation Y owns, to find the edge at which Y is free.
   Revision 1 protected only X. R-ADR9's counterexample: Y has a cycle
   on b that retired in its call, with its `end` at 40. A map change
   has since closed Y's route to b, so γ(Y, b) is far away and X
   starts on b at 42 while Y stands at 30. The one reservation of b
   now names X. A reset of Y accepted at 35 finds no reservation of
   its own, and `abandon` answers 35 where exact mode answers 40.
   T4 (b) forbids that start: the reservation X would replace is Y's
   and its release, 40, is after the present edge. X starts on b only
   in an entry at or after 40, and by then no reset of Y can be
   accepted before 40. Scenario (aa).
7. **The start frontier survives a reset.** SF(Y) for a master inside
   a cycle is that cycle's `end`. A reset accepted inside it frees the
   master at the later of the acceptance and that `end` (step 4),
   which item 6 keeps readable. So a start that was closed against
   SF(Y) stays ordered after Y is reset: scenario (w).
8. **A master held in reset** starts nothing and samples nothing. Its
   start frontier is the later of its `now` and the present edge.

---

## 6. The lookahead of ADR-0008

- **A closed start and its effect are two decisions.** T1 to T8 grant
  the start. L1 to L7 then decide the effect, in the same `cycle`
  call for a result-first timing and in `finish` after the sample
  otherwise. A closed start whose effect is refused leaves a Granted
  record and a pending effect at e. That is a change bound for the
  others and a source of the loop at e, as any pending effect is. The
  effect is quiet, so it lowers neither of the caller's bounds
  (§2.7). The core stands at its result and takes no later phase
  before it.
- **L3 reads the reservation the closed start just made** (C2). The
  two rules do not need each other's verdicts.
- **G5 stands as written.** ADR-0008 §3.3 G5 says "The bound does not
  move: `until()` is unchanged by a lookahead." `until()` is still the
  shared bound (§4.1). Revision 1 had changed its meaning and restated
  G5. Revision 3 does not.
- **The horizon uses the start frontier** (§2.6). H(X) is never lower
  than under ADR-0008. On the full machine 0.011 million Z80 cycles a
  second are refused by `F(68000)` plus the lead (`R-K12`), and some
  of those now look ahead.
- **A core that runs to the edge of its floor is refused more
  effects.** The Z80's sample floor and its effect horizon are the
  same number, SF(68000) plus 84. A sample 45 ticks before a result
  can pass where the result does not. The model shows it: change
  passes rise from 0.06 to 0.16 million a second on the both-CPUs
  workload while entries fall from 3.36 to 1.06 (§14). The pass
  applies one effect and the master is entered once, where today it
  is entered for every phase. Under J2 alone they rise to 0.27, and
  with a short lead that is what makes J2 fragile (§14.5).
- **ADR-0008 r3.3 is accepted, and T2 reads it.** T2 asks for
  "covered". Under r3.3 a 68000 fetch beside a hold engine is covered
  through `Shared(68000, main bus)`, for the caller that is the latch's
  master on that bus (C3). A closed 68000 start is exactly that
  caller on that bus, so C3 holds for it as for a due one. `Shared`
  orders the hold engine's beat against the fetch by the main-bus
  reservation, and T4 (e) keeps a closed start from making that
  reservation at or after the edge a claim could exist. Until K3a
  lands, the fetch is not covered beside a hold engine, is not closed
  either, and the 68000 gains little on the full machine from J3. J2
  does not read "covered" at all.

---

## 7. The device view (ADR-0008 §8.1)

ADR-0008 §8.1 D2 ends: "What orders a start against a hook is the
start bound, as on main. This ADR does not touch it." This ADR
touches it, so the view has to be looked at again.

The view shows two things: occupancy and the open wait. The open wait
is safe as it is. A closed start is never an open wait, and a start
that can be one is a device target's and is not early. Occupancy is
not safe: it shows "for each bus, its owner, its release, a hold and
a TAS lock", and after a closed start at g the arbiter holds an owner
and a release that exact mode has not produced at any edge before g.
A hook at an edge before g would read them. Scenario (f).

**D4. A device sees a bus only as a hold.** The view's occupancy row
becomes:

| the view shows | read from | why an early start cannot change it |
|---|---|---|
| **holds**: for each bus, whether a hold stands on it and whose | the arbiter's hold | a hold begins and ends at a change edge, by a device's own call. No start that a claim's predicate reads is closed at or after the edge the claim can exist (T4 e), so every hold begins against the reservations exact mode has |
| **the open wait**, as in ADR-0008 | the record | unchanged |
| **occupancy, for a watcher only**: the row of ADR-0008 D1, for the buses of its read set | the reservations | no start it reads is early (T4 f) |

The owner and release of a master's cycle, and its TAS lock, leave
the view of every device that is not a watcher of that bus.
`main_free` goes with them.

**D5. A device with a claim takes a bus by asking.** It does not read
whether the bus is free. While its claim stands (§2.4):

1. **The composition finds the edge.** It evaluates the claim's
   acquisition predicate on the arbiter's reservations and makes the
   answer, no earlier than the present edge, a source of the loop.
   This replaces the term `view.main_free().max(at)` that
   `Chips::next_change` computes today. The device's other deadlines
   stay the device's: video, the open wait, I/O, the cartridge, the
   SVP.
2. **The hold begins in the device's hook, where it begins today.** In
   the change pass of that edge the loop applies the effects of the
   edge first and then runs the hook. The device asks for the hold at
   the place in its hook where `hold_main` is called on main: after
   its I/O, SVP and cartridge steps and **before it clocks its own
   dot**. The composition grants it if the claim still stands and the
   predicate allows the edge, and the device records that it holds
   (`dma.held`). The wake of its master, its beats and its release
   keep the order they have in `Chips::change`.
3. **A claim is asked again each time.** An effect of the same edge
   can clear it: a command word that cancels the transfer. Then no
   hold begins and the source goes. A claim that an effect of this
   edge made true is found by the same hook, at the same edge, as on
   main.
4. **A device with no claim and no watcher declaration cannot ask**
   (W5).

The claim is a pure function of device state, asked where the deadline
query is asked, so it adds no state and no image changes. The edge is
the one the device finds today by reading the release and publishing
it, because the predicate is the same function.

**What the predicate reads is exact mode's.** At an edge c at which
the claim stands, c is at or after K(b, X) for every (b, X) in the
read set. So no start of X on b at or after c was closed (T4 e), and
every reservation the predicate reads was made at an edge before c in
both modes, or by a due grant. A reservation it would have read and
that an early start replaced was spent: its release was at or before
the present edge of that start, so at or before c, and the predicate
answers the same without it. A reservation outside the read set, a
Z80 cycle on the sound bus, is not read at all. Scenario (ad) has both
directions of the bridge.

**D6. The view argument, restated.** A lookahead moves a retirement
earlier in host order (ADR-0008 D2). An early start moves a grant
earlier. The view shows neither: for a closed cycle it shows nothing
at all, where under ADR-0008 it showed the reservation. A device that
needs to follow a master's cycles, as a bus snooper would, is a
watcher, and the starts it follows are not early.

**The other readers of a reservation.** Checked against main at
`a504b3b`, in the manner of ADR-0008 §8.1:

| reader | what it reads | can it tell an early start? |
|---|---|---|
| a device's hook and deadline query | on main, the occupancy row of the view | yes, today. Closed by D4 |
| `hold_main`, `main_free` | the reservations of the claim's read set: on main, the main bus and the sound bus while the 68000 owns it | yes, today, at any hook edge. Closed by D5, T4 (e) and T4 (b): read only under a claim, and then exact mode's |
| `Port::abandon`, for a master other than the caller of the early start | that master's record and every reservation it owns, on the two buses and on the SVP's resources | it could, if its reservation had been replaced before its release. Closed by T4 (b) (§5, item 6) |
| `svp_available` | the reservations of the SVP's two resources, which `Port::reserve` writes for a cycle on the SVP target and for a DMA beat in the SVP's address ranges | it could, if such a cycle started early. The SVP is a watcher of both (§2.4). Neither writer is ever closed besides: one is a device target and the other a hold engine's beat |
| another master's `cycle` | the reservations of its route, through `earliest` | no. It is not granted on the bus before γ (T4 d). A request it publishes earlier computes an `earliest` from a later reservation than exact mode has at that host moment. That value chooses the host order and nothing else, and it converges on the same grant |
| the loop: sources, the stop cause | every record and reservation | host order and counters only |
| counters | written from grants | no path back |
| observers and probes | events by value | no path back but a stop (T7) |
| save, restore and the host's reads | every reservation, at a cut | no. Every early start is before the cut, so the reservations at a cut are exact mode's |
| the audit table | everything | it keeps the exact schedule |

---

## 8. Exact mode, Inspect and lockstep

- **The exact table is unchanged and stays the reference.** Under it
  every master is influenced by every other and is entered with one
  step at its own next phase. P(X) is B(X) and every call is due (T7
  states it so that no implementation has to derive it). Exact mode
  executes what it executed before, in the same order, and writes the
  same images. The engine edit of §4 changes nothing there: a core
  that is entered at its start makes a due call.
- **Fast runs are permitted the same early phases observed or not, and
  do not make the same entries** (Q6). Revision 1 claimed both, and
  the second was false before this ADR: main asks the VDP adaptor for
  its deadline with `deferred` true in `Play` and false under an
  observer, so an observed run has a loop source at every dot. What
  this ADR must not do is let that reach a permission. Floors read
  semantic deadlines (§2.6), so a start or a sample that is early in
  `Play` is early under an observer, and the lockstep streams, which
  need an observer, exercise the batches `Play` runs. Entry counts
  are compared only between runs with the same table, the same
  observer setting and the same split plan.
- **Lockstep compares what it compared** (ADR-0002 §7): per-master
  streams, per-resource application streams, reservation streams and
  the state hash at canonical cuts, with cuts placed inside an early
  batch (test 5). Streams are kept per master and per resource, so
  the host order of callbacks is not an oracle.
- **The audit table checks the floors, not the verdicts.** It keeps
  the exact schedule, so it never goes early. At every pass it
  computes every floor the fast table would use and records each as a
  **promise**. A promise says: no event of this kind, for this
  subject, at an edge in [e₀, f). The audit checks a promise against
  the events it is about, for as long as it lives, and no longer.

  | floor | the promise | checked at | the subject it binds |
  |---|---|---|---|
  | SF(Y) | Y publishes no request and is granted no cycle before f | every publication and every grant of Y | requests of Y not yet published at the pass. A request that was already Posted is bound only by its own edge |
  | ρ(Y, b) | no request of Y is published on a route that uses b, or re-decoded onto b, before f | every publication, and every re-decode of a Posted request | future publications and existing Posted requests re-decoded onto b |
  | γ(Y, b) | Y neither receives nor inhibits a grant on b before f | every grant or inhibiting waiter decision on b | every request of Y, Posted or not |
  | K(b, X) | no claim whose read set holds (b, X) becomes true before f | every edge at which a claim goes from false to true | the claim |
  | C(S) | no member of S changes, and no semantic deadline of a member moves, before f | every change of a line, a map bit or a claim, and every moved deadline | the members |
  | P(X), p4 | a sample of X at s in [e₀, f) reads what the pass would have handed | every sample of X, by comparing the value read at s with the value read at the pass | the handed value |
  | semantic deadline d | the device changes no line, claim or wait before d | every hook | the device |

  **The life of a promise.** It lives from its pass until the first
  of: the present edge reaches f, which fulfils it; the run reaches
  its target or the target is lowered; a host event is applied; a
  restore. The last three end an **epoch**: every promise is dropped,
  and the next pass makes new ones from the state it finds. A floor is
  clipped by the target and by the next host event (c3, p1, p2), so
  it never promised anything past either. Revision 1 checked every
  floor an earlier pass had computed, for ever. R-ADR9 showed what
  that conflates: a floor for the next publication is not a floor for
  the grant of an old request, and a floor computed before a host
  input has other premises than one computed after.

  **Publication and grant are separate events.** A request may be
  published before γ and granted at or after it. SF and ρ are checked
  at publication. γ is checked at grant. An absent γ, on a bus with a
  hold, a lock or an open reservation, is no promise.

  Compare successive floor values only where the lemma guarantees
  monotonicity for the same subject and premises (for example SF).
  A standalone semantic deadline assumes the device is left alone:
  a delivered write ends that premise before the affected hook. C
  still checks the dependency change at the write edge. Recompute the
  deadline there. A newly conservative bound does not by itself
  falsify an earlier event promise whose premises still hold.

  **Closed responses** are checked at every grant of an entry that
  has one: the timing equals the timing routine's answer from its
  declared inputs.

  A failure is an `AuditError` that names the floor, the subject, the
  pass and the edge. It is raised by the event and not by a difference
  in values, so it is found when fast and exact would agree by
  coincidence.
- **Stops (ADR-0002 §7.1).** A stop request can lower the run target
  below a phase that was already executed early. The pass is then
  provisional. To keep provisional passes as rare as today, a run
  with a stopping probe armed has no early phase (T7). The cut time
  found is the same either way (§7.1, rule 6). A device that can stop
  the run keeps the path it has: the image is saved first and the run
  is replayed to the stop edge under that target.
- **Deterministic counters.** Phases by kind, grants and effects
  resolved do not change. Scheduler entries, steps per batch, stops
  by cause, `lookahead`, `posts` and the `PostedTie` refusals change,
  and their baselines change in the PR that lands each step.

---

## 9. Cuts, save and restore

- **No state is added.** SF, ρ, γ, K, the floors and P are
  bookkeeping of one pass. The claim is a function of device state
  that exists today.
- **A cut never follows an early phase it should precede.** Every
  early phase is before T. At the cut each master has executed
  exactly the phases before T, as ADR-0002 §7 requires, in either
  mode: an early phase was a phase before T, and a refused one is
  executed when the loop reaches it, before the loop ends.
- **A cut holds no trace of a refusal** (Q5). The master is Running
  at its start's stop point with an Idle record and its announcement
  flag clear, as in exact mode, which has not reached that start.
- **The announcement flags keep their meaning.** `announced` and
  `before_probed` are in the image today. A core sets one when it
  announces at a stop point below the limit for that stop point, and
  when it receives an early grant. Nothing else sets one (§4.1).
- **After a restore** nothing is early until the first entry computes
  its floors from the image.
- **Split invariance.** Which phases run early depends on where the
  run targets fall. The streams, the image at every cut and the
  schedule-independent counters do not.
- **Savestate compatibility.** The set of images, and what each
  means, is main's. Test 5 pins image hashes on the tree before the
  engine edit, and the tree after it must reproduce them.

---

## 10. The VDP as third master

- **No VDP port start is closed.** Its entry is `Other` and its
  response reads the device.
- **FIFO waits.** A 68000 in an open wait starts nothing. The Z80
  keeps running on its own RAM, now with closed starts, bounded by its
  samples.
- **A DMA hold.** The hold engine's claim becomes true at a change
  edge: the effect of the command word that arms it, or an edge of
  the VDP's own, which its semantic deadline covers. The first is a
  write to a VDP port, which is on the general path: it is applied
  under E1, with the 68000 stopped at its result if the 68000 wrote
  it. The claim floor is the least of the VDP's semantic deadline, a
  granted write to its ports, and SF plus the lead of each master
  that can write them: 84 ticks for the 68000, 135 for the Z80
  through the bridge. A 68000 start on the main bus at or after that
  floor is not closed, so the hold begins against the reservations
  exact mode has, at the same edge. The hold waits for both things
  its predicate reads (§2.4, §7 D5): the main bus, and the sound bus
  while a 68000 aperture cycle owns it. It does not wait for a
  bridged Z80 cycle's tail on the sound bus.
- **While the hold stands** the 68000 starts nothing (`../../crates/top-core/src/md/board.rs`
  rule 2), and a beat is never early (T8).
- **A bridged Z80 cycle** is not closed (T2). It is granted by
  arbitration at an edge at or after γ(Z80, main bus), which is what
  the 68000's closed starts were checked against.
- **The hook is edge-insensitive**, as ADR-0008 §8 requires. Fewer
  entries mean fewer loop passes, and the deadline query runs once a
  pass.

---

## 11. Scenarios the rule must forbid

Edges are in ticks. A 68000 clock is 21 and a Z80 clock is 45.

(a) *A bus another master can request, with no lead* (T4, ρ). The
68000 holds the main bus from 0 to 84 and then has two idle clocks:
its next start is at 126. The Z80 stands at 45, its next start. It
reads the bank window: the bus is busy to 84, so it is granted at 90
and holds the main bus to 258. The 68000's start at 126 must wait for
258. A 68000 that started early at 126, because the Z80's lead to any
*change* is 135 ticks, takes the bus from 126 to 210 and the Z80 is
granted at 225. Under T4, γ(Z80, main bus) is the first Z80 edge at
or after the later of 45 and 84, which is 90, and 126 is not before
it. This is the objection of ADR-0008 §15.

(b) *A tie on the bus* (T4, strictly). The 68000 runs back to back
and its next start is at 315. The Z80's next start is at 315 too, and
315 is an edge of both clocks. If the Z80 wants the main bus, the two
are contenders and the arbiter chooses (E4). γ(Z80, main bus) is 315,
and 315 is not before it. A rule with "at or before" grants the
68000 without asking.

(c) *A map bit* (T3). Master W stands at 10 with a granted write to
an ownership bit that X's decode reads: its effect is at 84. X stands
at 20 and wants to start at 100 a cycle the bit redirects. Decode is
live at the start (ADR-0002 §3.4). Started early, before the write at
84 is applied, the cycle is routed by the old map. The write is a
scheduled change of a member of δ, so C(δ) is 84 and the start waits.

(d) *An effect still pending on the same bus* (T4, retired). The Z80
writes work RAM through the bank window: granted at 90, effect at
225, main bus held to 258. The 68000's next start is at 273, a read
of the same word, and under ADR-0008 its effect would be looked ahead
in the call. If the start at 273 were granted while the write of 225
is unapplied, the read would return the old word. The Z80's
reservation of the main bus has ended, so the bus is free; what is
missing is its effect. T4 asks that every reservation another master
made on b has had its effect applied.

(e) *A hold begins* (T4, K). The VDP's semantic deadline is 100, at
which its DMA engine will claim the main bus. The 68000 holds the
bus from 84 to 168. In exact mode the claim stands from 100, the hold
begins at 168, and the 68000's start at 168 is refused: the change
comes before the start (E2). A 68000 that started early at 168 holds
the bus to 252 and the hold begins 84 ticks late. K(main bus, 68000)
is 100, and 168 is not before it.

(f) *A hook that reads occupancy* (D4, Q7). A device has a scheduled
edge at 100, where its hook latches the release of the main bus. The
68000 holds the bus from 84 to 168. Nothing claims the bus and no
reset is pending, so the 68000 starts early at 168 and at 252. In
exact mode the hook reads 168. In the fast run the arbiter holds the
reservation of 252 and the hook reads 336. The latched value is in
the image at a cut. Under D4 the view has no release to latch.

(g) *A sample past a line change* (p3). The Z80 is granted at 0 and
samples the bus request at 90. The 68000 stands at 0 and starts a
write to the bus-request register, with its effect at 84. In exact
mode the sample at 90 sees the request and the Z80 gives up the bus
at 135. A Z80 that sampled early, before the 68000 was run, saw
nothing. The floor is SF(68000) plus 84, which is 84, and 90 is not
before it. With the 68000 standing at 21 the floor is 105 and the
sample is taken: no write can land before 105.

(h) *A change already on its way* (p3, c1). ADR-0008's scenario (t),
for a sample. A device D drives X's interrupt line and publishes its
next change at 200. Master W has a granted write to D's reload
register with its effect at 20, which will move the change to 30. X
samples at 40. W's start frontier plus its lead is beyond 100. The
granted write is a scheduled change of a member of Dep, so the floor
is 20.

(i) *A start frontier is not a phase frontier* (§2.6, c2). The Z80
stands at its sample at 225, inside a cycle that ends at 270. Its
start frontier is 270. A pin it drives from that sample changes at
270: the bus grant, which opens the 68000's gate to the sound bus. A
floor that took SF(Z80) plus the lead of a *cycle*, 270 plus 135, for
that pin would let the 68000 decode an aperture address at 300 with
the gate closed. The pin follows a sample, so its floor is F(Z80)
plus its offset: 225 plus 45.

(j) *A gate that opens* (ρ, `Gated`). The Z80 samples the bus request
at 225, finds it asserted, and gives up the bus at 270. From 273 the
68000 may come through the aperture and take the sound bus. A Z80
start at 270 would collide with it. The Z80's own grant is what opens
the gate: once the pin change is scheduled it is a scheduled change
of the gate (c1), ρ(68000, sound bus) is 270, and no Z80 start at or
after 270 is closed. On main the engine has returned `Dormant` by
then. The rule does not rely on that.

(k) *A request that is already Posted* (T1). X published a request
at 100 because its bus was occupied to 180. Its grant belongs to
arbitration: it is re-decoded if a map bit changes (ADR-0002 §3.4,
rule 4) and it contends at 180 with whoever else is there. Granting
it from X's own call at 180, ahead of the others, skips both.

(l) *A target on two buses* (T2, C1). A 68000 cycle into the Z80
aperture uses the sound bus and appears in the bridge's stream. A Z80
cycle through the bank window uses both buses. Neither has one bus
that orders everything it touches. Neither is closed.

(m) *A start before its own sample* (T1). A Z80 cycle's sample is at
90 and the next cycle starts at 135. The sample is not before P and
the engine stops at it. The start at 135 is not attempted: the core
executes its phases in edge order, and a later start cannot overtake
an earlier sample.

(n) *A response that reads a device* (T2). The Z80 writes the YM2612
at 135. Its response depends on the chip's busy state, which a 68000
write through the aperture can change. Started early, it is timed
from a state the 68000 has yet to change. The entry is `Other` and
its response is not closed.

(o) *A response that reads state another master moves* (T2, §2.5).
Suppose a later refresh profile kept a counter that a DMA hold
resets, and a 68000 ROM cycle's wait depended on it (`../../crates/top-core/src/md/board.rs` lists
refresh state as a resource and leaves this open under U-0005). The
counter is then an object in the response's footprint. If only cycles
and holds of the main bus write it, it is witnessed by that bus and
the response stays closed. If anything else writes it, it is `Open`,
and no start that reads it is closed. Today the wait is a function of
the grant edge and nothing is read.

(p) *A reset decided before the start* (T5). The 68000 stands at 0
and writes the Z80 reset register: effect at 84, captured by the Z80
at 90. The Z80's next start is at 135. In exact mode the Z80 is in
reset at 135 and starts nothing. Its reset floor is SF(68000) plus
84, which is 84, and 135 is not before it.

(q) *A lock, a hold or an occupied bus* (T4). A TAS has read its
byte and the arbiter holds the bus for the write half. Another
master's start on that bus is not closed, whatever the floors say:
the bus is not free. Nor is a start on a bus a hold stands on.

(r) *An undecided capture* (T5). ADR-0008's scenario (h). The core
stands at a stop point with a capture it may not yet decide. It
returns without calling `cycle`.

(s) *A cut inside the batch* (T6, p1). The run target is 150. The
68000 could start at 168 under every other condition. A start at 168
is a phase at or after the target and belongs to the next run.

(t) *A host event* (T6, p2). A cost-ratio event is pending at 500.
Every lead was computed with the old ratio. No floor reaches past
500, and no start or sample at or after 500 is early.

(u) *A stop behind an early phase* (T7). With a breakpoint armed the
68000 starts early at 252 and the Z80 then raises a stop at 90. The
pass is provisional and is replayed for every such stop.

(v) *A hold engine that starts early* (T8). A beat that ran ahead of
the VDP's own edges would move the engine's published release and its
FIFO admissions, which a hook reads. L7's reason, for a start.

(w) *A frontier across a reset* (§5, item 6). ADR-0007 §5's scenario
(k), in clocks of the master: Y's cycle is granted with its effect at
38 and its `end` at 40. A reset is accepted at 35 and released at 37.
X started a cycle early at 39 on a bus Y can reach, against SF(Y) =
40. If the reset let Y restart at 37, Y's first fetch could request
that bus at 37, before X's start. It cannot: Y is free at 40.

(x) *An early refusal that publishes* (Q5). The 68000 stands at a
start at 168 on a VDP port, with the shared bound at 150 and the run
target at 160. The call is early and is refused. A port that
published the request, or an engine that returned `Blocked`, leaves a
Posted record and the mode Waiting in the image at 160. Exact mode
has an Idle record and the mode Running. After the request is granted
the traces agree, so only a comparison at the cut finds it.

(y) *An effect applied under E1 against the wrong bound* (Q3). X's
private bound is 300 and its shared bound 100. X writes a register
that drives a line: effect at 184. Judged against the private bound,
the effect is "before the bound" and is applied inline. Master Y
samples that line at 150 and has not been run. E1 asks for Y's
frontier, which the shared bound carries and the private bound does
not. `until()` is the shared bound, so a port that judges E1 against
`until()`, as main's does, cannot make this mistake.

(z) *A waiter with priority* (T4 d, W8). On a bus whose arbiter gives
a waiting request the bus at the holder's release, Y publishes at 45
while X holds the bus to 84. Y is granted at 84. X's back-to-back
start at 84 must lose. A rule that assumed "no request is granted
inside a reservation, so the next start is safe" would grant X. That
arbiter does not declare that waiters do not inhibit, so γ(Y, b) is
ρ(Y, b): the present edge for a Posted request. 84 is not before it.

(aa) *A reset reads a reservation that was replaced* (T4 b; R-ADR9
R1). In clocks of the masters. Y has a cycle on b that retired in its
call, its effect applied, with one sample left and its `end` at 40. A
map change has since closed Y's gate to b until 60, so γ(Y, b) is 60
or later. X stands at 30 and so does Y. X could start on b at 42: b is
free at 40, Y's effect is applied, 42 is before γ. The one reservation
of b would then name X. A reset of Y accepted at 35 calls `abandon`,
which finds no record and no reservation of Y, and answers 35. The
reset is released at 37 and Y starts again on another bus at 37. Exact
mode answers 40. Under T4 (b) the reservation X would replace is Y's
and its release, 40, is after the present edge, 30. The start is
refused. Entered again at or after 40, X may start, and by then no
reset of Y can be accepted before 40.

(ab) *A refused start that the core has already announced* (§4, Q5;
R-ADR9 R2). The Z80's next fresh start is at 168. The run target is
160 and the step budget is large. Under revision 1 the core stood at
168 with `until` at P, called `request`, which emitted `Before` and
set `before_probed`, and then called the bus, which refused because
168 is not before the target. The image at 160 has `before_probed`
set, and an observer has a `Before` at 168 that precedes the cut.
Exact mode never reached that start. The 68000 has two more ways: a
micro-operation with no request charges and commits, and an odd word
address faults, both before any bus call. Under §4.1 the start is
compared against `until`, which is the shared bound and is at most
160. The core returns `Bound` under J2. Under J3 it calls without
announcing, is refused, and returns `Bound` with every flag as it was.
The two arms that touch no bus are never an early call: they run
below `sample_until` or not at all.

(ac) *A sample that is right at one edge and stale at the next* (p4;
R-ADR9 R3). The VDP drives the Z80's interrupt line at s. The change
pass at s applies it, and the Z80 is entered at s with a sample at s
and another at s + 135. Under E3 the sample at s reads the old level
and the one at s + 135 reads the new. The receiving record is constant
from s on and no change is scheduled, so p1 to p3 allow s + 135. If
the entry hands the core the level read at s for the whole run, the
second sample reads the old level and the interrupt is missed. p4 ends
the run at s + 1. The same happens with the bus request written by a
68000 cycle whose effect is at s, with the 68000's interrupt level,
and with a pulse: a line that rises at s and falls at s + k has its
fall as a scheduled change (c1), and its rise is p4.

(ad) *A claim with two things to wait for* (§2.4, D5; R-ADR9 R4).
*One way.* The 68000 writes the Z80's RAM through the aperture,
granted at 84, and that cycle reserves the sound bus to 189 and
nothing on the main bus. A DMA claim stands from 100. A predicate that
read the main bus alone finds it free and begins the hold at 100,
inside the 68000's cycle. Main waits for 189. *The other way.* A
bridged Z80 read is granted at 0, with its effect at 135, the main bus
released at 168 and its `end` on the sound bus at 270. The claim
stands from 100. Main begins the hold at 168. A predicate that waited
for every sound-bus reservation begins it at 270, 102 ticks late. The
read set (main bus, any) and (sound bus, 68000) gives 189 and 168.
*And an early start.* The Z80 runs on its own RAM ahead of the loop.
Its reservations of the sound bus are not in the read set, so the
claim floor does not bound them and the predicate does not read them.
The one it replaces, if the 68000 left it, was spent (T4 b).

(ae) *A probe that answers `NEVER`* (§2.1, §2.3; R-ADR9 R5). The
68000 is inside a TAS: it has read its byte and the arbiter holds the
main bus for the write half. The Z80 is Posted with a bank-window
read. For that request `earliest` answers `NEVER`, because a lock
stands. A floor built on it puts SF(Z80) and γ(Z80, main bus) at
`NEVER`, and every 68000 start after the TAS is closed. The write
half is granted at 84 and releases the lock at 168. The 68000 then has
two idle clocks, and its next start is at 210. In exact mode the Z80
is granted at 180, the first edge of its clock after 168, holds the
main bus to 348, and the 68000's start at 210 waits for it. Started
early at 210 against a floor of `NEVER`, the 68000 takes the bus and
the Z80 is granted later. With SF(Z80) at the present edge and γ read
from the main bus alone, γ is 180 once the write half has reserved the
bus to 168, and 210 is not before it. The same with a DMA hold in
place of the lock, and with a bridged probe blocked by a hold on the
other bus of its route.

(af) *A waiter that inhibits before it is granted* (T4 d, W8; R-ADR9
R5). On an arbiter with a handover, Y publishes at 45 while X holds
the bus to 84. The arbiter stops X's next cycle at 84 and gives Y the
bus at 90, the first edge of Y's clock. Y is granted at 90, so a floor
on Y's *grant* is 90 and X's start at 84 is before it. But X must not
be granted at 84: Y's request inhibited it. γ is a floor on grant and
on inhibit. This arbiter does not declare that waiters do not inhibit,
γ is ρ, which for a Posted Y is the present edge, and 84 is not before
it.

(ag) *A Posted request that is re-decoded onto the bus* (ρ, `Gated`).
Y is Posted at 45 on a route that does not use b, waiting for another
bus. Its reach of b is `Gated` by a map bit, and the gate is closed. A
write of master W, granted at 20 with its effect at 104, opens the
gate, and rule 4 of ADR-0002 §3.4 re-decodes Y's request onto b at
104. No request was published at 104. ρ(Y, b) is the change floor of
the gate, which is 104 by c1, so X's start on b at 105 is refused and
the one at 84 is not. A floor that looked only for publications would
have missed it.

(ah) *A deadline that depends on who is watching* (§2.6, Q6; R-ADR9
R9). On a quiet stretch of video the VDP adaptor answers the loop
with the next dot that can matter, 3,000 ticks away, in `Play`, and
with the next dot, 24 ticks away, under an observer. If the claim
floor and the 68000's interrupt floor read that answer, a 68000 start
at 84 is closed in `Play` and refused under an observer, and the
lockstep streams, which need an observer, never see the batch `Play`
runs. The floors read the semantic deadline, which is 3,000 in both.
The observed run still makes more entries: the loop has a source at
every dot.

(ai) *A device that takes a bus and has said nothing* (W5; R-ADR9
R6). Under revision 1 its bus was "watched", so no start on it was
early, and D5 refused its hold because it had no claim. The device
never ran its transfer, in either mode: equal, and wrong. Now it
either declares itself a watcher, keeps its row and its hold call and
works as on main, or the composition does not build.

---

## 12. Tests

Each runs fast against exact on every composition it applies to,
under ascending and descending rank, and in the split plans of
ADR-0004 §13. They are added to ADR-0002 §11. A test names the mutant
it must kill. A mutant is one edit to the composition. A test that
asserts something is early also asserts, by the `early_starts`
counter or by the count of samples taken at or after the shared
bound, that the run it compares did go early.

1. **The existing suites, with the rule on.** Every lockstep test on
   main, ZEXDOC and ZEXALL in the composition, both CPU corpora in all
   three plans, the oracle traces, the tests of ADR-0008 §10. No
   expected result changes. The schedule-independent counters equal
   their baselines.
2. **Bus contention sweep.** Scenarios (a) and (b). A Z80 read
   through the bank window, with its request swept over the 315 ticks
   of the two clocks' common period, against a 68000 that runs back
   to back, and against one with two and with four idle clocks
   between cycles. Equal reservation streams and grant edges. Some
   alignments start early and some refuse. Kills MS1, MS2, MS3.
3. **Sample sweep.** Scenario (g). A 68000 write to the bus-request
   register swept over 315 ticks against a Z80 running from its RAM:
   the sample that sees it, the grant edge and the 68000's first
   aperture cycle are equal. The same with the write already granted
   when the Z80 is entered (h), and with a stub device that drives an
   interrupt line and a reload register. Kills MS4, MS5, MS6.
4. **Reset.** ADR-0008's tests 2 to 5 again, with the starts and
   samples around the capture early where the rule allows. Scenario
   (p) swept over 315 ticks. Scenario (w). Kills MS7, MS8.
5. **Cuts, images and split invariance.** A cut at every tick across
   a batch that holds: a 68000 chain of closed starts, a Z80 cycle
   with its sample, an early start that is refused for a device
   target (x), one refused for contention (a), and one refused for a
   pending effect (d). At each cut, three runs: exact, fast with a
   step budget of one, fast with a large budget. The three images are
   byte-equal. Each is restored into a fresh instance in both
   directions and continued. Random bounds and run targets give
   identical streams, hashes and schedule-independent counters. The
   hashes are pinned before the engine edit and reproduced after it.
   Kills MS9, MS10, MS11.
6. **Decode.** Scenario (c) on the three-master fixture, with an
   ownership bit and a writer on another bus. On the Mega Drive: the
   boot select written through the bank window while the 68000 runs
   from ROM. Kills MS12.
7. **A pending effect on the bus.** Scenario (d), with the 68000's
   read at the first edge after the bridge's release and one clock
   later. Kills MS13.
8. **Holds, claims and the view.**
   - **8a, the sweep.** Test 10 of ADR-0008 with the 68000 starting
     early: the hold request swept across a chain of closed starts.
     The hold begins at the same edge fast and exact, and no
     reservation overlaps it.
   - **8b, the view.** Test 20a of ADR-0008, restated on D4: a stub
     device with a scheduled edge stores the whole view at every tick
     across a chain of closed 68000 starts, and computes its deadline
     from it. Stored values, published edges and the image are equal.
   - **8c, the back doors.** A test build hands the device the
     occupancy row it has today. The hook of scenario (f) must make
     fast and exact differ. A second device calls the hold without a
     claim and is refused in both.
   - **8d, a watcher and an undeclared taker.** Scenario (ai). A
     device declared a watcher of the main bus takes its hold with the
     calls it has on main, completes its transfer, and
     `early_starts` of the 68000 is zero while the Z80's is not. The
     same device with no declaration is refused when the composition
     is built.
   - **8e, the compound predicate.** Scenario (ad), both ways, swept
     over 315 ticks: a claim against a 68000 aperture cycle and
     against a bridged Z80 cycle, with the Z80 starting early on its
     own RAM in between. The hold begins at the edge the pre-J3 exact
     image records. Then with a TAS in progress, with an arming
     command word and a dot at the same edge, and with a claim, a
     release and a start at one edge.

   Kills MS14, MS15, MS16, MS29, MS30.
9. **Table mutants at construction** (§2.8). One at a time, each
   refused with the rule named: a reach declared `Never` that a bank
   value reaches (W2); a gate naming a bit the route does not depend
   on (W2); a δ missing the boot select (W3); a VDP port entry given
   a closed response (W4); a pin lead declared as a cycle lead (W6,
   by scenario (i) in test 3). Kills MS17, MS18, MS19.
10. **Audit, positive and negative.** The whole suite under the audit
    table reports no failure at any site of §8. A test arbiter that
    gives a waiter the bus at the holder's release, scenario (z),
    with the grant floor of §2.3 used in spite of its declaration: the
    audit names the grant, before any value differs. Kills MS20.
11. **Counters and modes.** `early_starts` is non-zero for both CPUs
    on the both-CPUs manifest and on the cartridge manifest.
    Baselines are pinned. `Play` and `Inspect` with no observer and
    no step budget make the same entries. With an observer attached,
    on the full adaptor with quiet-dot deferral active in `Play`
    (scenario (ah)): the image at every canonical cut and every
    canonical stream are equal across `Play`, observed fast and
    exact. `early_starts` is equal between `Play` and observed fast.
    Compare the private bound P at the same handoff with and without
    the observer to verify that observer-only service edges leave it
    unchanged (`semantic_floor_ignores_observer_only_service_edges`).
    This kills MS31. Treat entry counts and the J2 `Bus::sample_inputs`
    count of samples at or after B as per-mode diagnostics. An observer
    can clip B to a quiet-dot service edge while leaving P unchanged.
12. **The two limits and the early call, on the real engines.** Both
    corpora in all three plans, unchanged, on a bus that answers the
    default `sample_until`. Then each engine with a start at g and the
    shared bound at g − 1, g and g + 1 clocks, with `sample_until`
    far ahead, in `Play` and under a non-stopping observer: the image
    and the probe stream before and after a refused early call are
    equal, including `announced` and `before_probed`; an early grant
    has exactly one `Before`, ahead of the access; a due start is as
    on main. The 68000 with a micro-operation that has no request and
    with an odd word address at the start position: neither is called
    early, both run below `sample_until`. A device access that is
    Posted and retried is never an early call. A `Posted` to a due
    call returns `Blocked` as before. Kills MS11, MS21, MS27, MS28.
13. **Stops.** With a stopping probe armed `early_starts` is zero and
    no sample is taken at or after the shared bound, on a run that
    does both without the probe. The cut time found is equal under
    the fast and the exact table. Kills MS22.
14. **Overclock.** Every lead at its one-clock floor, at every
    remainder of the cost accumulator. A cost-ratio event inside an
    early batch (t). At 1/1 the result is bit-identical to a build
    without the rule. Kills MS23.
15. **E1 against the shared bound.** Scenario (y) on the fixture.
    Kills MS24.
16. **A handed value.** Scenario (ac). A line driven at s with the
    receiver entered at s, swept over s and over the receiver's next
    sample edge, for the Z80's interrupt and bus request and the
    68000's interrupt level; a pulse of every length from one tick to
    two clocks; and a 68000 write to a VDP register, already granted
    when the Z80 is entered, that moves the VDP's interrupt earlier.
    Kills MS32, MS6.
17. **A reset of the other master.** Scenario (aa) on the three-master
    fixture: the edge `abandon` returns and the first request after
    the reset are equal fast and exact, with the retired cycle's
    `end` swept across the early start, under both ranks. Then the
    reset offers of R-ADR9's cut checks: a capture at M1 T2 followed
    by a release on the decision edge, with one dismiss, the decided
    count kept across a restore, no offer in a later open wait, a
    Posted request cancelled, a closed grant kept with its effect
    exactly once, and a pending `Pin` revoked. Kills MS33, MS8.
18. **The grant floor under releases.** Scenario (ae) with a TAS, with
    a DMA hold and with a bridged probe; scenario (ag); and the
    fixture's handover arbiter for (z) and (af), which declares that
    waiters inhibit: a waiter at the release, and a waiter that
    inhibits at 84 and is granted at 90. And one case that needs no
    early start, for J1: the Z80's reset floor while the 68000 is
    Posted behind a DMA hold with a write to the reset register, the
    hold released at every tick of the Z80's next cycle (§15). Kills
    MS20, MS34, MS35.
19. **Promises.** A hold that is released and taken again inside one
    run, a gate that closes and opens, a host input in the middle of
    a batch, a lowered target: the audit reports nothing. Each of the
    audit's sites reports when its floor is mutated. A decreasing SF within an epoch is reported at the pass. A register
    write that brings a device deadline forward starts a new standalone
    deadline promise and is checked against the live dependency floor. Kills MS36.
20. **Old images.** The exact images and traces of tests 8a, 8e and
    17 are captured on the tree before J1 and are compared with the
    exact and fast runs of every later step. Lockstep between a new
    exact and a new fast cannot find an error the two share in the
    claim adaptor.

| mutant | the edit | killed by |
|---|---|---|
| MS1 | the grant floor ignores a master that can reach the bus | 2 |
| MS2 | a closed start at an edge equal to the grant floor | 2 |
| MS3 | the grant floor ignores the standing reservation, or takes the start frontier plus a lead | 2 |
| MS4 | a sample floor ignores the 68000 | 3 |
| MS5 | a sample lead one clock too long | 3 |
| MS6 | the sample floor ignores a granted, unapplied write | 3 |
| MS7 | a closed start with an undecided capture, or past the reset floor | 4 |
| MS8 | the start frontier of a master inside a cycle falls to the reset's release | 4 |
| MS9 | the private bound ignores the run target | 5 |
| MS10 | a closed start at or after the run target | 5 |
| MS11 | an early refusal publishes the request, or is stored as Waiting | 5, 12 |
| MS12 | the decode floor is not consulted | 6 |
| MS13 | a closed start on a bus with another master's effect pending | 7 |
| MS14 | the claim floor is not consulted | 8a |
| MS15 | the device view shows a cycle's owner or release | 8b, 8c |
| MS16 | a hold granted without a claim | 8c |
| MS17 | a reach narrower than the decoder | 9 |
| MS18 | a δ narrower than the decoder | 9, 6 |
| MS19 | a device target with a closed response | 9 |
| MS20 | a grant floor that ignores the arbiter's declaration | 10, 18 |
| MS21 | an engine returns `Blocked` for a `Posted` with `now` at or after `until` | 12, 5 |
| MS22 | an early phase with a stopping probe armed | 13 |
| MS23 | a lead taken from the nominal length under a cost ratio | 14 |
| MS24 | an inline effect under E1 judged against the private bound | 15 |
| MS25 | a hold engine starts early | 8a, by the stub's panic |
| MS26 | a Posted request granted from its owner's call | 2 |
| MS27 | a core announces before an early call | 12 |
| MS28 | a micro-operation with no request, or a faulted request, treated as an early call | 12 |
| MS29 | the acquisition predicate reads the main bus alone | 8e |
| MS30 | the acquisition predicate waits for a Z80 reservation of the sound bus | 8e |
| MS31 | a floor reads a service deadline | 11 |
| MS32 | the private bound without p4 | 16 |
| MS33 | a closed start replaces another master's unspent reservation | 17 |
| MS34 | the start frontier of a Posted master taken from its `earliest` | 18 |
| MS35 | the grant floor of §2.3 used on an arbiter whose waiters inhibit | 18 |
| MS36 | an audit promise kept across a host event, or checked against the grant of a request that was Posted before it | 19 |

A mutant that survives is a finding. An equivalent mutant is recorded
with the reason it is equivalent on this board. R-K12's F7 is the
warning: a sweep can pass with a wrong lead when no alignment makes
the lead bind, and a test that claims to kill MS5 must show the
alignment that does.

---

## 13. What code must change

No file below was edited by this ADR. No implementation code is given
here.

### 13.1 Files

| crate or tool | files | change | step |
|---|---|---|---|
| `top-core` | `src/md/mod.rs`, `src/md/effects.rs` | the table gains the sample and decision leads, the inputs handed by value (W6, W9) and, per device, the semantic deadline (W7). All of it joins the fingerprint | J1 |
| `top-core` | `src/md/scheduler.rs` | `source` yields the start frontier of §2.1 beside the own bound. `effect_horizon` and `sound_reset_floor` read it, not the source of a Posted master (§2.1, §2.6). The floors of every input. The audit promises of §8 for SF, C, P and the semantic deadline | J1 |
| `top-core` | `src/md/chips.rs` | the VDP adaptor answers its semantic deadline beside its service deadline | J1 |
| `top-bus` | `src/lib.rs` | `Limit` gains the private bound and `Bus` gains `sample_until()`, default `until()`. Docs of `Bus::until`, `Bus::cycle` and `Master::run` | J2 |
| `top-core` | `src/md/scheduler.rs` | the private bound per entry (§2.7), with p4 extending both existing one-edge clips of `run_master` to P while retaining them on B. `Port::sample_until`. `until()`, `inline_edge` and `peer_at_or_before` are unchanged. Settlement by the limit the run reached (§5, item 4). No private bound under the exact or audit table, with a stopping probe armed, or for a master above the Z80 | J2 |
| `top-m68000`, `top-z80` | `src/engine.rs`, `actions.txt` | a sample, an asynchronous decision and a stop point that touches no bus are compared against `sample_until`. A start and its announcement stay compared against `until`. No state changes | J2 |
| `top-core` | `src/md/mod.rs`, `src/md/effects.rs` | reach per master and bus, δ per master and address class, the closed-response mark per entry, the claims with their dependencies, predicates and read sets, the watchers, the arbiter's declaration. Validation W1 to W5 and W8, by the sweep that already runs V2 to V4. The verdict "quiet, covered, closed response" is computed once per route and carried with it, which is R-K12's plan item 3 | J3a |
| `top-core` | `src/md/scheduler.rs`, `src/md/chips.rs`, `tests/support/scheduler.rs` | `DeviceView` loses the cycle's owner, release and lock for every device that is not a watcher (D4); `main_free` goes. The claim as a loop source and the hold asked for in the hook (D5). The VDP adaptor declares its claim. The SVP is a watcher. The fixture's stub declares a claim | J3a |
| `top-core` | `src/md/board.rs` | the timing of a storage entry moves behind one routine that is handed its declared inputs (W4) | J3a |
| `top-m68000`, `top-z80` | `src/engine.rs`, `actions.txt` | the early call of §4.1: at a start at or after `until`, for a fresh request, `cycle` without an announcement; `Bound` on `Posted`; the flag set on a grant. No state changes | J3b |
| `top-core` | `src/md/scheduler.rs`, `src/exec.rs` | in `cycle`: the closed start (T1 to T8), γ by §2.3, the spent test, the `Before` probe emitted for an early grant, and the early refusal that touches nothing. `MasterCounters::early_starts` and the early refusals by cause. `AuditError` gains the floor variants and the promises for ρ, γ and K | J3b |
| `top-vectors` | `src/test_bus.rs`, `src/rig.rs`, `src/toy.rs`, `examples/m68000/bench.rs` | J2: none, by the default `sample_until`. J3b: §13.2 | J3b |
| `tools/md-bench` | `src/main.rs` | print the samples taken at or after the shared bound (J2) and `early_starts` (J3b) with the others | J2, J3b |
| `../../crates/top-core/src/md/board.rs` | the scheduler-facing rules | J1: the leads and the inputs. J3a: the reach of each master on each bus, δ per address class, the DMA claim with its read set, and a note at the Z80 bridge that the grant floor rests on "waiters do not inhibit" and is the start frontier if the handover says otherwise | J1, J3a |
| `top-time`, `top-state` | | none | |

### 13.2 Landing order

| step | lands together | gate |
|---|---|---|
| J0 | this ADR and its independent review | documentation checks |
| J1 | the start frontier in `source` and in the effect horizon; the leads, the floors of every input and the semantic deadlines; their audit promises. No engine change, no private bound | every gate of ADR-0008 K2 with digests, state hashes and images identical to main. Only `lookahead` and the counters it moves change. Tests 10 and 19 for the floors J1 has, and the part of test 18 that needs no early start: the reset floor with a Posted writer behind a hold |
| J2 | the two limits: `sample_until`, both engines, the private bound with p4 | tests 3, 4, 5, 13, 14, 15, 16, the J2 part of 11 and of 12; every J1 gate again; both corpora in all three plans; regenerated locks and the trusted-base check, with the same-continuation reason written only after test 5 reproduces the pinned hashes |
| **measure** | nothing lands | on the `both` and `full` manifests, under the same host conditions as R-K12: entries, change passes, samples at or after the shared bound, stops by cause and host instructions, before and after J2. Compared with §14. §18 says what the numbers decide |
| J3a | the device view of D4, the claim of D5, the watchers; the table columns with W1 to W5 and W8. No early start | every J2 gate with images identical to J2. Tests 8b, 8c, 8d, 8e, 9, 20, with the exact images of test 20 captured before this step |
| J3b | the early call in both engines, and the closed start | tests 2, 6, 7, 8a, 12, 17, 18 and the rest of 11; every J3a gate again; entries, `early_starts` and early refusals by cause on both manifests, with the grant floor and with γ forced to ρ |

J1 is a refactor with one small gain, and it corrects a term of the
reset floor that main gets right only by a margin (§15). J2 has the
first engine edit and, in the model, 41% to 55% of what J3 removes
(§14). J3a is a refactor of the device interface with no gain of its
own. J3b has the second engine edit and the rest.

**J2 touches no test bus.** A bus that does not implement
`sample_until` answers `until`, and a core on it compares everything
against one bound, as today. The corpora, the fuzzers and the rig run
unchanged, and they are the regression test for the engine edit.

**J3b, test code.** As in ADR-0008 §11.2 K2, every bus that keeps a
request between calls is audited for early calls. The rule each must
meet: an early `Posted` publishes nothing and consumes nothing. A bus
that never grants early needs only that.

| bus or master | where | what J3b does |
|---|---|---|
| `TestBus` | `top-vectors/src/test_bus.rs` | `cycle` classifies before it publishes or consumes a scripted answer: a call at or after the bound it enforces answers `Posted` and does neither |
| `BenchBus` | `top-vectors/examples/m68000/bench.rs` | respects the finite vector limit before an immediate read, write or `Pin` completion |
| `Scripted`, `BusContender` | `top-vectors/src/toy.rs`, `rig.rs` | masters. They make no early call, which is conforming |
| `LateBerr`, `OpenWait`, `Pins` | `top-m68000/tests/engine.rs` | each is given the limit it runs under and answers an early `cycle` `Posted` without recording it |
| `FuzzBus` (two) | `top-m68000/tests/fuzz.rs`, `top-z80/tests/fuzz.rs` | the save and restore points of each seed are compared before and after the engine edit, flags included |
| `DmaStub` as a master | `top-core/tests/support/scheduler.rs` | starts only when entered at its edge. Unchanged. As a device it declares a claim and loses its reads of occupancy (J3a) |

The pinned fast-table fingerprint changes in J1 and in J3a. The pinned
counters change in each step, with `grants`, `cycles` and `PostedBusy`
asserted unchanged separately so that a re-pin cannot hide a change in
them.

---

## 14. Expected saving

Nothing below is measured on an implementation of this ADR.

### 14.1 What revision 1 said, and what the review found

Revision 1's model counted 2.69 million entries a second for the
merged loop on `both`, where R-K12 had measured 3.34. It offered its
ratios and not its absolute numbers. R-ADR9 pointed out that the
missing 0.65 million is 19.5% of the measurement, that the ratios
survive only if the missing entries shrink with the modelled ones,
that neither was measured, and that the script was gone. All four
are right. Revision 3 measured.

### 14.2 What was measured (`trace`)

`md-bench both` on main at `a504b3b`, fast table, three emulated
seconds after one of warm-up:

| per emulated second, millions | 68000 | Z80 | both |
|---|---:|---:|---:|
| scheduler entries | 1.602 | 1.738 | **3.340** |
| of which stopped at the bound | 1.531 | 1.656 | 3.187 |
| stopped on a tie (`PostedTie`) | 0.071 | 0.025 | 0.097 |
| stopped at an effect the port would not apply (`EffectWait`) | 0 | 0.057 | 0.057 |
| bus cycles | 1.771 | 0.778 | 2.549 |

The total is R-K12's 3.34. With the board's external refresh switched
off in a scratch build the total is 3.224 (1.512 and 1.712), with no
tie at all: the phase of the two programs locks, and the count moves
by 3.5% with it. So no figure here is better than a few percent.

A scratch build printed every entry and every change pass with its
edge, its bound and where the master stood afterwards. Over 19.6
emulated milliseconds, with refresh on, 0.190 million entries a
second are a Z80 entered directly after itself at the edge of its own
effect.

### 14.3 The model, rebuilt and checked

`tools/adr9_entry_model.py` replays the phases of the two programs
through the merged loop: the sources, the tie rule, the shared bound
from the other master and from the next pending effect, the change
pass, the inline and lookahead conditions of the port, and the stop
points of both engines. **On the refresh-off trace it produces the
same record at every one of 64,348 positions**: the same master, the
same entry edge, the same edge afterwards, the same change passes.
Averaged over the fifteen phases the two clocks can have, it gives
3.36 million entries on `both` (1.61 and 1.74), against 3.34 measured
with refresh on, which is the refresh.

It has the two CPU loops and nothing else: no VDP, no hold, no FIFO
wait, no bus request, no reset, no host event, no step budget. Its
`device` workloads replace one data cycle per iteration of each loop
with a device target, 0.41 and 0.37 million a second, near the 0.45
of `full` (`R-K12`). `gaps` is a 68000 loop with eight idle clocks in
seven cycles. It is not revision 1's `gaps`, whose program is lost.

**What revision 1's model missed.** The same model with revision 1's
assumptions gives 2.79 on `both`. It does not give 2.69, and the
difference of 0.10 cannot be traced without the old script. The rest
is three things, each switched on alone and together (`model`):

| on `both`, millions of entries per emulated second | |
|---|---:|
| revision 1's assumptions: a master stops only at a start or a sample | 2.79 |
| + the engines stop at points that touch no bus (the 68000's idle clocks, the start of a Z80 internal cycle) | +0.34 |
| + a master's bound is clipped at its own pending effect, and a Z80 read or write has its effect at its `end`, not before its sample | +0.15 |
| + the two together | +0.04 |
| + the Z80 clock-edge refusal of R-K12's F8 | +0.05 |
| the merged loop | **3.36** |

Revision 1 had named F8 and "the engines' other stop points" as
candidates. F8 is the smallest. It had also assumed that every Z80
memory cycle has its result before its sample. On main only a fetch
does.

### 14.4 The rule on the calibrated model

The rule as revision 3 states it, including two conditions revision
1's model left out: the decode floor of a 68000 ROM address (T3) and
the DMA claim floor (T4 e), both at SF(Z80) plus 135.

| scheduler entries, millions per emulated second (`model`) | merged | J2: the private bound | J3: the whole rule | J3 on an arbiter whose waiters inhibit (γ = ρ) |
|---|---:|---:|---:|---:|
| `both` | 3.36 | 2.38 (−29%) | 1.06 (−69%) | 1.64 (−51%) |
| `both`, device | 3.41 | 2.68 (−21%) | 1.68 (−51%) | 2.14 (−37%) |
| `gaps` | 3.48 | 2.30 (−34%) | 1.36 (−61%) | 1.53 (−56%) |
| `gaps`, device | 3.52 | 2.59 (−26%) | 1.83 (−48%) | 2.08 (−41%) |

| change passes, millions per emulated second (`model`) | merged | J2 | J3 |
|---|---:|---:|---:|
| `both` | 0.06 | 0.27 | 0.16 |
| `both`, device | 0.47 | 0.58 | 0.53 |
| `gaps` | 0.06 | 0.24 | 0.22 |
| `gaps`, device | 0.42 | 0.53 | 0.50 |

Loop passes, entries and change passes together, fall by 16% to 28%
under J2 and by 41% to 64% under J3.

**So the ratio survived, and for a reason.** Revision 1 said 43% to
67% for J3. The calibrated model says 48% to 69%. The entries
revision 1 did not count are entries the rule also removes: a stop
point that touches no bus moves to the private bound, and a start at
the edge of the caller's own effect is closed. That was R-ADR9's
second hypothesis. The absolute numbers did not survive: J3 on `both`
is 1.06 and not 0.88. **J2 is larger than revision 1 said**, 21% to
34% and not 16% to 19%, for the same reason.

Three more runs, same row order:

- With the claim floor applied to every 68000 start, as beside a
  VDP: 1.11, 1.73, 1.36 and 1.83. One or two points.
- With closed starts also held under the private bound: 1.11, 1.79,
  1.36 and 1.91. Two or three points on `both`, none on `gaps`.
  Revision 1 said the reach beyond P was a quarter of the saving on
  `both`. With T3 and the claim floor in the model it is not.
- Without the second row of §2.1, the start frontier at `now` inside
  a cycle: 1.19, 1.87, 1.63 and 2.01. That row is worth four to eight
  points, and it is the row T4 (b) protects.

### 14.5 What the two `placeholder`s are worth

Both device workloads, with the claim floor, by the lead of a 68000
write and of a bridged Z80 write in ticks. Each row is against the
merged loop at the same leads, which itself makes more entries as the
reset lead shortens (`model`):

| leads | merged, millions | J2 | J3 | J3, γ = ρ |
|---|---:|---:|---:|---:|
| 84 and 135, as on main | 3.41, 3.52 | −21%, −26% | −49%, −48% | −37%, −41% |
| 63 and 135 | 3.53, 3.62 | −13%, −23% | −49%, −47% | −34%, −40% |
| 42 and 135 | 3.64, 3.71 | −7%, −19% | −48%, −46% | −33%, −38% |
| 21 and 45, one clock each, the least a lead can be | 3.67, 3.77 | −5%, −14% | −35%, −36% | −29%, −34% |

**J2 alone is fragile.** The Z80 samples on the last clock of every
cycle, and its floor is the 68000's start frontier plus the lead. At
half the lead J2 removes 7% to 19%, a third of what it removes today
on the workload without idle clocks. A core that runs to the edge of
its floor also has more effects refused by the same floor (§6), and
each refusal is a change pass and an entry. **J3 is not fragile**: it
loses a point or two at half the lead and keeps 35% at the least a
lead can be. The handover costs J3 between two and fifteen points,
most where the lead is long.

### 14.6 The estimate for `full`

**J2 measurement.** The 4.5–7% host saving estimated below did not
hold. Each removed entry saved only 174–209 host instructions. Even
with zero overhead, the measured batching savings cap J2 at 1.5% on
`full` and 4.1% on `both`, relative to J1. The review attributed cost
using release builds with P forced to B, with and without the J2 engines
and bound computation. Counts below are billions of user-space host
instructions per `md-bench` invocation.
(Opus measurement and attribution)

| Component | `both` | `full` | Instructions per entry or stop point |
|---|---:|---:|---|
| Port mechanics (handoff, wider port and limit, settlement) | +3.3 G | +4.6 G | ~25–30 per entry |
| Engine limit checks | +2.3 G | +2.9 G | ~18 per stop point |
| Computing P (sample horizon, private bound, start frontier and writer-record scan) | +6.2 G | +10.7 G | 66 per entry on `both`, 90 on `full` |
| Batching savings | −8.1 G | −7.0 G | 209 per removed entry on `both`, 174 on `full` |

Opus estimated that a lean rework would use 25–40% of today's P
computation cost, about a quarter of the engine overhead and about half
the port overhead. The resulting estimate relative to J1 is −1% to
−2% on `both` and −0.3% to +0.4% on `full`. That rework was neither
built nor measured. Applying the measured `full` cost per entry to
J3's projected removal of 1.9–2.0 million entries per emulated second
puts its ceiling near 3% before its per-start checks.

**Original model estimate.**

`full` makes 3.97 million entries a second (`R-K12`). Nothing models
it. Applying the device rows:

| | entries on `full`, millions | host seconds per emulated second saved, of 1.12 |
|---|---:|---:|
| J2 | 2.9 to 3.1 | 0.05 to 0.08 |
| J3 | 2.0 to 2.1 | 0.10 to 0.15 |
| J3, γ = ρ | 2.3 to 2.5 | 0.08 to 0.11 |

The host figures: after r3.3 `full` costs 1.12 host seconds per
emulated second on R-K12's loaded host, of which the scheduler loop
is 0.18, the line records 0.06, the device hooks 0.05, and the two
engines 0.25 (`R-K12`). The first three, 0.29, are paid per pass. If
their cost follows the pass count, 16% to 21% fewer passes save 0.05
to 0.06 and 41% to 43% fewer save 0.12. The engines' cost of being
entered was a third of their time on `both` in R149; if that holds,
it adds 0.02 for J2 and 0.04 for J3. Against that, the port computes
floors at every entry and, under J3, checks each early start, half a
million to a million a second. The low end of each range allows for
it and is a guess. Revision 1 said 0.10 to 0.20. The top of that
range is withdrawn.

**What these numbers do not cover.**

- `full` itself. The device rows are two synthetic loops with a
  device cycle each. A game's mix of idle clocks, device traffic, bus
  requests and DMA is not in them.
- The VDP: its semantic deadlines clip floors, a hold stops the
  68000, a FIFO wait is an open wait. Each removes early phases the
  model allows.
- K3a. Until it lands a 68000 fetch beside the hold engine is not
  covered and not closed (§6), and J3 gives the 68000 little on
  `full`. The J3 row assumes r3.3 implemented.
- The cost of a pass after R-K12's items 3 and 5. If an entry gets
  cheaper, removing one saves less.

**What can be checked, and when.** The model predicts counters, and a
counter is deterministic. At the measure step of §13.2: `both` under
J2 should make 2.38 million entries a second, 1.19 for each CPU, with
0.27 million change passes, give or take the 3.5% that refresh moves.
A difference of more than a tenth means the model is missing
something again, and J3 is not decided on it (§18). `full` under J2
gives the first measured ratio there, and the host time that goes
with it. At J3b the same, with `early_starts` near 1.19 million on
`both`, and with γ forced to ρ.

**How to measure.** Host instruction counts and the `SIGPROF`
sampler, as in R-K12. The deterministic check is the entry count,
the samples taken at or after the shared bound and `early_starts` on
the two manifests, per step.

**Against the target of reference 163.** R-K12 expected about 1.0 to 1.05 on
`full` after r3.3 and its item 3. On these estimates J2 is worth
another 0.05 to 0.08 and J3 0.10 to 0.15 in all. Real time on `full`
on that host then still depends on the VDP and on item 5, which this
ADR does not touch.

---

## 15. Consequences and known risks

- **The device interface changes again, in J3a.** K1 moved devices
  from the board to the view. J3a takes the occupancy row out of the
  view for every device but a watcher and adds the claim. On main the
  row is read by the fixture's stub, by the VDP adaptor and by the
  SVP's availability test. J1 and J2 do not touch the interface.
- **Two engine edits in the trusted base.** J2's is a second limit and
  no new call. J3b's is the early call. Each is behind the corpora,
  the pinned cut hashes and the trusted-base check, as K2 was.
  Revision 1 had one edit and it was wrong (scenario (ab)).
- **Three counters stop being schedule-independent, from J3b**
  (§4.2): `posts` and the `PostedTie` refusals, with `early_starts`
  new. A test that pinned `posts` as a correctness check has to pin
  `PostedBusy`.
- **The saving rests on two `placeholder`s.** The grant floor needs an
  arbiter whose waiters do not inhibit, and K's measurement in `../../crates/top-core/src/md/board.rs`
  says the real bridge takes the bus after one 68000 cycle (U-0005).
  The private bound is as long as the lead of a 68000 write, 84 ticks
  with the effect at `end` (U-0120). §14 prices both. Neither can make
  the rule wrong: it reads the declaration and the lead from the
  table.
- **A term of the reset floor on main is right only by a margin.**
  `sound_reset_floor` adds the reset lead to the 68000's `source`. For
  a Posted 68000 behind a DMA hold or a TAS that source is the
  request's `earliest`, which is `NEVER`, so the floor is `NEVER` and
  the Z80 may look an effect ahead while the hold could be released
  and a write to the reset register granted. I read this from the
  source and did not reproduce a wrong result. I found none possible
  with today's numbers: a lookahead reaches at most one Z80 cycle
  ahead, and no Z80 decision edge falls between a reset change and an
  effect five ticks after it. It is still not the floor ADR-0008 §2.3
  defines, which asks for F(Y) and its closure. J1 replaces the term
  with the start frontier of §2.1, and test 18 has the case.
- **A new obligation on devices: the semantic deadline.** One that is
  too late is found by the audit at the hook that changes a line
  before it (§8). One that is too early costs speed and nothing else.
- **More provisional passes if T7 is dropped.**
- **The table is larger, and wrong entries are bounded as before.** A
  reach, a δ, a claim or a read set that states too little is refused
  by the sweep (W2, W3, W5). A lead, a dependency or a deadline that
  states too little is found by the audit at the event (§8), on any
  path an audit run takes.
- **What is left is the lead.** After this rule the two CPUs meet
  about once per lead. A larger step needs either a longer lead from
  a spec, or a different idea: speculation with rollback, which the
  contract has no operation for (ADR-0002 §7.1, rule 3).
- **For the 32X** the rule is table work: two SH-2s on one bus have
  reach `Always` on it, and the grant floor is whatever that bus's
  arbiter declares. Their private work is already private by decode.
  This ADR does not claim a number there.
- **The rule is invisible to hardware accuracy.** It moves no
  timestamp.

---

## 16. Not decided here

- **A private bound that rises with the caller's own reservations.**
  The 68000's interrupt sample is bounded by SF(Z80) plus 135, fixed
  at the entry. A bridged write needs the main bus, so its real floor
  is γ(Z80, main bus) plus 135, which moves later with every cycle
  the 68000 chains. Using it would let `until` rise inside a run.
  ADR-0008 §15 rejected a non-monotone `until` for a different
  purpose, and the reasons apply. It is the largest term this ADR
  leaves, and it needs its own argument.
- **A lookahead for device targets, bridged cycles and hold
  engines** (ADR-0008 §14). A closed start for any of them waits for
  that.
- **A bound that does not stop a master at its own effect.** The loop
  clips a master's bound at the next pending effect, its own included.
  A Z80 read or write has its effect at its `end`, which is the edge
  of its next start. The Z80 applies the effect itself, under
  ADR-0008, and is then entered again for a start at that same edge:
  0.19 million entries a second on `both` (`trace`). J3 removes them
  where the start is closed. J2 does not. Removing them otherwise
  needs a bound that rises inside a run, which ADR-0008 §15 rejected.
- **A start frontier inside a core's own time.** A Z80 in an internal
  machine cycle of five clocks starts nothing before its end, and only
  the core knows. SF uses its `now`, and so does the model, which was
  not run the other way. It needs a question on `Master`.
- **More of a bus in the device view** (D6).
- **A claim for the SVP.** It is a watcher.
- **Reach narrowed by anything but map bits**, such as a core's
  program counter. That is prediction (ADR-0002 §3.4, rule 1).
- **Whether the loop should prefer the master that is behind.** The
  reference loop takes the least own bound, which this ADR keeps.
  With private bounds another order might make fewer entries. It
  changes no result and can be tried without an ADR.
- **R149's O4 and O2**, as in ADR-0008 §14.

---

## 17. Alternatives considered

- **Extend the start bound by a lead** (R149's A4). Rejected by
  ADR-0008 §15 and again here: occupancy has no lead. Scenario (a).
- **Only the private bound, no closed start** (J2 alone). Sound and
  much simpler: no reach, no grant floor, no claim, no early call,
  and the view stays. The model gives it 21% to 34% where J3 gives
  48% to 69%, and a third of that on one workload if the 68000's
  lead is halved (§14.5). It is the first landing and the point at which to measure
  (§18). It is not the whole decision: every start still waits for
  the other master.
- **A closed start only below the private bound.** One condition more
  and nothing less to build: the early call is needed for any start
  at or after the shared bound. On the Mega Drive it costs two or
  three points (§14), because T3 and the claim floor already end the
  68000's chain near its private bound. Not adopted, because P is a
  floor of sampled lines, which a start does not read, and another
  board need not have those two floors. An implementation may add it.
- **Start frontier only, without the grant floor.** A start is closed
  while g < SF(Y). Rejected as the whole rule: it ignores what main's
  arbiter guarantees and gives the 68000 one Z80 cycle of room: 37%
  to 56% in the model. It is what an arbiter whose waiters inhibit
  gets.
- **One limit, set to the private bound, with the port lowering it to
  refuse** (revision 1). Rejected: a core announces before it calls,
  the announcement is state, and a refusal cannot take it back.
  Scenario (ab).
- **Announce an early grant from the core, after the call.** Rejected:
  the `Before` probe would follow the access it is before.
- **A query, `would_grant`, before the announcement.** Rejected: two
  calls for every early start, and a second description of T1 to T8
  that must agree with `cycle`.
- **The grant floor as `Arbiter::earliest` for a hypothetical request**
  (revision 1). Rejected: it needs a route, and under a hold or a lock
  it is not a lower bound. Scenario (ae).
- **A handover table from which the floor is computed.** Rejected for
  now: one declared property is enough to be correct, and what a
  handover would be is U-0005.
- **Keep every reservation, so that nothing is replaced** (for
  scenario (aa)). Rejected: a history of unbounded length in a batch,
  and a second reader of the arbiter to keep equal to exact mode. The
  spent test reads one release and costs no start that was measured.
- **Record a retired cycle's `end` in the master's record.** It would
  free `abandon` from the reservation. Rejected: it is new state in
  every image, and item 8 of §0 says none is added.
- **Floors on the service deadline, and no claim about modes.** Sound,
  and no new obligation on devices. Rejected: every stream comparison
  needs an observer, an observed run would clip each batch at the next
  dot, and the batches `Play` runs would be tested by image hashes
  alone. Scenario (ah).
- **Refuse every device that takes a bus without a claim.** Simpler
  than a watcher. Rejected: the SVP reads reservations today, a claim
  for it is not designed (§16), and it has to keep working when J3a
  lands.
- **Assume no request is granted inside a reservation** and derive
  the chain in this ADR. Rejected: it is true of main's arbiter and
  not of the contract's `Arbiter::wins`, and `../../crates/top-core/src/md/board.rs` marks the
  handover open. γ is asked of the arbiter. Scenario (z).
- **Keep occupancy in the view and refuse a start near a hook.**
  ADR-0008 §15 rejected the same remedy for the same reason: a hook
  runs at every change edge of the loop, and change edges appear from
  grants not yet made.
- **Keep occupancy in the view as of the hook's edge**, by keeping a
  history of the reservations an early master made. Rejected: its
  length is unbounded in a batch, and it is a second description of
  the arbiter that must match exact mode at every edge.
- **A new `Access` variant for the early refusal.** Rejected: one
  more answer for every core and every test bus to handle, where
  `until` already tells the two cases apart, as it does for `Pending`
  in ADR-0008.
- **Publish the request on an early refusal** and let exact mode do
  the same. Rejected: exact mode makes no such call, so it would have
  to invent one, and a Posted record would enter images where there
  is none today.
- **Speculate and roll back.** Run each core far ahead and undo on a
  conflict. Rejected: ADR-0002 §7.1 rule 3 has no operation that
  moves a master backwards, a rollback needs a checkpoint per batch,
  and determinism would rest on the undo being exact.
- **Narrow reach by prediction** (the Z80's program counter is in
  RAM, so it will not touch the bank window). Rejected: ADR-0002 §3.4
  rule 1. The next address depends on a value not yet read.
- **Do nothing and reduce the cost of an entry.** R-K12's items 3 and
  5 do that and are worth doing. They do not remove the entries, and
  for the 32X the count matters more than here.

## 18. What to land

The task that produced revision 3 asked: if the rule narrows a lot, is
it still worth landing?

**It did not narrow a lot. It got longer.** Every finding of R-ADR9
was right and every one is answered by a condition or a definition,
not by giving up a class of starts. On the calibrated model the whole
rule removes 48% to 69% of entries, where revision 1 claimed 43% to
67%. What grew is the list of things that must be true: a spent
reservation, an unannounced call, a handed value's validity, a
compound predicate with a read set, a floor that reads one bus, an
arbiter's declaration, a semantic deadline, promises with a life.
Five of the nine findings were high, and each was a real hole in a
design I had argued was sound. That is the fact to weigh, more than
any ratio. A second review of revision 3 will find fewer. It may not
find none.

**The two halves are not equally risky.** Four of the five high
findings are about the closed start: the replaced reservation (R1),
the announcement before a refused call (R2), the acquisition
predicate (R4) and the grant floor (R5). None of them can occur
without an early start. The fifth, the stale sample (R3), is the only
one that touches the private bound, and its remedy is a clip main
already has. J2 needs no change to the device interface, no reach, no
δ, no grant floor, no claim, no watcher and no early call. Its engine
edit is one more limit to compare against, and a bus that does not
supply it behaves as today.

**The two halves are not equally valuable either.** J2 alone is worth
21% to 26% of entries on the device workloads and about 0.05 to 0.08
host seconds of 1.12 on `full`, and it depends on a `placeholder`: at
half the 68000's lead it is worth 7% to 19% (§14.5). J3 is worth
about twice that today and holds up under both unknowns, down to 35%
at the least a lead can be.

**Recommendation.**

1. **Accept revision 3 as the design**, once the reviewer has
   confirmed it, with J1 and J2 scheduled and J3a and J3b specified
   and not scheduled.
2. **Land J1.** It is a refactor that changes no result, and it
   replaces a term of the reset floor that main gets right by a
   margin (§15).
3. **Land J2, and judge it as the first half of J3**, not on its own.
   Its cost is small and its risk is the smallest in this ADR. Its
   own saving is modest and fragile.
4. **Measure** (§13.2), and **decide J3 on three things**:
   - *The model.* J2's entry counts on `both` within a tenth of
     §14.6. If they are not, the model is wrong again and J3's
     numbers mean nothing yet.
   - *The unknowns.* J3 without the grant floor, the γ = ρ column, is
     what a handover in `../../crates/top-core/src/md/board.rs` would leave (U-0005). If that column
     alone would justify the work, go. If only the grant floor does,
     wait for U-0005.
   - *What an entry costs by then.* R-K12's items 3 and 5 make an
     entry cheaper, so they make removing one worth less. Decide
     after them, on the host time J2 actually bought per entry
     removed.
5. **Do not land J3 before that.** It has the device-interface change,
   the second engine edit and four of the five high findings. On
   today's estimate it buys a further 0.05 to 0.07 host seconds of
   1.12 on `full`, about 5%, which is too little to take on unmeasured.

So: **land, in stages; defer the closed start.** If the orchestrator
would rather not carry a specified and unscheduled half, the
alternative I would choose is to defer the whole ADR until U-0005 and
U-0120 are settled, keeping J1 as a standalone fix. I would not choose
to land J3 now.

**For the 32X** the weighing may differ: two SH-2s on one bus make
more entries per second than the two CPUs here, and nothing in this
ADR measures them. That is a reason to keep J3 specified.

## Supersession

None. This ADR amends passages of ADR-0002, ADR-0004 and ADR-0008. It
supersedes none of them.

## Revision history

- r1, 2026-11-30, fable-5.2: first proposal, for plan item 2 of R-K12
  (prior discussion).

- r2, 2026-11-30, gpt-6.2-astra: independent review requests changes.
  Corrected the reset argument for X, the publication/grant audit
  distinction and the grant-floor sensitivity. The outstanding design
  findings and acceptance gates are in the review.
\n
- r3, 2026-11-30, fable-5.2 (task ADR9-r3): answers R-ADR9. **Two
  limits** in place of one (§4): `until` stays the shared bound, and a
  new `sample_until` is the private bound; a core announces nothing
  before an early call, and the bus announces an early grant. **A
  spent reservation** (T4 b) before another master's reservation is
  replaced. **p4**, the validity of a value handed to a core. **The
  grant floor** redefined over one bus, valid only where waiters do
  not inhibit, with the start frontier of a waiting master at the
  present edge. **Claims** with an acquisition predicate and a read
  set; **watchers** in place of "watched" buses. **Semantic
  deadlines** for floors. **Audit promises** with a life. The model
  rebuilt and checked against a trace of main, and the expected
  saving restated (§14). The landing order split into J1, J2, a
  measurement, J3a and J3b, with a recommendation (§18). Scenarios
  (aa) to (ai), tests 16 to 20, mutants MS27 to MS36. The text
  revision 2 changed in §5 and §8 is replaced by the full answers.

- r3.1, R-ADR9b: reviewer confirmation of J1 and J2. Clarified watcher
  coverage, deadline and audit premises, the shared-bound clip and
  settlement on capture. J3a and J3b remain deferred.

## Revision 3 disposition

R-ADR9 is `docs/research/reviews/adr-0009-review-astra.md`. Every
finding was checked against main at `a504b3b` before it was answered.
None is rejected.

| finding | checked how | disposition | where |
|---|---|---|---|
| **R1**, high · an early start can overwrite a reservation that reset abandonment needs | `Arbiter` in `scheduler.rs` keeps one reservation per bus. `Arbiter::abandon` returns `at` when the owner is not the master, and `Port::abandon` takes the latest answer over every bus. The counterexample holds as written | **Accepted.** A closed start replaces a reservation of another master only when it is spent: released at or before the present edge. Every later read of it, by `abandon`, a claim's predicate or a watcher, then answers the same with or without it. The reviewer offered this or an `end` kept in committed state; the second adds state to every image | T4 (b), §2.1, §3.1, §5 item 6, Q8, scenario (aa), test 17, MS33 |
| **R2**, high · a refused start can change serialized CPU state | `Z80::request` emits `Before` and sets `before_probed` before `cycle`; `M68000::start` sets `announced` and emits it, and has a no-request arm and an address-error arm ahead of the port. Both flags are in `state.rs`. Holds as written | **Accepted.** One limit could not tell a core two things. `until` is the shared bound again and judges a start and its announcement; `sample_until` is the private bound. An early call is made unannounced, for a fresh physical request only; a refusal changes nothing in the core; the bus emits `Before` for an early grant. The two arms that touch no bus are never an early call | §4, Q3, Q5, T1, §9, scenario (ab), test 12, MS27, MS28 |
| **R3**, high · a sampled value can go stale inside the private bound | `run_master` reads the bus request, the interrupt and the interrupt level once, at the entry edge, and hands each by value. It clips the bound to `at` + 1 when the bus request changed at `at` or the interrupt reads differently at `at` + 1. Revision 1's P dropped that clip | **Accepted.** p4: the private bound ends at the end of validity of every value handed by value. An input read per sample has no such term. The soundness argument now covers the value and not only the record | §2.7 p4, W9, §3.1, scenario (ac), test 16, MS32 |
| **R4**, high · DMA acquisition must tell the bridge's two release edges apart | `main_free_from` waits for the main bus, its hold and its lock, and for the sound bus only while the 68000 owns it. The test `hold_waits_for_the_main_reservation_only` pins 168 against a bridged cycle that ends at 270. Revision 1's D5 read "b" alone | **Accepted.** A claim declares its acquisition predicate and its read set of (bus, owner) pairs. The claim floor applies to a start only where the predicate reads that start's reservation. D5 says where in the hook the hold begins, that a claim is asked again after the effects of the edge, and which deadlines stay the device's | §2.4, T4 (e), §7 D5, §10, scenario (ad), test 8e, MS29, MS30 |
| **R5**, high · the grant floor must cover waiters that inhibit before they are granted, and every legal route | `Arbiter::earliest` answers `NEVER` under a lock or a hold of another owner. `source` returns that for a Posted master, and `sound_reset_floor` adds a lead to it. The quoted monotonicity is about commits | **Accepted.** γ is a relaxation over one bus, with a proof that reads no route, hold or lock. It bounds grant and inhibit, and is valid only on an arbiter that declares that waiters do not inhibit; elsewhere it is ρ. The start frontier of a waiting master is the present edge, never a request's `earliest` | §2.1, §2.3, W8, T4 (d), scenarios (z), (ae), (af), (ag), test 18, MS34, MS35 |
| **R6**, medium · audit floor lifetimes, and a working fallback for watched buses | Revision 2 had already separated publication from grant and left the lifetime open. W5 and D5 of revision 1 did contradict each other | **Accepted, both parts.** Each floor is a promise with a subject, a set of events and a life that ends at fulfilment, at the target, at a host event or at a restore. Of the reviewer's two choices for the fallback I took both where each fits: a device declared a watcher keeps its row and its hold and works as on main, and a device that declares nothing does not build. The SVP is a watcher | §2.4, W5, T4 (f), §7 D4, §8, scenario (ai), tests 8d, 19, MS36 |
| **R7**, medium · the model under-counts the measured baseline by 19.5% | Measured: `md-bench both` and a trace of every entry. The model was rebuilt and reproduces the trace record for record | **Accepted, and the cause found.** Stop points that touch no bus (0.34 million a second), a bound clipped at the caller's own effect (0.15), F8 (0.05). 0.10 of revision 1's figure is not reproduced. The ratio survived (48% to 69%, was 43% to 67%) because the rule removes the missing entries too. The absolute numbers, the claim about the reach beyond P and the top of the host range did not. The script is in the repository. The measurements the reviewer asks for at J2 and J3 are the measure step and the J3b gate | §1, §14, §13.2, `tools/adr9_entry_model.py` |
| **R8**, low · revision and landing text | Fixed by the reviewer in revision 2 | **Kept**, and the two passages it marked as needing a design decision are now written out | §5 items 5 and 6, §8, §13.2 |
| **R9**, medium · observer-dependent VDP deadlines against "Play and Inspect make identical entries" | `Runtime::next_change` passes `deferred = !X::OBSERVED && !exact`, and `video_frontier` answers the next dot when it is false. So the claim was false on main before this ADR | **Accepted.** The claim is withdrawn: entry counts are compared only between runs with the same table, observer setting and split plan. What must not depend on the observer is a permission, so floors read a semantic deadline that a device declares apart from its service deadline | §2.6, W7, Q6, §8, scenario (ah), test 11, MS31 |
| Cut and ordering checks | Read against §12 | **Adopted as tests**: the reset offers in test 17, the DMA and bus-request cases in 8e and 16, target, host input and restore in 5 and 19, the staging and the pre-J1 images in 20 and §13.2 | §12, §13.2 |

**Beyond the findings.** Two things changed that no finding asked
for. The landing order was split so that the private bound lands
before any early start exists, because that is where the review's
findings divide (§18). And the expected saving now carries the price
of the two `placeholder`s it rests on (§14.5), one of which, the
68000's lead, the review did not raise.

**What the reviewer is asked to confirm.**

1. That a spent reservation is sufficient for every reader of a
   replaced reservation, and that I have listed the readers (§7).
2. That the order of §4.1 leaves no path by which a core changes
   state before a refused early call, in either engine, including the
   reset paths that call `access` directly.
3. That the grant floor lemma needs nothing beyond "a closed
   reservation is never shortened" and the declared property, and
   that main's arbiter has the property.
4. That p4 with W9 is the whole of the validity question, or whether
   the edge metadata of a `Received` needs more than "a read at s
   would return the same".
5. That a semantic deadline as defined can be given for the VDP
   adaptor, the I/O ports and the cartridge without a second
   description of each.
6. Whether settlement by "the limit the run reached" (§5, item 4)
   agrees with ADR-0007 §5 for a run that ends at a refused early
   start below the private bound.
