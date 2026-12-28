<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0092 — Controller ports form a tree of peripherals

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture guardian under the owner's delegation, after independent review
- Inputs: [#3296](https://github.com/Tower-of-Power/topemu/issues/3296) in
  [#3062](https://github.com/Tower-of-Power/topemu/issues/3062), #3280, #3287,
  [ADR-0002](0002-timebase-and-scheduling.md) rules 2 and 10,
  [ADR-0041](0041-pluggable-connections-mega-drive.md) D5,
  [ADR-0065](0065-controls-pointers-and-vibration.md) §§1, 6–7 and
  [ADR-0070](0070-save-media.md) §§2.4–2.5

## Context

A player pulls out a controller carrying a memory unit. The machine must stop
routing input to the controller, confirm the unit's working image and remove
both devices at one instant. A list of player numbers cannot tell the session
which image leaves. A second problem is a controller that occupies both ports
and has two sockets of its own. Removing either of two independent copies
would leave half a controller.

The Mega Drive has a typed port and attachment
(`crates/top-io/src/port.rs:49`, `crates/top-io/src/lib.rs:449`).
The host can already address sockets, change units and query their occupants
(`crates/top-host-api/src/lib.rs:422–440,802–848`). Each session supplies
its own connection rules, for example `crates/top-session/src/n64/input.rs:233–253`.
A query by path alone cannot enumerate the sockets of a newly attached part.

## Decision

### 1. Declare the possible connections

`top_io::tree` owns the bounded topology and its validation. Each family
supplies a static list of root connectors. Each connector lists the devices
it accepts. Each device declares its own sockets, whether insertion needs an
image and any second root it claims. The machine owns the live tree and
the typed device implementations. A chip using another chip still meets it
through the family assembly. No chip dependency or new dispatch in the
scheduler follows from a declaration.

Use `top_bus::DevicePath` (`crates/top-bus/src/path.rs:9–35`) unchanged for
settings, host events, movies, saves and state. A root is a port number
other than the reserved console value. Append up to three socket numbers
in 1..=255, with only zeroes after the last one. Siblings have unique
numbers. A nonzero device ID has a permanent meaning within its connector.
Zero selects empty. A missing parent makes the path unavailable.

Validate every offered branch before use. Reject duplicate numbers or IDs,
cycles through an ancestor, and sockets beyond the fourth device level.
Different branches may reuse the same declarations. Unroll a repeatable
chain to its supported depth. A longer address requires a new host contract.
At most 32 parts can be present at once, counting adapters and media. This
covers two six-way taps with twelve pads and four controllers with two
accessories each. A full tree refuses another plug before any state moves.

A two-plug unit names a distinct, declared second root. Only a root device
can claim one. Both must be free. The declared primary owns the only state,
controls and children. The secondary is reserved until the primary leaves.
It has no alias paths. Removal through the secondary is refused.

These are shapes the contract must express, taken from #3296, ADR-0065 §12
and the family plans, with no assertion about electrical behaviour.

| Use | Representation |
| --- | --- |
| Saturn multitaps | Two root devices, each with sockets 1 through 6 |
| Nintendo 64 | Controller, pak socket, then a cartridge socket on a Transfer Pak |
| Dreamcast | A controller offers separate sockets for a VMU or Purupuru, subject to that socket's choices |
| Pippin ADB | Each pass-through device exposes the next connector. Bus addresses remain protocol state |
| Coleco Roller Controller | One primary with a second plug and two downstream controllers (`docs/research/coleco/plan.md:39`) |
| PlayStation | Preserve ADR-0065's distinct controller and card roots. A card behind a tap uses the card root and socket number |

A family may impose additional constraints across connectors, such as a
paired selection on the PlayStation. Validate the whole proposed edit in
the family before committing it. Cartridge and expansion assemblies under
#3280 retain their own paths and power-on rules. A cartridge carried by a
controller accessory lies below that accessory.

### 2. Apply changes at a cut

The session stamps an omitted time at the accepted cut. It owns admission,
the monotonic machine timeline and movie order. Apply events in that order,
including ties. Never sort changes by path. `Tree::apply` requires the event's
domain and edge to match the supplied cut. No private clock or queue is
introduced. A family with a timed queue delivers an admitted change only
at its effect cut. At one instant samples see the old state and cycle starts
see the result of all changes, as in ADR-0002.

| Host request | Operation |
| --- | --- |
| `Attach` (43), nonzero ID | Plug a device without an image into an empty connector |
| `Insert` (46) | Insert an image-bearing device after ADR-0070 checks |
| `Attach` (43), zero | Unplug the indicated occupant and every descendant |

Each event sees earlier accepted changes. Plug the parent before the child.
To swap, unplug then plug. An occupied target, absent connector, empty
removal, wrong event kind, unknown ID or resource conflict refuses that
event without changing topology, state or the movie log. Earlier accepted
events stand. A session that offers one compound edit must preflight all
steps on a copy and reserve all resources before publication. Keep the
existing meanings of legacy events and wire tags.

For unplug, enumerate `removals` in reverse lexicographic path order.
Children precede parents and higher numbered siblings leave first. Stage
the last images and release held inputs and motor outputs for those parts.
Commit the removals together, including release of any second root.
An empty connector contributes no device response or stale level.
The family specifies pull levels, presence bits, timeout, detection delay,
the fate of a transfer in flight and initial state on insertion. There is
no common byte value for absence.

### 3. Keep state and storage with the part

A part's path and ID select its family state, including input levels,
protocol phase, outstanding edges and any working memory. Moving entries
in the sorted tree must preserve all surviving state by path. On replug,
initialise transient state afresh. For a unit with storage, use the same
path in `SaveId::at` and the permanent declaration key in the role
(`crates/top-host-api/src/saves.rs:168–216`). A unit may own several
declarations. Never persist a declaration index or use a path as a medium tag.

The session checks shelf image, digest, length, tag and writer ownership
before insertion. It passes recorded clock and protection data to the
machine. On removal confirm every departing unit's image at that cut,
retain the writer lock through persistence, and reinsert from the latest
session image. End rewind history on a media change (ADR-0070 U8–U13).
Only confirmed cuts reach the writer. A failed preflight publishes nothing.

### 4. Canonical identity and load

Within one machine declaration, `Tree::write` identifies the live topology.
Version 1 is a byte 1, a one-byte count and exactly that many 11-byte rows.
Each row holds the big-endian u32 root, three socket bytes and the big-endian
u32 device ID. Sort strictly by numeric root then socket bytes. Parents
precede children. The declaration determines the second plug, so it has no
row. Addresses in memory, unused capacity, labels and edit history contribute
no bytes. Never reinterpret an existing ID or change its span in place.

`Tree::read` builds a separate candidate, checking version, exact length,
bounds, order and all connection rules. A family validates the matching
state for every part before installing it. Include the topology and per-part
state in deterministic snapshots when a family adopts the contract.
Power-on machine identity stays fixed during edits. The topology encoding
alone says nothing about the identity or contents of an inserted medium.
Compare medium tags before a file load in `FileMachine::admits_file`,
refuse changed units and detach differing images of the same unit under
ADR-0070 T2–T4. Rebuild host views from the loaded state.

This module registers no chunk and changes no schema, epoch, standalone
identity, wire format or existing caller. A future family adoption that
changes a layout follows ADR-0003 and the append-only lock process.

### 5. Project the tree to the host

The session walks roots and the selected devices' sockets by number.
Project one row per reachable connector, including empty ones, with its path,
accepted IDs and labels, selected ID, image requirement and any claim owner.
Show a reserved root as a read-only link to its primary. Suppress conflicting
edits and revalidate on admission. The desktop can expand a device by
following its socket declarations, without probing all possible numbers.

Use `PortSet::devices/device` for roots and `socket_devices/socket_device`
for sockets. A reachable empty socket answers `Some(0)`, a missing one
`None`. Resolve controls, keys and rumble by that same path. Keep labels,
bindings and translated text above the machine. A host needing enumeration
must project the rows through a family-neutral host descriptor in the session.
The current fixed status summary cannot enumerate arbitrary descendants.
Adding that surface and migrating callers are follow-up work.

## Consequences

The live tree uses fixed storage. An edit scans or moves at most 32 live
parts, plus searches of static choices. Validation visits the declaration at
construction. Existing per-cycle paths and savestate identities are unchanged.
Families retain responsibility for bus accuracy and transactional media
handling. Declared limits bound the depth and capacity of future accessories.

## Alternatives considered

- Flat player slots lose the parent relation needed for ejecting a subtree.
- A general graph gives a shared device several paths, making save roles and
  removal ambiguous. A second plug needs only a reservation.
- Recording an array index makes replay depend on the order of earlier edits.
- A separate timed queue would duplicate session admission and require new
  saved state.

## Acceptance tests

1. Exercise a flat port, a controller with a pak and the full three-socket
   path. Share declarations between siblings and reject cycles and excess depth.
2. Refuse incompatible devices, wrong timestamps, malformed paths and overflow
   without mutation. Reserve two roots atomically and release them together.
3. At one tick, distinguish parent-first from child-first edits. Check exact
   removal order, empty descendants after replug and unaffected siblings.
4. Compare golden topology bytes across histories. Round-trip a nested unit
   and a spanning device. Reject duplicate, unsorted, truncated, trailing and
   orphan rows.
5. On family adoption, replay an eject and reinsert, compare full state and
   save roles, check a mismatched medium load and verify desktop enumeration.

## Unverified and open questions

**UNVERIFIED** — Family wiring, desktop projection, device-specific absence
and transfer timing, movie and save integration, and performance measurements
are outside this shared model. Tests 1–4 live in
`crates/top-io/src/tree/tests.rs`. Test 5 belongs to each adopting family.
