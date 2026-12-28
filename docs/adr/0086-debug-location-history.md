<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0086 — Debug locations and image history

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture Guardian under the owner's delegation, decision C
- Inputs: [#4945](https://github.com/Tower-of-Power/topemu/issues/4945) (RE-CORE-06),
  [#4946](https://github.com/Tower-of-Power/topemu/issues/4946),
  [#4947](https://github.com/Tower-of-Power/topemu/issues/4947),
  [ADR-0084 §§2–6](0084-physical-debug-evidence.md) and
  [ADR-0013](0013-debugger-stop-and-replay.md)

## Context

A CPU fetches at PC 0x200 from bank A. Another CPU of the same ISA sees
bank B there. Later a transfer replaces A in RAM, then a second transfer
restores its original bytes. All four executions can show the same label
and two loads can have the same digest. A breakpoint on the first load
must never silently select the last.

`crates/top-probe/src/symbols.rs` indexes names by decoder and logical
address. Its flat nearest-name search can reach back across a bank boundary.
`crates/top-probe/src/symbols/source.rs` holds CPU source rows and breakpoint
starts. ADR-0084 supplies the event-time producer and backing, but the
dictionary alone cannot distinguish successive contents of RAM.

## Decision

1. **Qualify the location.** `crates/top-host-api/src/debug/evidence.rs`
   owns the value types. Within a composition use one ADR-0084 `StoreId`
   per physical store instance, including separately installed copies of
   identical media. Mirrors share a store. A bank selects a physical byte
   interval within it. Keep the producer instance, its logical space and
   address unit, logical PC, the mapping window and the generation occurrence
   together for lookup. An ISA, legacy CPU mask or bank register value alone
   cannot qualify a location.

   Supply a canonical contiguous window from the actual event mapping.
   Split at changes of backing, stride, generation, alias, mapping boundary,
   wrap or hole. For a window starting at logical L over physical bytes
   [P,Q), the first byte of address A is P + (A − L) × unit. Require an
   advertised plane, 0 ≤ P < Q ≤ store length, complete units and a checked
   exclusive logical end. `EvidenceView::location_scope` checks this geometry.
   The family owns the mapping proof, including the original fetch for a
   queued instruction. An unknown origin stays unqualified. Never substitute
   a later mapping or turn an incomplete lane into a complete address.

2. **Track continuity outside the machine.** The workspace assigns a fresh
   `ContinuitySegment` on attach, load, undo, user rewind, branch, reset,
   reconfiguration or any loss of observation that could hide a replacement.
   Never reuse a segment while its keys can be referenced. Keep independent
   workspace namespaces separate. A bank switch alone changes the mapping,
   without installing new bytes. Keep prior segments only as explicitly
   selected historical data. Never follow a current lookup into one.

3. **Separate content from occurrence.** An `ImageGeneration` has an
   `OccurrenceId` (segment and segment-wide ordinal) and an optional immutable
   `ContentDigest` (SHA-256 of the complete image bytes in increasing physical
   order). Identify the image extent separately in the range history. Partial
   knowledge gives no digest. Equal digests allow content sharing only.
   Assign an ordinal to the initial observed installation and a fresh one
   to each committed replacement, including an identical reload or a
   restoration of earlier bytes. A proven load can cover multiple ranges.
   Retain individual writer events even for unchanged bytes. Never infer a
   transfer boundary from byte equality or mere adjacency.

   Allocate ordinals in retained application order under ADR-0084 §4.
   Refuse further allocation on exhaustion. Never wrap or recycle published
   keys after eviction. For example, segment 7 can hold occurrences 1, 2
   and 3 with digests X, Y and X at the same store offset. After a user
   rewind, (8,1) is distinct from all three, even at the same machine tick.

4. **Bound sparse history.** The opt-in session collector (RE-CORE-13)
   maintains non-overlapping half-open byte ranges per store at a cut.
   Split on partial overwrite, preserve the unaffected pieces and share
   unchanged immutable pages by copy on write. Merge adjacent pieces only
   with identical occurrence, provenance and contiguous image offsets.
   Unobserved ranges stay unknown. Keep writer and transfer order separately
   (RE-CORE-14). Aliases consult the same physical history.

   Require finite record and byte budgets before enabling. Charge pages,
   intervals, indexes, retained versions, staged changes and rollback copies.
   Reserve for an entire update including splits before publishing. Evict
   oldest complete unpinned history deterministically, expose loss counts
   and report evicted history as unavailable. If an update still cannot fit,
   invalidate continuity and report loss rather than serving stale ranges.
   Disabled capture allocates and hashes nothing. Do not allocate a dense
   table proportional to an address space or clone a whole store per write.

5. **Publish only retained observations.** Mark ranges, references, counters,
   ordinals and derived bindings with the observer. Withdraw discovery and
   disposable checks with the machine under ADR-0084 §6. Publish exactly
   once for the retained [S,T) prefix. Internal replay restores its mark
   within the segment. It is distinct from a user timeline change.
   Keep every symbol, source, overlay, digest, occurrence, history and debug
   receipt outside File, Slot, rewind images, state hashes and movie identity.

6. **Resolve within a window.** `crates/top-probe/src/symbols/qualified.rs`
   owns an opt-in index. At a given address prefer an exact scoped user
   label, then a flat user label explicitly projected for that CPU, then a
   documented built-in, then a generated name. Keep aliases and origins.
   Preserve the first display name within a tier. Project only in-window
   flat entries and retain their existing primary name. For nearest lookup
   choose the greatest labelled address at or below the PC in this exact
   scope, then apply the same tie rule. Report distance in logical units.
   Stop even at physically adjacent window boundaries.

   Reverse lookup accepts a name only for one distinct qualified target
   after any scope filter. Multiple aliases at that target are harmless.
   Refuse ambiguity even at identical numeric PCs. Bind source tables to
   explicit scopes. Require both the original row start and queried PC in
   the window, honor exclusive ends and return only actual in-window starts
   for source breakpoints. Source lookup never manufactures a start at a
   clipped boundary. Keep the flat APIs and import formats unchanged.

## Consequences

The debugger can distinguish same-ISA CPUs and successive uses of the same
RAM. The qualified index costs storage per projected binding and borrows
source tables. Ordered indexes give deterministic traversal. The session
must supply window and installation boundaries. Savestate identity,
deterministic execution and the play path are unchanged. This decision adds
no family adapter, capture hook, wire command or new importer.

## Alternatives considered

- A global PC or decoder plus PC collides across instances and banks.
- A physical address alone loses logical aliases and RAM replacements.
- A digest as a generation key joins identical reloads. A tick or local
  counter alone repeats after rewind.
- A flat fallback after an unrestricted predecessor search can name the
  previous bank. Picking the first reverse match makes breakpoints depend
  on insertion order.
- Whole-store snapshots per write grow with store size and event count.
  Saving debugger metadata couples machine identity to observation.

## Acceptance tests

- `crates/top-probe/tests/qualified_symbols.rs` checks equal names and PCs
  across banks, stores, producers, replacement images, identical reloads
  and segment changes. Check word addressing, invalid windows, alias order,
  provenance, ambiguity and adjacent mappings.
- Check scoped source rows and reverse starts. Preserve flat maps, ELF,
  DWARF, vasm, ASM68K and SDCC results using synthetic project fixtures.
- Before enabling capture, test partial overlaps, alias writes, same-value
  reloads, exhaustion, eviction and timeline breaks. Compare retained
  ranges, occurrence IDs, losses, state and outputs after direct execution,
  split calls, discarded discovery and replay at common exclusive cuts.

## Unverified and open questions

**UNVERIFIED** until RE-CORE-13 and RE-CORE-14 are collector budgets, memory
measurements, replay parity and family transfer boundaries. RE-CORE-12 owns
transactional symbol loading and command integration. No hardware behavior
is inferred by this decision.
