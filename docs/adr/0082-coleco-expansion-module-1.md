<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0082 — Expansion Module #1 as the active board of a ColecoVision

- Status: Accepted
- Date: 2026-12-27
- Deciders: Architecture Guardian under the owner's delegation, 2026-12-27
- Inputs: [#2814](https://github.com/Tower-of-Power/topemu/issues/2814),
  [plan D4 and D9](../research/coleco/plan.md),
  [ADR-0045](0045-colecovision-family.md) §§3, 5–6 and
  [ADR-0020](0020-atari-2600-family.md)

## Context

The console selects an external A/V source at its RF modulator (Coleco
Technical Manual, section III, `official`). The adapter has its own bus,
cartridge socket, jacks and switches ([inventory](../research/coleco/README.md#18-expansion-modules),
`single-source`). A PAL ColecoVision counts 313 lines. The adapter can
produce a 312-line field or change its length in software. Advancing both
machines by one field would give them different elapsed times.

## Decision

1. The expansion connector selects one unit at power-on. Path
   `[5, 2, 0, 0]` selects Module #1. The console keeps its required firmware
   and an empty native slot. Only the module can advance. The private cold
   host can be inspected but receives no bus cycles, input or interrupts.
   This implements D9 without assuming a measured Z80 reset level.
2. [The assembly](../../crates/top-machine-coleco/src/em1.rs) owns the
   connection. It uses the 2600 assembly already exported by `top-core`.
   No family crate imports a sibling. There is one scheduler and one time
   domain at the selected module rate. The [session](../../crates/top-session/src/coleco/em1.rs)
   passes the module's actual field cuts, raster and PCM to the host. A
   hand controller moves to a module jack. Game Reset and Select are panel
   levels. Power restarts the running board.
3. [The 2600 state adapter](../../crates/top-core/src/a2600/state.rs)
   keeps all mutable state with the module, including input deadlines.
   Its existing instance paths are relative to the selected unit. The
   hosted fingerprint binds the connection revision, connector path,
   console identity and firmware to the 2600 launch. The File manifest
   lists the complete cartridge followed by the console firmware.
   The cold console has no mutable continuation and needs no new chunk.
4. [Runtime launch](../../crates/top-runtime/src/launch/coleco.rs) is
   explicit. It uses the 2600 mapper resolver after selecting the adapter.
   Desktop selection, hot switching, tapes and durable jack media are
   outside this decision.

## Consequences

There is no new time conversion, second event queue or shared bus.
Standalone fingerprints, schemas and files stay unchanged. The cost is a
cold console in memory and an additional identity calculation on launch.
The performance impact is **UNVERIFIED**.

## Alternatives considered

- A standalone 2600 launch would accept states made without the host.
- A second running scheduler would require an unverified clock relationship
  without an observable interaction between the two buses.

## Acceptance tests

The same synthetic cartridge must produce the standalone 6507 trace and
identical pixels and PCM on each region's module. Check both jacks and
the panel through guest reads, a cold host, deterministic continuation
and atomic rejection of mismatched firmware, cartridge, region and host.

## Unverified and open questions

The physical reset line, oscillator and jack wiring are **UNVERIFIED**.
See [U-4013](../unknowns/U-4013-coleco-expansion-module-1-host-state.md)
and [U-4016](../unknowns/U-4016-coleco-em1-jacks-and-regions.md).
