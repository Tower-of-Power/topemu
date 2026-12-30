<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0097 — Variable sections in scalar snapshots

- Status: Proposed
- Date: 2026-12-30
- Deciders: Owner or architecture guardian
- Inputs: PR #5105, `crates/top-tms34010/src/state.rs`, `crates/top-state/src/snapshot.rs`
- Amends: ADR-0003 §§2.2, 4, 5 and ADR-0071 §3

## Context

The TMS34010 tracks an optional graphics continuation for every saved
interrupt frame. Earlier T340 snapshots kept only the newest 256 entries.
At depth 260, four returns could lose the cursor of the interrupted operation.
There is no configured interrupt depth from which to size a fixed array.

## Decision

1. A whole snapshot implements `top_state::ScalarState`. Existing `Pod`
   values implement it with their original descriptors, lengths and codecs.
   A snapshot may also contain a final variable section of fixed-width
   `Pod` entries. The typed snapshot owns these entries and clones them
   when a slot needs an independent copy.
2. In Positional images a section follows the fixed fields as a big-endian
   u64 count and the entries in order. The descriptor appends
   `"section(u64;" descriptor(T) ")"`. File images use the array field
   length to count entries as specified in `docs/specs/STATE-FILE-FORMAT.md`.
   Both descriptors bind the entry type. Depth affects the scalar hash
   and leaves the schema digest unchanged.
3. For variable sections the caller measures the current cut before
   encoding. Existing envelope and chunk limits still apply. A short
   buffer or an unrepresentable size fails the save. Readers consume
   entries incrementally and validate the snapshot before commit.
4. Rewind zero-extends the shorter scalar encoding for XOR. Joined records
   use the wider difference and check the schema. Decoding the restored
   scalars determines where the zero padding begins. Reject nonzero padding.

## Consequences

The unmerged T340 v1 layout changes. Existing fixed layouts keep their
identity and their constant buffer bounds. A T340 snapshot costs time and
memory proportional to interrupt depth. The section includes empty frames,
so a nested handler setting PB cannot take another frame's continuation.

## Alternatives considered

A larger fixed array still loses state beyond its capacity. Mirroring
continuations in guest memory would change the program's visible stack.
A dynamically resized memory block would invalidate the page layout of
already allocated slots.

## Acceptance tests

In `crates/top-tms34010/src/tests.rs`, save and restore 260 suspended fills
through both wire forms, unwind every frame, and compare the pixels.
Exercise mixed empty and occupied frames, short buffers, malformed sections,
and rewind across changes of depth. Run the existing `top-state` tests and
`top-core` standalone identity tests for fixed layouts.

## Unverified and open questions

**UNVERIFIED** — No Midway board composition currently incorporates this
chip. A future composition must include the section when measuring its
own snapshots.
