<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0012 — Schedule the cartridge 32X as two serial islands (r5)

- Status: revision 5 selected by the orchestrator on 2026-12-09 for the new cartridge timing profile (design decision, implementation pending). Historical decisions follow. Revision 4 fully accepted (2026-12-08), by the orchestrator under the owner's delegation; revision 3 accepted (2026-11-30), decided by the orchestrator under the owner's delegation after reviews by fable-5.2 (R-32XC-2) and opus-5.5 (prior discussion re-check) and the U-0324 spec ruling (prior discussion).
  Amended by [ADR-0013](0013-debugger-stop-and-replay.md) (accepted r2) — replacement for ADR-0004 §8: driver resumes at grant.
  Amended in place on 2026-12-01 — replacement for ADR-0004 §6.4: one island limit and a pair-owned bus (dated note in that section).
- Date: 2026-11-30
- Author: gpt-6.2-astra. Deciders: owner, delegated to the orchestrator.
- Amends, when accepted: [ADR-0004 r3](0004-cpu-core-form.md) §6.4 and §8 (the composition marker list and the "Islands" bullet). It records the scope of [ADR-0008 r3.3](0008-effect-lookahead.md) §0 item 8 on this composition and does not change that ADR.
- Inputs: companion implementation plan and its reviews (R-32XC, R-32XC-2).

## Turns of up to 200 SH clocks (2027-01-02)

The cooperative board takes the longer turn of the ares recompiler
(`cooperative/4`, behaviour epoch 59, PRO cart 60). One SH runs for up to
200 clocks before the other. What keeps the order is no longer a short turn:

- A CPU gives up the turn at each access to `$4000–$43FF` after it pays for
  the access and before the access takes effect. The COMM rule of the
  amendments below is the first case of it.
- A turn ends just after the next raster, latch, switch or PWM edge.
- Main offers catch-up after 14 clocks (10 on CD) at a request for
  `$A15100–$A153FF` and after 66 clocks, one SH turn, at any other request.

The check of the MD every 50 clocks had no effect, because Main already waits
at the enclosing target, and leaves the identity. The sections below record
the previous boards.

## Scalar cartridge 32X Play amendment (2026-12-12)

For the scalar SH contract, the cooperative
board uses behaviour epoch 31 and SERX v19. The cooperative/2 identity
includes the scalar SH timing policy. Record the selected
timing model with states, movies and netplay, and reject incompatible
resumes. Keep partially paid steps, each sampled word and the next
unperformed action. The 10/50-clock checks are charge endpoints. FIFO
service observes nonempty again after a pop, and a local interrupt clear
takes effect before the next instruction decision. The epoch 30 description
below records the previous cooperative board.

The opt-in peer board moves from behaviour epoch 29 to 32. It shares the
MD scheduler change that delays a banked Z80 byte until the palette wait
ends. Its File layout remains SERX v17.

## Cartridge Play amendment (owner decision, 2026-12-12)

Cold cartridge Play on the default unwired board uses the
cooperative boundary and
shared SDRAM rules. The first run selects
the board. The selection stays with its continuations across saves, loads
and changes to the execution policy. Global Exact at cold power, strict
hardware mode, wired SCI, synthetic serial endpoints and the earlier
opt-in peer profile retain the serial board described below. Play and that
debug board can produce different guest interleavings. Compare guest
signatures across boards and replay state within one board.

The MD scheduler owns its local CPUs, DMA and devices. A due MD bus wait
offers the SHs catch-up after 14 CPU clocks. Each SH checks the peer every
10 SH clocks and the MD every 50. The MD is already waiting at the enclosing
target. Only the peer can be behind. COMM requests both at the read sample
or before the write, RV retries request the MD, and blocked SH palette
accesses request both. The eight-word FIFO presents a new request to
edge-sensitive DMA0 after every successful pop, including when another
word is ready. This is a queue-to-DMAC convention. The single-consumer
probe and observations
leave electrical timing and competing DMACs open.

Behaviour epoch 30 and SERX v18 cover the default board. The image includes
the active schedule, clock deadlines, held CPU and DMA words, captured lines,
TAS ownership, FIFO and pin history, and the video and PWM deadlines.
The host-side audio queue drains before publication. SERX v14 and v17
remain the File layouts of the legacy and opt-in peer profiles.

## Replacement for ADR-0004 §6.4 (pair loop)

ADR-0004 §0 item 6 stands. In §6.4 replace the method signature and the first two bullets. The surrounding declaration is shown for context.

