<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0088 — Multi-master bus arbitration and stalls

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture Guardian under the owner's delegation
- Inputs: [#3082](https://github.com/Tower-of-Power/topemu/issues/3082),
  [ADR-0002 §4](0002-timebase-and-scheduling.md),
  [ADR-0013](0013-debugger-stop-and-replay.md),
  [ADR-0032](0032-multi-master-dma-arbitration.md)

## Context

At tick 10 both processors post a read and a DMA controller raises its
request. The bus is free. Servicing the first processor to run can hide
the DMA request. Sorting the processors fixes repeatability but can still
give the wrong winner. Predicting a grant for tick 12 also fails if DMA
withdraws during the hand-over.

`crates/top-bus/src/arbitration.rs` separates wake-up from service.
Its `SharedBus` projects one CPU and one outstanding DMA grant, as in
`crates/top-machine-tdo/src/machine.rs:267`. Several owners need the same
separation. Three plans in #3082 have since settled where a wait lives.

| Plan | Existing contract to preserve |
| --- | --- |
| Saturn G1 | [ADR-0056 §4](0056-saturn-family.md) and `crates/top-machine-saturn/src/machine.rs:173` keep competing processors, DMA, refusal and the locked write in the assembly. |
| CD32 gap 2 | [ADR-0057 §§4–5](0057-amiga-cd32-family.md) and `crates/top-machine-cd32/src/slot.rs:67` give Alice one slot decision and keep the open transfer in the processor. |
| ColecoVision gap 2 | [ADR-0045 §4](0045-colecovision-family.md) and `crates/top-machine-coleco/src/run.rs:112` place both waits in the board's cycle timing. |

## Decision

1. **One projection per physical resource.** Extend ADR-0032 with optional,
   allocation-free values in `top_bus::arbiter`. The machine brings all
   requests onto one clock grid, settles due effects, returns, resets and
   abandonments in board order, then collects all eligible starts at that
   edge (ADR-0002 §4.4). Re-decode posted requests against live state.
   Collapse channels of one master in board service order to one request.
   A request carries its master and retry sequence, current priority and
   type of hold. Sequence is an equality token only. Omission withdraws an
   ungranted request. Neither a deadline nor the order of callbacks awards
   a grant. For several resources decide on copies, then commit all or none
   in the composition's bus order. Independent buses can run concurrently.
   Chips see only their own bus or pins. No chip calls another chip or
   imports an assembly. Existing `Bus`, `Arbiter`, `SharedBus`, registration
   and resource limits (eight master bits and six arbiters in
   `crates/top-core/src/exec.rs:34`) stay intact.

2. **Choose at a free boundary.** The lowest live priority number wins.
   For equal priority the board supplies stable tie ranks from its bus
   policy, then master ID breaks any remaining tie. Fixed order starts at
   the first rank. Round-robin starts strictly after the last released
   owner's (rank, ID), wrapping once. The first grant after bus reset uses
   fixed order. With continuous equal contenders and finite holds each
   gets a turn per rotation. Higher priority can preempt at the next free
   boundary. It cannot revoke a transfer, DMA burst or atomic reservation.
   A board that yields after each beat releases after each beat. Keep a
   locked read and write under the original ownership token even when
   their transaction sequences differ.

3. **Release and hand-over.** Only the matching owner and acquisition
   sequence can release. The board must drain or cancel every outstanding
   release for that pair before reusing it, including on reset, sequence
   wrap or same-tick reacquisition. If a release can still arrive, use a
   fresh token. The tick alone cannot distinguish the two acquisitions.
   Remember the owner's ID and release tick across idle intervals.
   The board gives a minimum separation in bus ticks for a change of
   owner. Same-owner and initial grants are free of this cost. Idle time
   counts. If the selected owner must wait, the bus turns around without
   reserving a future winner. Reconsider the complete set on changes and
   at expiry. A losing request cannot bypass the selected one during this
   delay. Check time arithmetic at the scheduling horizon. A whole-bus
   reset clears occupancy and rotation once the board has disposed of
   obligations. Reset of a single master follows `Transaction::abandon`
   (`crates/top-bus/src/record.rs:230`). Preserve any effect and occupancy
   it leaves outstanding.

4. **Distinguish a wait for a slot from an occupied bus.** A denied
   physical start remains Posted and costs zero. An already running
   processor cycle can wait at a saved transfer boundary for one slot.
   Leave its address, lanes, data and remaining work intact, advance the
   board one slot, then sample the live contenders again. A DMA owner can
   take consecutive slots. Only the winning beat completes. A target
   holding READY inactive *after* grant instead keeps ownership and the
   existing open timing until resolution. Do not arbitrate a second
   start. For dynamic sizing the board returns the responding port width.
   The processor splits a 32-bit transfer into physical beats, preserves
   alignment, byte progress, partial data and lock across cuts, and asks
   again for each beat. No common processor trait or lane change.

5. **Express waits in the board adapter.** For a Z80 use the period from
   its configuration. Insert the fixed fetch clocks only on
   `CycleKind::Fetch` before data and interrupt samples. Prefix and real
   HALT fetches count. Disable the private HALT shortcut on such a board.
   For a decoded sound write the external N-clock hold follows the effect.
   Move the end and end-relative interrupt sample, preserving the original
   effect. Charge closed timing once at grant. A live external hold can
   instead consume a saved countdown to each cut or be sampled a slot at
   a time. Never charge the same interval by both paths. Keep nominal
   `extra_clocks` and `Z80Config` unchanged, as ADR-0045 §4 requires.

6. **Keep one receipt at a cut.** At exclusive T = g the grant is pending.
   At g < T reissue the winning (master, sequence) at g to install the
   receipt before a cut. Replay an existing receipt before fresh denial.
   A held decision never starts or charges again. Preserve sample progress,
   effect, retained result and outstanding end through release. Save the
   board scalars needed to reconstruct ownership, last release, outstanding
   requests, pending wake-ups, external line or clocks left and current
   slot alongside each processor continuation and transaction. Validate
   them together on load. Reject a granted record with its master still
   awaiting the initial receipt. A load resumes the phase, including a
   post-effect hold, without repeating a target side effect.

7. **Attribute elapsed time once.** For each waiting master the adapter
   reports resource, master, sequence, start, duration on a named grid and
   cause to its debugger. Distinguish arbitration, DMA hold, hand-over,
   fetch and external waits. Credit only elapsed intervals, split at cause
   changes and cuts. A hand-over explains the blocked interval for all
   contenders. For an owner its own target wait explains the delay. A
   peer sees the occupying master's hold. Roll back provisional spans with
   the observer and publish only the retained pass under ADR-0013 §2.
   Totals, stop ordering and resume keys never enter machine state or
   decide grants.

## Consequences

Selection takes one scan with fixed storage. An idle board needs no timer
per requester. A board must still supply the slot schedule, policy, release
edges and clock conversion. A permanently higher priority can starve a
lower one. The helpers introduce no saved layout, epoch, new master,
dependency or change to a running machine. Adoption must prove the policy
and saved projection equivalent or revise identity under ADR-0032 and
ADR-0003. Family migrations and debugger displays remain work for #3082.

## Alternatives considered

- A queue of predicted winners goes stale on withdrawal, reset or a
  priority write during a wait.
- A global fair scheduler would override fixed DMA priority and couple
  unrelated buses. Pairwise comparisons alone cannot remember rotation.
- Adding waits to the Z80 core creates a second timing authority and loses
  the distinction between an early effect and late retirement.
- Replaying a whole instruction after every stolen slot can repeat a
  read-to-clear effect. Splitting transfers in the arbiter would also
  require processor-specific alignment and fault rules.

## Acceptance tests

`crates/top-bus/src/arbiter/tests.rs` exercises permutations of simultaneous
requests, priority at release, rotation and idle gaps, hand-over
and withdrawal, stale releases, reset, slot denial, fixed and external
wait timing, and continuation from a cut. An adopting family must also
compare uninterrupted and save/load runs at grant, sample, effect and
release boundaries, including a cut in a hold, with identical state,
target effects and per-cause observer totals.

## Unverified and open questions

**UNVERIFIED** for family integration, file round trips, debugger output
and performance. These are scheduling rules and synthetic tests. No new
silicon timing is asserted. Saturn priority and hand-over remain a board
choice ([U-4803](../unknowns/U-4803-saturn-cpu-bus-hand-over.md)), as do
ColecoVision READY timing ([U-4001](../unknowns/U-4001-coleco-wait-states.md))
and CD32 lock interaction with slots
([U-4908](../unknowns/U-4908-cd32-ec020-timing-on-chip-bus.md)).
