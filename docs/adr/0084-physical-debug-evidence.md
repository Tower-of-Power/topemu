<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0084 — Physical debug evidence

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture Guardian under the owner's delegation, decisions A and D,
  recorded after independent cross-family review on 2026-12-28
- Inputs: [#4945](https://github.com/Tower-of-Power/topemu/issues/4945) (RE-CORE-02),
  [#4946](https://github.com/Tower-of-Power/topemu/issues/4946),
  [#4947](https://github.com/Tower-of-Power/topemu/issues/4947),
  [ADR-0004 §§8–9](0004-cpu-core-form.md) and
  [ADR-0013 §§1–3](0013-debugger-stop-and-replay.md)

## Context

Two CPUs with the same decoder can read the same address at the same instant.
A DMA engine can touch the same storage independently. A queued opcode may
execute after a bank switch, and even one word may cross two mapped windows.
Resolving the PC at a later debugger cut can credit the wrong bytes to the
wrong CPU.

All eight bits of `CdlFlags` already have meanings in
`crates/top-host-api/src/debug.rs`. The v1 exporter in
`crates/top-mcp/src/coverage.rs` emits the raw flags. The existing
`CycleBacking` in `crates/top-bus/src/lib.rs` describes a single-CPU board.
None of these interfaces can identify all the participants above.

## Decision

1. **Keep the old interfaces.** Preserve `CdlFlags(u8)`, v1 wire bytes and
   defaults, trace and CDL masks, `CYCLE_BACKING`, `wants_backing`,
   `cycle_backing`, and the MD stack callback and payload. Physical evidence
   travels in parallel. No new mask bit, global CPU enumeration, wire tag or
   family command is part of this decision.

2. **Name instances explicitly.** The session publishes a sorted dictionary
   for the composition. Assign stable numeric producer IDs by hardware
   instance, independent of discovery order, enabled filters, ISA and UI
   order. Keep assignments across equivalent starts and never recycle an ID
   for another instance. Declare CPU and ISA, DMA or device, a display name,
   optional debugger source, logical space and nonzero bytes per address unit.
   Give distinct stores distinct IDs and byte lengths even for identical
   contents. Aliases of one store share its ID. Declare supported
   `(producer, store)` planes explicitly. IDs are local to the composition,
   and event keys are local to one uninterrupted capture history.

3. **Resolve at the event.** The owner of the actual sample or committed
   effect supplies a value-only `EvidenceRecord` from
   `crates/top-bus/src/observe.rs`. Keep the logical base address in producer
   units. Split into 1, 2 or 4 byte fragments at every discontinuity, masked
   lane, store boundary or change of outcome. Byte positions are relative
   to the original transfer, including holes. Pack the first addressed byte
   in the low eight bits and clear unused bits. Each physical span is
   `[start, end)` in bytes with checked `start + size = end <= byte_len`.
   Use the sampled backing for reads and the bytes actually changed or
   accepted for writes, including writes of the old value. An ignored write,
   an unbacked port and an unknown mapping are distinct. None contributes
   physical coverage. Retain cycle kind, role and status. Only successful
   non-pin fragments may claim storage. For a partial failure, split the
   successful bytes from the failed or open-bus lanes. Retries add no extra
   sample.

4. **Join on the producing occurrence.** Use domain-tagged time, producer
   and producer-local ordinal across all event kinds at that instant. Assign
   ordinals before filtering in semantic phase order. Fragments of one event
   share that key and carry their own byte positions. Break cross-producer
   ties by the composition's application order and source rank under
   ADR-0013. Compare instants with its timebase. Never use callback arrival
   order or the raw domain number as time.

   Keep the exact fetch key, byte position, data and sampled span with each
   queued fragment in a bounded observer shadow. On consumption, emit an
   instruction fragment at the execution edge with its own key, logical PC,
   instruction byte position and original fetch position. Split again when
   origins differ. The fetch must precede consumption, including by ordinal
   on the same tick. The view checks this within a domain. A composition
   joining different domains must check it with its timebase before
   publication. Byte zero starts the instruction. A discarded prefetch
   remains only a cycle. Drop invalidated joins on redirects and edits.
   Missing provenance after attach, overflow or invalidation gives
   `Unknown` with no fetch link. Never peek at the current mapping to fill a
   gap. A retained instruction can outlive its fetch row.

5. **Bound both capture and reads.** `Observer::PHYSICAL_EVIDENCE` defaults
   to false. `emit_evidence` checks `ENABLED`, the static opt-in and
   `wants_physical_evidence()` before constructing a record. Guard all
   related staging and resolution the same way. Disabled means zero
   allocations, zero samples and no shadow tables. Play has no extra
   observer path. Use the existing family multiplexer (MD `SharedObserver`)
   without a new scheduler specialization.

   `crates/top-host-api/src/debug/evidence.rs` limits a session to 64 producers,
   256 stores, 1,024 planes, 64 UTF-8 bytes per name or ISA, 32,768 fragments
   and **8 MiB (8,388,608 bytes)** of evidence payload. Count retained and
   provisional fragments, pending joins, dictionary storage and rollback
   copies together. Reserve within both bounds. Reject oversized dictionaries
   before enabling. On exhaustion discard the incoming event as a unit,
   increment the saturating dropped-fragment count and invalidate affected
   joins. Never wrap an ordinal into a live key. Filtering is not loss.
   The collector owns admission and ordering. The borrowed view checks
   dictionary, reference, span and count bounds without allocating.

   `Probe::physical_evidence()` defaults to `None`. The optional object-safe
   `PhysicalEvidence::read` exposes only retained records at a cut. A disabled
   collector returns `Unavailable`, integrity refusal returns `Refused` and an
   undeclared selection returns `InvalidTarget`. An advertised plane with no
   samples reads empty. Only the full record stream includes nonphysical
   outcomes. Keep family queries and commands in
   `crates/top-host-api/src/debug/family/<fam>.rs`.

6. **Withdraw with the machine.** Use `Rewind` in
   `crates/top-core/src/exec.rs` to mark at entry S. Journal rows, pending
   fetches, joins, ordinals, derived coverage and loss counters together.
   Preserve the accepted prefix. Publish exactly once over exclusive
   `[S,T)` from clean discovery or, after restoring S and its mark, from
   replay ignoring stop answers. Replay still delivers ordinary observations.
   Restore the T mark after disposable equality checks. Withdraw all staged
   changes on error. Keep future announcements private until eligible.
   A pending pre-phase at T contributes nothing until executed. Reset debug
   history on user load, undo, rewind, reconfiguration or an unobserved gap.
   No evidence or join receipt enters File, Slot, rewind images, hashes,
   movie identity or persistent storage.

7. **Require proof before enabling batched stops.** Observation grants no
   stop authority. For a mid-batch stop such as SVP, first demonstrate the
   precise event edge, all least-cut ties, exclusive rollback and replay,
   pending/resume behavior and equality of state and outputs to uninterrupted
   execution at each common cut, including continuation beyond the batch.
   Until the family supplies this ADR-0013 proof, refuse the stop. Rounding
   to a batch boundary and persisting a receipt are both forbidden.

### Worked synthetic example

At tick 40 producers 7 and 9 (two test16 CPUs) each read address 255 at
ordinal 0. Both observations survive on store 1, bytes `[255,256)`. Producer
30 (DMA, two bytes per address unit) reads logical 3 on store 4, `[6,8)`.
An ignored write to the program window produces no physical span.

In a separate run, CPU 7 fetches a word at 255 at tick 40, ordinal 0.
Position 0 is byte 0x52 on store 1, `[255,256)`. Position 1 is 0x73 on
store 4, `[0,1)`. A remap puts a second fetch of 255 at ordinal 1 on
store 1, `[1,2)`. At tick 41 the CPU consumes the first word. Its two
instruction fragments point to ordinal 0, positions 0 and 1. Discovery
past an exclusive cut of 41 must withdraw both instruction fragments
while keeping the earlier fetches. Continuing across 41 publishes the
two fragments exactly once.

## Consequences

The same storage can be attributed independently to each producer. Enabled
capture costs bounded journal space and per-fragment work. Selecting a plane
scans a bounded slice. Savestate identity and deterministic execution are
unchanged. Fetch staging (RE-CORE-02-FETCH), sparse CDL (RE-CORE-03),
interchange and individual family adapters are separate work.

## Alternatives considered

- Widening the v1 byte or allocating bits per ISA breaks existing readers
  and still aliases identical CPUs.
- A single last-backing slot loses interleaved producers and split words.
  Re-decoding at retirement loses the original mapping.
- Publishing directly during discovery leaks withdrawn events. A separate
  scheduler or a persistent debug receipt changes execution or identity.

## Acceptance tests

- Compile an unchanged legacy probe through `dyn Probe`. Check the default
  absence of evidence, all 256 flag and mask byte round trips and named bit
  assignments. Preserve existing v1 golden exports and single-CPU and MD
  stack behavior.
- Exercise both synthetic examples, an unsupported pair versus an empty
  plane, rejected malformed spans and excess records, and a disabled
  observer whose record constructor must never run.
- Before enabling a family, compare retained records, drops, canonical state
  and confirmed outputs across direct execution, split calls, discarded
  discovery, replay and equality checks. Include queue flush, mapping
  change, load, overflow, interrupted batch and same-tick multi-source ties.

## Unverified and open questions

**UNVERIFIED** for production families are collector memory measurements,
replay parity and batched stop proofs. This contract enables no family and
makes no new hardware claim.
