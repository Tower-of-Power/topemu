---
system: md
component: "Graphics packs, Mega Drive execution policy"
question: "What does running the plain Mega Drive composition under `Tapped` with a graphics pack cost against `Play`, per frame and in the release build?"
impact: high
impact_note: "decides whether graphics packs ship for cartridge games or start on Mega CD only"
filed_from: "[ADR-0043](../adr/0043-graphics-packs-and-content-overlays.md) §7.2"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3800 — Cost of a graphics pack on the plain Mega Drive composition

## Question

A graphics pack needs the layer records of the Mega Drive VDP. They are
emitted only under an execution policy that carries a presentation observer:
`Tapped` (`crates/top-core/src/exec.rs:602`). Today one session uses it, the
Mega CD one (`crates/top-session/src/system.rs:575`); the plain Mega Drive
session runs `Play` only (`crates/top-session/src/system.rs:443`).

Two numbers are not known:

1. The frame cost. How much slower than `Play` is a Mega Drive field under
   `Tapped` with the layer records on, one XXH64 per fetched cell, and the
   compositor of `top-enhance` at scales 1 to 4?
2. The build cost. The release binary is built with fat LTO and one codegen
   unit. What does one more instantiation of the generic scheduler for the
   Mega Drive composition add to wall time, peak memory and scheduler symbol
   count?

## Why it matters

Cartridge games are the main use of a tile and sprite pack. If the frame
cost does not leave room for 60 fields per second on the project's reference
hosts, or the build cost passes the limit in `CONTRIBUTING.md` ("Release-build
and scheduler-instantiation budget"), the first target becomes Mega CD only,
where the instantiation already exists, and the plan of ADR-0043 §10 changes.

## What the references say

- ADR-0005 §7.3 expected a pack user to pay for `Inspect`, and gate L asks
  for the cost "per composition against 1x play". `Tapped` was added later
  and is lighter by design: `Play` tables and step count, no bus record,
  probe or stop. No measurement of it is recorded in the repository.
  Confidence: design intent, unmeasured.
- The Mega CD scaling option runs under `Tapped` in shipping builds. Its cost
  includes work a pack does not do (following Word RAM cells through DMA) and
  omits work a pack does (hashing every fetched cell), so its numbers do not
  transfer.

## How it could be settled

1. Instruction counts and frame time of the authored pack test cartridge
   (ADR-0043 §9) under `Play`, under `Tapped` with an empty pack, and under
   `Tapped` with a pack that replaces every cell, at scales 1, 2 and 4.
2. `/usr/bin/time -v` wall time and peak memory, and scheduler symbol counts,
   of the release build before and after the instantiation is added, as
   `CONTRIBUTING.md` requires.

Both are part of step G2 of ADR-0043.

## Current implementation choice

None: no graphics pack code exists. ADR-0043 §7.2 requires one presentation
observer type shared by packs and by the Mega CD scaling, so that the Mega
Drive composition gains exactly one instantiation and the Mega CD composition
none. If either number is over budget, G2 stops and the architecture guardian
chooses between the cost and a Mega CD only first target.