```rust
// top-core, module x32
pub struct Sh2Pair { pub cpu: [Sh7604; 2] }
impl Sh2Pair {
    pub fn run<B: PairBus>(&mut self, bus: &mut B, inputs: &[Sh2Inputs; 2],
                           limit: [Limit; 4]) -> [Stop; 4];
}
```

- Run the ready master with the least eligible frontier until its next phase is disallowed, it posts outward, or it reaches a deadline. Slots 0–3 are master CPU, slave CPU, master DMAC and slave DMAC. Inputs are per chip. Each DMAC keeps its beat continuation and can run to its own exclusive limit while its CPU sleeps. An unarmed DMAC retains slot 2 or 3 and returns `Dormant`. Its wake set comprises its own CPU's DMA register writes and its DREQ inputs. Its exclusive frontier is bounded by that CPU's frontier and by the earliest visible DREQ wake. Recompute it on either event, including an on-chip arming write. [ADR-0002 §5.1, E5](0002-timebase-and-scheduling.md#51-dormant-masters), [SH7604 sleep states, official](../../crates/top-sh7604/src/lib.rs).
- It is an implementation of ADR-0002 §3.5 for four masters. It may specialise control flow. It may not assume who influences whom: each bound it computes comes from the active resource table, so the exact table makes it step in global time order.

**Failing scenario.** The master CPU sleeps with an armed DMA transfer. A loop that returns the CPU's dormant stop for both masters misses the DMA beat and lets the slave CPU read the old SDRAM word.

**Amendment (2026-12-01), decided by the orchestrator under the owner's delegation.** The pair loop of prior discussion meets the two bullets above with a different signature, and R-4d2 §1.1 asked for the difference to be settled in 4e. The implemented form is adopted. The signature above stays as history.

```rust
// top-core, module x32. The type and its entry are private to the module.
struct Sh2Pair { cpu: [Sh7604; 2], /* pair-bus records, SDRAM, input lines, dormancy and wake */ }
impl Sh2Pair {
    fn run<X: Exec>(&mut self, exec: &mut Execution<'_, X>, limit: u64);
}
```

- **One island limit** (was `limit: [Limit; 4]`). `limit` is exclusive and counts MD reference ticks. The run target and the step limit come from `Execution`. The serial driver passes the least bound that anything outside the island puts on any of the four slots. The pair computes each slot's own bound from that limit, the other three slots and the chips' device deadlines. [ADR-0002 §5](0002-timebase-and-scheduling.md#5-cores-batching-to-a-bound).
- **Pair-owned bus and inputs** (was `bus: &mut B` and `inputs: &[Sh2Inputs; 2]`). The pair holds the four pair-bus records, SDRAM and each chip's input state. It delivers an X-local grant to the winning slot at the grant edge. [ADR-0013 §5](0013-debugger-stop-and-replay.md).
- **No stop array** (was `-> [Stop; 4]`). The four slot continuations stay independent. In the first bullet, read "returns `Dormant`" as "is dormant".
- **Outward cycles.** The driver discovers outward work through owned records and frontiers. Each receipt is keyed by master and sequence (ADR-0013 §5). An outward post must yield control before the driver can pass its edge.

This note records the X-local entry that exists. The entries that carry posts, frontiers, receipts and line changes across the island boundary are recorded here when 4e builds them.

### Live adapter boundary entries (4e-1b, 2026-12-01)

Implementation note to the 2026-12-01 pair-loop amendment. The X-local
`run` entry retains its signature. The serial driver queries `frontier(&self)`
before entering M. It includes CPU and DMA frontiers, eligible external input
edges, serial and watchdog deadlines and the earliest granted effect.
An exclusive cut at that edge leaves its phases pending.

For live COMM, the MD port yields an owned request with `Posted`. On the
SH side `Sh2Pair::grant` alone selects the pair-bus winner. `take_post`
returns that request to the driver. The driver resolves the dual-ported
target and calls `accept_grant(req, timing, exec)` at g. The pair reserves
its bus and resumes the winning slot at g with the keyed receipt. M gets
its receipt through its next entry on the same edge. At the effect the
driver gathers the two byte enables and pre-edge samples and supplies the
keyed result to M or calls `accept_effect(req, data)` before running X.
The existing seven-endpoint arbitration fixture remains isolated from live
slots. Pending grants in a saved image must match the target resolver, the
initiator's local transaction and its CPU continuation.

The external input entry schedules the receiving edge in pair state.
Delivery presents the new pins even to a sleeping CPU or one waiting on a
Posted cycle. The boot fixture uses the next SH clock for a changed RES
input. Exact adapter filtering remains U-0053. The 4e-2 cartridge arbiter
still owns the separate SH ROM wait and contention work.

## Replacement for ADR-0004 §8, Islands bullet and cartridge marker

A machine is built from three islands, each a struct with its own hand-written loop: Mega Drive, Mega CD, 32X. For `MdCd` and `Md32xCd`, the original §8 static extension rule continues to govern how the installed islands reach each other. Their respective composition plans own their marker names and any change to that rule.

Use the marker `S32x` at the cartridge-only `Md32x` position in the composition list. For cartridge 32X, one synchronous composition driver in top-core owns the outer loop, target and both islands. It derives local exclusive limits from the active table, peer toucher/influencer frontiers, pending effects, device and host deadlines. It enters one island at a time. When a cycle needs an external target or arbiter, the statically dispatched extension port accepts a by-value record, answers Posted and yields the blocked continuation before an external grant, sample or apply. The port never borrows the peer. Plain MD specializes the empty extension away.

At equality the driver drains the ready phases of both islands at that instant under ADR-0002 §§3.4–3.6 and §4.4, collecting all eligible requests before grant. A peer can be dormant if its proven wake floor permits the action. The resolver returns owned receipts and line changes, and the driver resumes the identified continuation once due. A cut at T leaves phases at T pending. The seam consists of the driver's two direct island calls. Play, Inspect and replay all use this serial driver. Defer executor injection until ADR-0010 is decided. ADR-0004 §8's type-parameter rules stand. [Original static composition](0004-cpu-core-form.md), [progress rule](0002-timebase-and-scheduling.md#35-progress).

**Failing scenario.** The 68000 and an SH external read present cart select at the same instant. If M calls through to the target and grants before X has posted, the MD wins by dispatch order. Gathering both selects first gives the cartridge to the SH. The 68000 holds main during the wait. Returning its cycle to Posted would let a pending VDP source DMA gain main for a work-RAM read before the 68000 cycle ends.

## Scope clarification for ADR-0008 §0 item 8

Grant the initiator's bus under ADR-0002 §4.4. The 68000 requests main. The Z80 bank bridge requests sound and main together. The M-owned cartridge arbiter determines target readiness under §4.1. Once granted, a losing 68000 keeps /AS low and owns main through cycle end. Once the bridge has /BGACK, a cartridge wait extends both its main-bus occupancy and its sound-bus cycle. Occupancy follows from the official handoff protocol. Evidence that the bridge honours adapter readiness is single-source, and the wait length belongs to U-0049. [MD bus, External responder hooks and Scheduler-facing rules](../../crates/top-core/src/md/board.rs), [68000 §3.1 item 5](../../crates/top-m68000/src/engine.rs), [Z80 §14.6](../../crates/top-z80/src/lib.rs), U-0324 spec ruling.

Resolve cartridge readiness at instant r once every cart toucher's frontier reaches or exceeds r and all selects at r have been collected. The earlier transaction completes first. The SH wins when both sides present cart select at the same instant (R4 pp. 77–78, official). The target answers `Open` while it cannot determine readiness, or `Timed` if readiness is already known. The open cycle retains its grant under §4.1/E5. [Board timing and contention](../../crates/top-core/src/x32/mod.rs), [ADR-0002 §§4.1, 4.4](0002-timebase-and-scheduling.md).

For SH external cartridge cycles, Fast and Exact assume hold-then-wait (b) on the pair bus, both on arbiter loss and during RV=1. External WAIT stretches a started cycle. That favours retaining the bus, but we lack the chip's release rule for the board's arbitration mode. The choice and its two probes are registered in [U-0324](../unknowns/U-0324-x32-cartridge-grant-occupancy.md).

ADR-0008 §2.2 C1 requires one physical bus. C3 requires every participant in the cartridge stream to reserve the witness bus through its effect. MD and SH accessors use different initiator buses, so neither provides that witness. Even read-only fetches take the general path. Under E1 the general path completes inline when both grant and effect are legal at the call (for example, an uncontended MD fetch with both SH CPUs and DMACs dormant). Otherwise deliver the due phases via the driver. The exclusion is from early completion under E1a. An SH cache hit remains local. One pair-bus witness may cover an eligible CPU SDRAM effect after validation. Hold-engine DMA beats remain excluded. [ADR-0008 §§2.2, 3.4 (withdrawn), 4.1 (second due row)](0008-effect-lookahead.md).

**Failing scenario.** A route classifier admits a read-only MD fetch using the main bus as its sole witness. Route validation (V4) then finds an SH fill in the same cart stream whose route never reserves the main bus. The proposed class fails C3 even on a workload where both readers always fetch the same bytes.

The R-K12 plain-MD profile counted 1.42 million fetch/ROM reads among 1.84 million cycles per guest second. Losing this class can materially increase MD work on 32X. Measure its actual cost per workload with window-entry and step costs in the composition campaign. Qualify construction and every new class against ADR-0008 V1–V6 and ADR-0009 W1–W9, including watchdog-to-MD and RES-to-SH dependencies. [ADR-0008 revision 3.3](0008-effect-lookahead.md), [ADR-0009 §2.8](0009-start-rule.md).

## Alternatives considered

- **Two limit slots with DMA folded into each CPU.** The CPU and its DMAC can reach different stop reasons and deadlines. Independent slots preserve a blocked beat across CPU sleep and hand-over.
- **One merged loop over seven masters.** This could implement the exact ordering, but it would move MD and SH continuation selection into a third loop and duplicate the island scheduling logic. The driver needs only outward records and bounds.
- **Include the cart in the §4.4 request.** Atomic acquisition would leave main free during the 68000 wait. Granting main first and adding the cart later as a second bus would violate §4.4’s all-or-none rule. Treating the cart as the §4.1 target expresses the required occupancy without amending ADR-0002.
- **Amend ADR-0008 eligibility now.** A common cart arbiter suggests a possible witness. Qualifying it requires an ordering proof across initiator-bus occupancy and cartridge arbitration, including RV changes, reset and refresh. Measure the cost in 4k before proposing that proof.

## Consequences and acceptance

ADR-0005 §3 already defines the two native rasters and select track. The orchestrator selected that contract and a synthetic boot gate in the companion plan. Neither requires replacement text. ADR-0010 remains a separate threading proposal. On acceptance add an amendment pointer on ADR-0004 and a scope-note pointer on ADR-0008. Their historical text stays available to earlier implementations. [ADR-0005](0005-presentation-enhancement-integrity.md), [ADR-0010](0010-island-threads.md).

## Revision 4 — certified serial frontiers

**Status: revision 4 fully accepted (2026-12-08), by the orchestrator under the owner's delegation.** Points 1–3 and 5 are now accepted; point 4 was accepted earlier on the same date for PRs 1–2. Revision 3 remains accepted. Point 3's independent audit and mutant requirements are binding before any class is enabled. The changes below amend ADR-0002 §3.1 and ADR-0009 §0 items 4 and 8 and §2.1 row 1 for the serial cartridge 32X Fast composition. Acceptance precedes qualification of later running-master floors. ADR-0010 §1 still defers J3. The amendment authorizes no early external start, grant or cart response.

1. For a running SH CPU or 68000 outside a cycle at t, the ordinary local phase frontier remains t. For a named outward resource or input class Q, the driver may substitute a classifier-derived start frontier S(Y,Q) for the running row's t **when bounding Q only**. S is the earliest of the caller cut, the end of a certified private prefix, the first phase that could post, start, drive or otherwise touch Q, and the earliest edge that could invalidate the prefix. For every admitted continuation and legal input history no action on Q can occur in [t,S). A private start is still processed at its original local edge. A consumer requiring the unrestricted start frontier must include every start class, including local starts, or use the existing row. An unknown route, unresolved same-edge dependency or uncovered continuation returns t.
2. The certificate identifies the master, table/profile, resource, exact phase, fetch/decoded operands, delay slot, valid cache tags/ways or MD route, memory or map inputs, and bus reservations/claims and residue it assumes. Include all writers, observers and asynchronous influencers, including the other CPU, Z80 bridge, both DMACs, pending requests/receipts, mapper and ownership changes, peripheral edges, IRQ/IRL, SCI, DREQ, watchdog, reset and host inputs. Bound from independently established producer floors. Circular promises give no advance. End the certificate at the first possible invalidating edge and settle ties before reclassification. A quiet prefix on one path gives no guarantee for a different route or input.
3. At composition construction validate each admitted class against the entire ADR-0008 §2.5 V1–V6 and ADR-0009 §2.8 W1–W9 sets, including decode sweeps, footprints, physical witnesses, watchers, response dependencies, input leads and holds. Record why a condition is vacuous for a private phase. Reject unvalidated classes. Audit must independently compare the promised lower bound with the first actual outward action across every prefix cut. Kill mutants for an omitted influencer and an aliased route before enabling a class.
4. **Accepted, 2026-12-08 — point 4 only.** For ADR-0009 §0 item 8, a derived cache that yields exactly the value of fresh recomputation at **every scheduler entry** satisfies the recomputation requirement. This applies to the shared MD runtime when independently qualified on each composition. Include all ties, the current time argument and the current table. In debug verification recompute independently on every entry, including hits, and compare before consuming the answer. Invalidate or rebuild before use on dependency change, reset, restore or execution-policy change. Derived values never enter canonical state.
5. For an M cartridge readiness decision at r require the aggregate X cart floor ≥ r (minimum over both SH CPUs, both DMACs and pending cart selects), plus the existing M-side constraints. Equality permits a select **at r**. Collect all such selects under r3's same-instant rule before resolving readiness, including SH priority on a tie. A strictly later certified floor can exclude a contender at r. A smaller or unknown floor requires ordinary serial resolution. The aggregate floor authorizes no exclusive reservation of the cart or early response.

[Time and scheduling](0002-timebase-and-scheduling.md) · [effect validation](0008-effect-lookahead.md) · [start rule and validation](0009-start-rule.md) · [island contract](0010-island-threads.md)

## Revision 5 — cartridge 32X CPU-to-SH input synchronizer

**Decision for the new cartridge timing profile (orchestrator).** Play may execute a private owner to its first actual shared action or input horizon. Stop before that action, gather same-time contenders, and retain the established grant, sampling and release order. Private SH work need not produce a revision 4 opcode certificate at every local phase.

Global Exact and Play must implement the same contract B receiver. A 68000/Z80-caused SH line change in [kQ,(k+1)Q) becomes visible at (k+1)Q, with Q = 350 absolute reference ticks. Independently driven timer and raster edges retain exact time. Encode the rule version, origin and Q in machine identity and the execution-table fingerprint. Serialize queued changes and receiver state. Before release, refuse older 32X images on load; do not select a legacy profile automatically. Other compositions and earlier profiles retain their accepted rules. [Spec](../../crates/top-core/src/x32/input.rs) · [hardware latency](../unknowns/U-0537-32x-cpu-line-latency.md)

**Amendment (2026-12-10), decided by the orchestrator under the owner's reference-emulator rule: contract B/2.** The step A census (draft prior discussion) showed that exact SH-to-SH input visibility limits one SH's lead over the other to three SH clocks and stops the dedicated Play loop at its first gate. A change that one SH or its DMAC causes on the **other** SH's input lines (interrupt and DREQ changes from writes to H interval, PWM, VDP mode or a FIFO pop) now uses the same receiver and the same grid: an effect in [kQ,(k+1)Q) is visible to the other SH at (k+1)Q, Q = 350. Its effect on the issuing SH's own inputs stays at the bus effect. Every data access and register read keeps exact bus order. Each SH holds its own view of the SH-facing generators. Global Exact and Play implement the same rule. The rule version changes in machine identity and the fingerprint, with a new epoch, and `B/1` images are refused on load before release. ares bounds its SH-to-SH skew by a 10-clock check when stepping and a 200-clock block when recompiled; Tower's 50 clocks lies between them and matches the 68000 rule. The choice against 70 ticks, its cost and the Brutal and Chaotix probes are in the Play loop design.

**Amendment (2026-12-10), decided by the orchestrator under the same rule: contract B/3.** With B/2 alone, 30,876 of the 33,103 adapter accesses the SH pair makes per field on After Burner still leave the Play loop, because a 68000 write inside the cell could change whether an SH video access is authorized, when it is ready, or what status it reads. Two more changes therefore use the same grid. **Ownership:** an FM write by any CPU publishes the register bit at its bus effect; a side gains the 32X video device only at the next boundary; the previous owner keeps it until then unless it issued the write, in which case it loses it at once; an access by the gaining side is held and completes at the boundary. **Raster phase:** a 68000 or Z80 re-phase of the Mega Drive raster is adopted by the 32X video device, including its scanout, at the next boundary. Frame-buffer, palette and register contents, FIFO data and COMM keep exact bus order. The receiver PR implements B/2 and B/3 together and the rule version goes from `B/1` to `B/3` in one identity and epoch bump. R4 states that authorization changes immediately; the divergence is at most one cell and is recorded in the [board spec](../../crates/top-core/src/x32/input.rs) and [U-0537](../unknowns/U-0537-32x-cpu-line-latency.md).

## Revision 6 — cartridge 32X Play executes owners ahead of the common cursor

**Scope.** Unobserved Play on the contract B/3 cartridge profile. Global Exact, Inspect, Audit, discovery, replay, the legacy profile and every other composition keep the serial driver of revisions 3 to 5. This revision changes no guest-visible rule. Machine identity, the execution-table fingerprint and the state format are those of B/3.

1. **Frontier by execution.** In this Play path a master's frontier for every resource is its executed position: the edge of its next phase, its posted select, or its pending effect. The path issues and consumes no revision 4 certificate.
2. **Lead.** Each SH may execute phases later than the common M/X cursor C, up to an exclusive horizon E. E is the least of the run target, the contract B boundary following C, every queued receiver change, every exact generator edge in that SH's view, every scheduled or host-submitted pin change, and the master watchdog output where it is wired to the Mega Drive. Inside [C, E) the pair performs only actions on resources whose touchers are all pair masters during that interval. Under B/3 the 32X video device is such a resource for an SH whose ownership view holds it.
3. **Between pair masters.** Inside [C, E) the private phases of one SH need no bound from the other SH's position, because under B/2 neither can change the other's inputs before the boundary. A pair-bus select is granted at g only when every other pair-bus toucher's position is at or after g and all selects at g have been collected. The winner rule of the §6.4 amendment is unchanged. Video-device effects are applied in pair-bus grant order after the device's own events up to that edge.
4. **Outward actions.** An access to the cartridge, COMM, adapter control, the FIFO or PWM, and a video access by an SH whose view does not own the device, is posted and left ungranted. The serial resolver grants it at its edge under revision 3's equality rule and revision 5's receiver. The Play path never grants, samples or applies such an access.
5. **Cuts.** The run target bounds E, so no phase at or after a cut has executed and no device event at or after it has been applied. On every exit each continuation is in a record or scalar form the serial driver itself produces. The path adds no saved field and no derived value enters canonical state.
6. **Qualification.** Revision 4 point 3's audits do not apply, because no certificate is issued. Binding before enablement instead: equality with Global Exact at every tick of the short fixtures and at seeded cuts of the retail interval, a window oracle against the serial pair loop in every test build, and one killed mutant per leave class and per rule constant.
7. **Extension.** A later step may let the same loop execute the Mega Drive masters through the MD Play slice and resolve the remaining outward actions itself once both sides have executed to the action's edge. That step needs its own amendment for the cartridge and for adapter effects. Until then points 2 and 4 stand.

**Failing scenarios.** The slave runs 40 clocks ahead of the master on cached code and the master writes the H interval register. Under B/1 the slave's next H interrupt edge moves at once and can fall inside the span the slave has already executed; under B/2 the slave's view keeps the old interval until the boundary, where the horizon stops it. The slave writes the frame buffer 30 clocks ahead of the 68000 and the 68000 clears FM. With immediate authorization the slave's write should have been ignored; under B/3 the SH side keeps the device to the boundary and the 68000's own access waits there.


**B0 carry-over (2026-12-10).** Revision 6 point 8 on the stopped experimental
branch reference 657 (the owned-video readiness certificate) is superseded for the
planned cell loop by step B. It was never merged
into this ADR on main and is not carried into B0. B0 leaves the loop disabled
and the serial driver unchanged; revision 7 remains an orchestrator decision
before B1 enables the cell driver.

## Development peer profile — public cuts and host inputs

Epoch 26 and SERX 17 identify the construction-time serial peer profile.
Play and Global Exact use the serial scheduler. Direct SDRAM adds zero target
waits, a line fill costs 12 SH clocks and the peer countdown reloads at ten.
The board retains B/3 and its existing MD-shared arbiters.

The serial SH peer profile changes the private SH part of the canonical
cut in ADR-0002 §7. At a cut T, SH private state may be up to one peer
turn past T. The MD and shared board expose exactly the effects before T.
The scheduler completes the natural turns needed for both SHs to reach
or pass T, retaining outward requests at or after T before select. It
settles any earlier outward request discovered during catch-up at its own
board time, including MD contenders. Save files and the debugger expose
both local clocks, private SDRAM and cache state, and the pending turns and
requests. The same turn sequence applies across public cuts.

External SH input lines use B/3 delivery in this profile. IRQ, reset and
command-like changes become visible to the SHs at the next absolute grid
point, with a submission on a grid point assigned to the following one.
A raw off-grid interface rejects times inside committed private lead and
returns the earliest admissible timestamp. The MD retains its own input
timing. See the serial peer contract.
