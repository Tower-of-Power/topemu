<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0093 — Serial links and network peers

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture Guardian under the owner's delegation
- Inputs: [#3424](https://github.com/Tower-of-Power/topemu/issues/3424),
  [#3062](https://github.com/Tower-of-Power/topemu/issues/3062),
  [ADR-0040 §§2.3, 2.7, 2.10 and 9](0040-multi-machine-bench.md)

## Context

Two machines can send a byte at the same instant that one changes its
ready line. Calling into the other UART immediately makes the result depend
on which machine ran first. Waiting for the next picture loses the order of
the stop bit, the ready change and the guest interrupt. A socket callback
that changes the machine directly also makes replay depend on host timing.

The existing models expose different kinds of evidence at a cut.

| Existing path | Boundary to preserve |
| --- | --- |
| Game Boy pair and phone | The pair owns its serial topology. The session admits telephone words at a cut and the line has independent deadlines (`crates/top-session/src/gb_pair.rs:14-23`, `crates/top-session/src/gb_pair/line.rs:2-9`, `crates/top-runtime/src/bench/gb_phone.rs:39-70`). |
| Neo Geo Pocket | The fused pair crosses starts and flow control after sampling both boards. Its receiver samples before the transmitter finishes (`crates/top-core/src/ngp/pair.rs:5-18,124-137`, `crates/top-session/src/ngp/pair.rs:119-137`). |
| PlayStation SIO1 and Game.com LINK | The cables cross pin changes. The bench owns propagation (`crates/top-runtime/src/bench/psx.rs:31-33,80-117`, `crates/top-runtime/src/bench/gamecom.rs:30-34,54-84`). |
| WonderSwan | The UART owns the countdown and drives a completed frame with a rate tag (`crates/top-wswan/src/serial/link.rs:10-37`, `crates/top-runtime/src/bench/wswan.rs:48-80`). |
| XBAND and Mega Net | Disconnected modem status is a boot option. The gateway has host timeouts and a separate framing protocol (`crates/top-session/src/snes/mod.rs:109-110,307-312`, `crates/top-runtime/src/meganet/gateway/link.rs:2-22`). |

## Decision

1. **Keep the connector independent of the family.** Put the typed contract
   in `top_bus::serial`. This foundation is available to chips, operating
   systems and families. `top-io` is itself a chip. A family adapter owns
   the mapping to its opaque connector name, versioned value word, polarity,
   pin assignments and timestamped host events. Check modes and reject
   malformed values before admission. The workbench continues to know only
   ends, times and opaque words. Nothing adds a family to the scheduler.

2. **Choose the observable unit at fitting.** An endpoint reports one
   drive per end at a tick. The exchange samples both drives before
   delivering either input. A null modem crosses directions, loopback
   returns each drive to its sender and an open wire supplies no peer.
   For completed UART frames, cross the byte, RTS to CTS and DTR to DSR.
   Control-only changes carry no byte. An open UART starts with controls
   deasserted and receives nothing. Flow control affects future launches
   where the device specifies it. The UART owns buffering, errors, IRQs,
   rate matching and sampling. Use pin transitions or start events where
   software observes them. A completed-byte adapter cannot replace those
   models without a differential proof.

3. **Charge serialization once.** For an integer component rate H and baud
   B, a continuous burst starting at t completes after n bits at
   `t + ceil(n * H / B)`. Keep the fractional phase through adjacent
   frames. Reanchor after an idle gap. Count start, data, parity and stop
   periods as the endpoint specifies. A frame clock is optional for an
   endpoint without its own countdown. The wire adds only propagation L.
   For synchronous transfer one selected master supplies sampling strobes.
   Each strobe captures both pre-shift data bits. Only a connected slave
   sees the strobe. An isolated master samples the configured idle bit.
   Bit order and edge selection belong to the shift engines. Same-edge
   feedback stays under C8.

4. **Settle at cuts under ADR-0040.** Collect drives for tick t in end
   order, compute inputs once and admit them at the receiver cut for
   `t + L` before drives there. L is positive. Holds freeze component
   time. Respect the C5 horizon and roll back speculative effects under C6.
   The reference harness uses one aligned grid and refuses skipped arrivals,
   duplicate batches, backward time and overflow. In a real cable adapter
   use the pure exchange in `Cable::settle` and let the bench add L and
   store arrivals exactly once (`crates/top-workbench/src/cable.rs:17-25`).
   T5 still rejects unequal grids. Cross-family connectors can share the
   contract now. Unequal rates such as NGP and Dreamcast require §9's
   cable clock, period check, exact ceiling onto the receiver grid and
   strict frontier check before fitting. This decision activates no new law.

5. **Keep streams above the wire.** A Bluetooth-style socket uses two
   independent ordered byte FIFOs. A full direction applies backpressure.
   Retry the unaccepted byte, drain accepted bytes before EOF and preserve
   repeated values. Packet boundaries, retransmission, UART handshakes
   and transport timeouts do not enter this stream interface.

6. **Model the outside explicitly.** An offline modem can be a scripted
   endpoint or a stateful cable with its own deadlines. Dialling, carrier,
   ringing, disconnects and service replies are deterministic inputs or
   consequences of saved state. Model a network peer the same way, keeping
   packet boundaries when the guest observes them. Only the runtime can
   own live I/O. Admit each external input at a cut, record the turn,
   cable, end and value in acceptance order, and replay solely from the
   log. Include status, errors and timeouts. A transcript can supply one
   timed batch per end per tick. Bind any referenced payloads to immutable
   content by digest. Missing input history makes a live session
   non-replayable. Never reconnect on restore or transmit speculative
   output. An irreversible send also requires a rewind barrier.

   Today `BenchEvent::Outside` retains only the last value per end before
   a turn and output to outside ends has no consumer
   (`crates/top-workbench/src/bench/linked.rs:266-289,578-582`).
   A future adapter must queue bytes or encode a batch before admission
   and add a committed output sink before enabling live services.

7. **Checkpoint the component together.** Identity includes ordered ends,
   wire mode, idle level, clock owner, rates, frame format, latency, peer
   kind and revision, and script identity. Save partial shifts, countdown
   and phase, control levels, FIFO contents and close state, pending
   arrivals, peer state, deadlines and replay position at the same cut.
   Validate before resuming and restore all participants on failure.
   A cold harness reset clears both endpoints and in-flight work. A guest
   reset follows that device's rules and cannot discard a peer's state.
   The helpers define no file layout. A future adapter must version its
   state under I1–I6 before shipping.

## Consequences

The contract is additive and uses `no_std` with `alloc`. Routing and
timing need no allocation. Reference queues cost space proportional to
pending work. Existing fused machines, bench files, movies, schemas and
standalone identities stay unchanged. Family adoption is separate and
requires the C6 comparison and §2.13 cost gate before retiring a model.

## Alternatives considered

- A universal byte queue hides observable edges, flow control and gaps.
- One physical UART model for every connector invents timing for socket
  streams and loses device-specific sampling.
- A common clock built from the least common multiple of every oscillator
  shortens the time horizon (ADR-0040 §9.1).
- Direct socket reads in the kernel make pause, rewind and replay depend
  on the host. A new fused pair for each peer duplicates the scheduler.

## Acceptance tests

Exercise simultaneous frames and handshakes, clock ownership, idle and
looped lines, 9,600 and 38,400 baud, fractional phase, latency boundaries,
split runs, reset, stream backpressure and offline replay in
`crates/top-bus/src/serial/tests.rs`. For each adoption compare seat and
cable hashes at every cut against the existing model, including interrupt
and mid-frame cuts, restore and both one-tick latency mutants.

## Unverified and open questions

**UNVERIFIED** for production adapters, live network traffic, throughput
and unequal-grid execution. Hardware gaps remain tracked in
[U-1357](../unknowns/U-1357-ngp-wired-link.md),
[U-3402](../unknowns/U-3402-ngp-dc-scif-gap-and-baud.md) and
[U-3870](../unknowns/U-3870-gb-mobile-adapter-call-between-phones.md).
