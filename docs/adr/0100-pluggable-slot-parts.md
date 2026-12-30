<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0100 — Pluggable units on cartridge and expansion slots

- Status: Accepted
- Date: 2026-12-30
- Deciders: Under the owner's delegation. Decision 3 applies the architecture
  guardian's ruling of 2026-12-24 on #3280
- Inputs: [#3280](https://github.com/Tower-of-Power/topemu/issues/3280) in
  [#3062](https://github.com/Tower-of-Power/topemu/issues/3062),
  [ADR-0002](0002-timebase-and-scheduling.md),
  [ADR-0003](0003-state-model.md),
  [ADR-0041](0041-pluggable-connections-mega-drive.md) §§2.1–2.6,
  [ADR-0082](0082-coleco-expansion-module-1.md) and
  [ADR-0092](0092-controller-port-peripheral-tree.md)

## Context

An Intellivision game writes a speech address while the Intellivoice sits
between the console and the cartridge. The voice unit must answer a read
first, let the cartridge see the write, keep its own clock and add its sound.
ADR-0041 gives the Mega Drive rules for that. Every other family has to
invent them, and seven plans ask for the same ones. A saved game or a refused
assembly then means something different in each family.

| Need | Where it shows |
| --- | --- |
| Pass-through chain | Intellivoice and ECS (`crates/top-machine-intv/src/lib.rs:79–96`), The Voice (`docs/research/odyssey2/plan.md:115–121`) |
| A processor inside a cartridge | Videopac chess module (`crates/top-odyssey2/src/chess.rs:12–33`) |
| A bus with no address | Channel F (`crates/top-channelf/src/slot.rs:4–8,38–50`) |
| A second picture mixed by the video chip | CD-i Digital Video Cartridge (`docs/research/cdi/plan.md:63`) |
| Automatic configuration | CD32 expansion (`docs/research/cd32/plan.md:250`) |
| Save data in the part | Saturn backup cartridges (`docs/research/saturn/plan.md:75,272`) |
| A whole machine of another family | Coleco Expansion Module #1 (`crates/top-machine-coleco/src/em1.rs`), Super Game Boy (`crates/top-core/src/snes/chips/sgb.rs`) |

## Decision

1. **Two contracts, one module.** `top_bus::slot` holds static declarations
   with their validation, and the typed bus contract of a slot. It is in the
   foundation because chips, families and machines all need it. The family
   declares its slots and units, the machine owns the units by value, and
   the session turns a refusal into text. A family may adopt either half
   alone. Decode, electrical rules and compatibility between two different
   slots stay with the family.

2. **Slots are fixed at power-on.** A slot lists the units it accepts, each
   with a permanent nonzero id. An `Assembly` is one checked list of parts.
   Another assembly is another machine. Nothing is plugged or pulled while
   it runs. Media inside a unit, such as a disc, and controller ports
   (ADR-0092) keep their own run-time rules.

   Address a slot with `top_bus::DevicePath`: a root number, then up to
   three slot numbers. Root numbers must not collide with the controller
   ports of the same family, so that one path names one place in saves and
   host events. A refusal names the first part that does not fit and the
   reason. Only when every part fits does it look for one that a cold host
   leaves dead (decision 5). There is no partial assembly and no "what if"
   mode.

3. **Three kinds of unit.** Apply the tests in this order.

   | Kind | Test | How it runs |
   | --- | --- | --- |
   | Active | It adds a master to the host's arbiter, has a bus master of its own that does not serve the slot, brings a time domain, or contains a whole machine of another family | A type parameter or a separate assembly of the host. Never a branch in the scheduler |
   | Clocked | It has an oscillator or a processor, and that processor serves the slot | Catch-up to the host tick before anything observes it, and at the deadline it reports |
   | Passive | Neither | Only in bus cycles |

   A processor serves the slot when its work is to answer what the host
   latched there. The chess module and the speech units are clocked for that
   reason. A unit that brings its own bus master and does not serve the host
   bus is active by definition, even on the host's own clock. Expansion Module
   #1 and the Super Game Boy are active, since each contains another
   family's machine with a cartridge connector of its own.

   Passing the bus through is a separate property that any kind can have.
   `UnitDecl::through` is the same bus offered again. `UnitDecl::own` lists
   connectors on a bus of the unit's own, such as the cartridge slot of a
   contained machine. Those are not part of the host's chain.

4. **A cycle has two halves.** First every unit on the bus drives or stays
   silent (`SlotUnit::drive`), with no side effect. The bus settles, with
   open bus supplied by the console. Then every unit commits the settled
   value (`SlotUnit::commit`), and only there can a read clear a latch.
   `SlotBus` lets the family name the cycle, the data, the lines and the
   rule for two drivers. Its cycle need not contain an address. A Channel F
   cycle is a ROMC state.

   A pass-through unit decides with `forward` what the unit behind it sees:
   the cycle, a translated cycle or nothing. The decision uses its latches
   before the cycle, for both halves. This covers a unit that answers reads
   ahead of the cartridge and shares writes, a bank latch, and a board that
   holds back the configuration cycles of the next one until it has a base
   address. That base address is state of the unit. Interrupt and presence
   lines come back through `forward_lines`. `Through` composes a unit and
   its occupant by value, without `dyn`, allocation or run-time recursion.

   `Through` routes a cycle in each half, so nothing may advance between
   them. A connector whose cycle takes effect at a later tick latches the
   sampled route with its transaction record (ADR-0002 §4.3) and commits to
   that route. Both units share the data wires: `forward` may change the
   address and the selects, not the data. A unit that transforms data
   composes its occupant itself.

5. **An active unit hands over explicitly.** Its declaration states the
   masters it adds, its time domains, the family it contains and what the
   host does. `Host::Runs` keeps both boards going. `Host::Cold` keeps the
   console in its power-on state with no cycles, input or interrupts, as
   ADR-0082 decides for Expansion Module #1. A cold host requires a
   contained machine on a root slot that selects both picture and sound, and
   every other root slot empty.

   A containing family lists the other one in `contains = [...]`. When the
   guest is composed in the machine crate, as ADR-0082 does, no family crate
   imports a sibling. The guest keeps its scheduler rules. Compare cuts of
   two domains exactly, under ADR-0002.

6. **Picture and sound keep their source.** Each output of a unit is absent,
   `Mixed` or `Selected`. The unit produces samples on its own grid. A mixed
   source goes to the mixer that combines it on hardware, for example the
   video chip that keys a cartridge picture behind its planes. A selected
   source goes through a switch. A switch that can move while the machine
   runs is state of the connector. The unit never writes to the host's
   frame or mix.

7. **State belongs to the unit.** A unit lists its chunk instances, which
   exist only while it is fitted. Two fitted units cannot own the same
   instance. Position fixes the path, so the same hardware behind another
   slot has another declaration. A contained family keeps its chunks, lock
   file and identity rules unchanged. The host adds only the state of the
   connector. Crossings in flight belong to the attached unit.

   A cartridge in a slot of the contained machine has a host path for
   topology and events (`[5]`, then socket 1), but its chunks, paths and lock
   file are the guest's, as in ADR-0082. `Assembly::guest` tells which unit
   owns that scope. Two scopes may hold the same path and chunk in memory.

   A state file has one namespace: no two of its chunks share
   `(type, path, kind)` ([State File format §2](../specs/STATE-FILE-FORMAT.md)).
   The composition that writes the file keeps that rule, not `Assembly`:

   - When only the guest has mutable state, as with a cold host, its chunks
     keep their own paths.
   - When both have mutable state, the composition puts the guest's paths
     under a root key that the host does not use, and takes it off again on
     restore. The mapping is fixed and one to one. Type, kind, version and
     layout do not change, and no lock row holds a path, so the guest's lock
     file and its standalone files stay as they are.
   - When a guest path has no room for one more key, the composition nests
     the guest's state in a chunk of the connector.

   The Super Game Boy already nests its Game Boy state in the SNES chunks,
   with remapped memory ids. That layout stays until its family decides
   otherwise.

   Save data also stays with the unit that holds the memory. Its
   `SaveId::at` is the part's path. Its role is the permanent key of the
   declaration, then `@` and that path
   (`crates/top-host-api/src/saves.rs:168–216`).

8. **Identity names the arrangement.** `Assembly::write` emits, in path
   order, each part's path, unit id, configuration fingerprint and image
   digest. The fingerprint covers settings and firmware. An optional image
   that is missing is part of the identity. Two arrangements of the same
   units differ. Version 1 is a byte 1, then for each part a byte 1, the
   big-endian u32 root, three slot bytes, the big-endian u32 id, 16 bytes
   of fingerprint and a byte 0, or a byte 1 and 32 bytes of digest. A byte
   0 ends the list. An assembly without parts writes nothing.

   A new machine folds these bytes into its identity. A released family
   keeps its fingerprint, and adds the bytes only when a unit is fitted that
   the fingerprint does not cover. Every earlier launch keeps its identity.

9. **Determinism.** Visit units in path order: root slots by number, and a
   unit before what is plugged into it. Never use registration order,
   addresses or hashes. All times are host ticks. A unit converts its own
   oscillator and saves the remainder unless the cut determines it. The
   earliest deadline of a chain is the minimum of its units. Each slot
   states its order for simultaneous events in its module header.

## Consequences

The module is additive. No family adopts it here, so savestates, lock files,
epochs, standalone identities and speed do not change. No family has to
change its savestates to adopt it later. Channel F's `Cartridge` trait and
the Intellivision's order of units already have this shape.

ADR-0041 still governs the Mega Drive, and `top_cart::SlotPath` stays. A new
unit is a declaration and an enum variant. A new active unit is still a
deliberate assembly with its own ruling.

## Alternatives considered

- **Reuse the tree of ADR-0092.** Its operations are plugging and removal at
  a cut. A slot never changes, and needs buses, chunks and active units.
- **One address-and-data trait for every slot.** Channel F has no address on
  its connector.
- **Trait objects in a registry.** They add a dispatch to every bus cycle and
  make the order depend on registration.
- **Call a contained machine clocked.** Catch-up from a bus access has no
  meaning when the host never addresses the guest.

## Acceptance tests

`crates/top-bus/src/slot/tests.rs` covers:

1. chain order, every refusal reason, malformed declarations and an endless
   chain
2. the reasons that make a unit active, an exclusive cold host, and the
   separate state scope of a contained machine
3. golden identity bytes, distinct arrangements, and an optional image that
   is missing, all zeros or another
4. a read answered ahead of the cartridge, shared writes, a latch that acts
   on the next cycle, two drivers, an empty slot, the earliest deadline and
   gated lines

An adopting family compares state, picture and sound at every cut with its
previous model, saves and restores with a cycle in flight, and shows that a
launch without the unit keeps its identity. If host and guest both have
mutable state, it also shows that every key of the file is unique.

## Unverified and open questions

**UNVERIFIED** — family adoption, the cost of `Through` in generated code, and
the slot view of the desktop. Hardware questions stay with their families,
such as [U-4013](../unknowns/U-4013-coleco-expansion-module-1-host-state.md)
and [U-4196](../unknowns/U-4196-voice-clock-rom-mix.md).
