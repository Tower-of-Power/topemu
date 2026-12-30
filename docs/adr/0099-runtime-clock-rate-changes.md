<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0099 — Clocks that change their rate at run time

- Status: Accepted, subject to the draft checks and independent review of the implementing revision
- Date: 2026-12-30
- Deciders: Architecture guardian under the owner's delegation
- Inputs: [#3065](https://github.com/Tower-of-Power/topemu/issues/3065) in
  [#3062](https://github.com/Tower-of-Power/topemu/issues/3062),
  [Saturn plan](../research/saturn/plan.md) gap G2,
  [ST-V plan §2.2](../research/stv/plan.md),
  [ADR-0056 §2](0056-saturn-family.md),
  [ADR-0094](0094-zeebo-and-ngage-identity-allocation.md) decision 3
- Amends: [ADR-0002 §2.4](0002-timebase-and-scheduling.md),
  [ADR-0003 §3.1](0003-state-model.md)

## Context

A Saturn program asks the SMPC for the 352-dot clock. One processor has
already made an access at clock 1,037 and the other stands at clock 1,000.
If the new length applies to every clock number, the access that was made
moves to another tick. If it applies from the current tick, the clock that is
under way gets a length that neither setting has. Repeated switches then
shift the processors against the sound samples and disc sectors.

ADR-0002 §2.4 fixes every ratio at power-on. It lists three conditions for a
later change and designs none. ADR-0056 §2 closed the Saturn's gap inside its
machine: the domain keeps one rate, and a saved origin says where the clocks
lie on it (`crates/top-machine-saturn/src/processor.rs:120-240`). The ST-V plan
needs the same rule, and other families had no shared contract to follow.

## Decision

1. **The domain keeps its rate.** A `DomainId` still names one grid with a
   fixed tick. A switched clock is a count of its own edges since power-on,
   placed on that grid by an `Epoch`. It gets no `DomainId`, and its edges
   never travel as a `Time`. Sound samples, disc sectors and host samples
   keep their own periods on the grid, so a switch does not touch them. Video
   does so only where it has a clock of its own. Dots that are counted in the
   switched clock, as on the Saturn, change length with it.
   `top_time::SwitchedClock` owns the arithmetic. The family owns the
   command, its duration, the resets around it and the settings it admits.

2. **An epoch starts on a whole tick.** For an edge `k` at or after the
   origin of its epoch,

   ```text
   tick(k) = ref_origin + (k - edge_origin) * num / den
   ```

   A change at edge `k` is admitted only when `tick(k)` is an integer. The new
   epoch starts at that tick and edge with phase 0, so nothing is rounded and
   no error can build up over any number of changes. With `den = 1` every edge
   qualifies. Otherwise every `den`-th edge does, and `next_whole_tick` finds
   it. A machine that has to change on any edge chooses a grid on which both
   lengths are whole, as the Saturn does. Never round the origin.

3. **The edge of the change belongs to both lengths.** It ends the last old
   period and starts the first new one, at one instant. Choose it at or after
   every edge already used: the position of each owner of the clock, each stamp
   it produced and the first edge not before the instant that each device on
   another clock has reached. No clock is added or lost, and time does not go
   back.

   At that instant the change keeps the place that the family gives its
   cause in its tie order (ADR-0002 §8). It is made between two steps. Events
   that come earlier in the order see the old setting and later ones the new
   setting. Both compute the same tick for the edge.

4. **One earlier epoch is kept.** An edge below the present origin belongs to
   the earlier epoch and any other edge to the present one. The number is
   therefore the epoch identity that ADR-0002 §2.4 asks for, and records
   need no tag. A second change would drop the earlier epoch, so it is
   refused while anything live stands before the present origin. Live means
   the position of each owner, every stamp not yet consumed, and, for another
   clock, the instant each device has reached and every input not yet
   delivered. An instant of another clock counts as both edges around it
   (`edges_around`). The earlier edge keeps the epoch that its conversion
   needs, and the later one keeps the change from coming before it. The oldest
   edge decides about the history, not the latest.

   The family keeps a refused request as saved state and makes it at the first
   step that allows it. An owner that is switched off does not hold it up.

5. **Posted work keeps its unit.**

   | Work posted before the change | Kept as | After the change |
   | --- | --- | --- |
   | Deadline or occupancy counted in the switched clock or in dots made of it | edge number | The same edge. Periods from the change on have the new length. |
   | Deadline of a clock with its own period: sound, disc, host, independent video | reference tick | The same tick. |
   | Access or line change already stamped | edge number or tick | The same instant, by decision 4. |
   | Cached tick of a future edge, scheduler frontier | derived | Recompute it from the edge before the next step. |

6. **Conversions are exact and round only at a receiver.** Order two events
   with `compare`, which cross-multiplies in `u128`. A cycle that waits for an
   event of another clock starts at `first_edge`, and a line sample uses
   `first_edge_after` (ADR-0002 §2.3). Do not feed a rounded result back into a
   time that is kept. The bounds of ADR-0002 §2.3 hold unchanged: an instant
   has a numerator below 2^96, and a product with another denominator stays
   below 2^128. A result that does not fit is `None`. The family's timebase
   checks the horizon before it commits a step.

7. **A state saves two epochs and the request that waits.** Encode
   `SwitchedClock::epochs()` with the existing `Epoch` codec, oldest first, as
   `[Epoch; 2]`. On load, `restore` checks that the two meet at one instant.
   The family checks that both ratios are settings of the powered board, that
   the origin lies before the horizon, and that no live edge or instant of
   another clock lies before the earlier epoch. An instant for which
   `edges_around` gives `None` can never be delivered, so the load is refused
   before it commits.

   The change follows from guest state, so movies and rewind record nothing
   new. A family that adopts this in a layout already shipped appends the
   fields under a new chunk version (ADR-0003). An older state had one epoch
   for the clock, at power-on or rebased, and both epochs decode to it. This
   holds only for phase 0, which `restore` checks. A clock with a power-on
   phase is outside this contract. The family tests its migration with a file
   of the old version, and tests cuts before and after a change and with a
   request that waits.

   ADR-0003 §3.1 puts the ratio and phase of every epoch in the identity. For a
   switched clock the identity holds the ratios the board can select and the
   one it powers on with. The two saved epochs are scalars, so a switch does
   not change the fingerprint. A load compares the identity before it reads any
   clock, so a new chunk version cannot repair a changed identity. A family
   that has shipped files keeps its identity bytes: the ratio field stays and
   now means the ratio at power-on, and the board already decides the others.
   If the bytes have to change, the family first defines how an old identity is
   checked and mapped. The test with an old file covers this path.

8. **A fixed clock pays nothing.** `Timebase`, `ClockDef`, `Time` and the
   existing grids have no new branch or field. Rebase stays off for a switched
   clock, because moving one origin alone would part the two epochs.

   A machine whose lengths are whole ticks may keep its own `u64` form when a
   test compares it with this contract. The Saturn does. Its origin, layout
   and speed stay as they are.

## Consequences

ADR-0002 §2.4 no longer limits a change of ratio to power-on for a clock of
this kind. ST-V can take the shared type instead of copying the Saturn's
conversion. No `DomainId`, schema, behaviour epoch or saved layout changes. A
family with a rational length has to wait for a whole tick, up to `den - 1`
edges after the edge it wanted. It must record that delay as part of its model
or choose a finer grid.

## Alternatives considered

- **A domain whose tick changes length** (Saturn plan D3). Every comparison
  with sound, disc and picture would depend on the history of the rate.
  ADR-0056 rejected it.
- **A phase in the new epoch.** An edge at 1/2 tick has no place in an epoch
  with denominator 3. This is the failing scenario of ADR-0002 §2.4.
- **Rounding the origin to a tick.** Each change adds an error of up to one
  tick, and the audio drifts with the number of switches.
- **A list of all changes.** The state would grow with play. No live stamp
  needs more than one earlier epoch once a second change has to wait.
- **Moving the Saturn to the shared type now.** It changes a shipped layout
  and puts `u128` arithmetic into its step loop, with no change in behaviour.

## Acceptance tests

- In `crates/top-time/src/switched.rs`: 600 switches back and forth on the
  NTSC and PAL Saturn grids, inside lines, compare every sound sample and disc
  sector with integer sums. A walk over rational rates checks order, both
  alignments and monotonic time at every edge against a second rational grid.
  A queued record, a line change that is not yet sampled and a device that is
  ahead each hold off a change. Refusals leave the clock unchanged, and the widest values do
  not overflow.
- In `crates/top-state/src/codec.rs`: the two epochs round-trip through the
  `Epoch` codec before and after a change, and the clock goes on the same.
- In `crates/top-machine-saturn/src/processor_tests.rs`: the Saturn's saved
  origin gives the same ticks, edges and refusals as the shared contract.

## Unverified and open questions

No machine uses `SwitchedClock` yet, so its cost in a step loop is
**UNVERIFIED**. The instant at which the hardware switches, and the order of
reset release, NMI and clock lock, remain open for the Saturn in
[U-4851](../unknowns/U-4851-saturn-clock-change-settling.md) and for ST-V in
[U-6040](../unknowns/U-6040-stv-clock-area.md).
