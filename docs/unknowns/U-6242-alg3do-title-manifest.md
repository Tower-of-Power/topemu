---
system: arcade
component: "ALG 3DO title manifest and CD-ROM drive"
question: "Which ALG titles shipped as native 3DO arcade cabinets or conversion kits (with verified CHD hashes), and does the heavy-duty spindle drive alter CR-560B timing?"
impact: high
impact_note: "determines RomSetDef catalogue and optical drive timing"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6242 — ALG 3DO arcade title manifest, CHD hashes, and heavy-duty CD-ROM timing

## Question

Which American Laser Games titles officially shipped on 3DO arcade cabinets or as 3DO arcade conversion kits (versus Amiga 500 + LaserDisc originals ported only to consumer 3DO)? Specifically: what are the verified CHD v5 header SHA-1s and TOCs for *Shootout at Old Tucson* (`sht3do`) and *Orbatak* (`orbatak`), do arcade 3DO discs exist for *Mad Dog McCree*, *Mad Dog II*, *Crime Patrol*, *Drug Wars*, *The Last Bounty Hunter*, *Space Pirates*, or *Who Shot Johnny Rock?*, and does the cabinet's heavy-duty replacement spindle motor change CR-560B seek/spin-up/read timing?

## Why it matters

`top-arcade` requires verified SHA-1 digests and accurate `RomSetDef` declarations without conflating retail console ports with arcade cabinet software. Drive seek timing affects FMV branch responsiveness and audio/video sync.

## What the references say

- **MAME `src/mame/misc/3do.cpp`** (`single-source (MAME)`, live web references) — confirms `sht3do` (*Shootout at Old Tucson*) and `orbatak` (*Orbatak*) as `alg3do` targets; earlier ALG titles live in MAME's Amiga+LaserDisc `alg.cpp` driver.
- **Dragon's Lair Project** (`single-source`, secondary) — notes Panasonic replaced the consumer CD-ROM spindle motor with a heavy-duty commercial unit for continuous arcade operation, without publishing seek-time measurements.
- **TopEmu retail 3DO baseline** (`crates/top-machine-tdo/src/gameplay_tests.rs:330-369`) — includes a hash-pinned retail *Mad Dog McCree* lightgun gate (`TOP_3DO_MADDOG_DISC`), which is a consumer 3DO disc, not a verified arcade cabinet dump.

## How it could be settled

Audit the pinned MAME `3do.cpp` software/set definitions and Redump/arcade preservation catalogs for verified disc hashes (metadata only, never media), and benchmark seek/spin-up latency on a surviving ALG 3DO arcade drive mechanism.

## Current implementation choice

No `romset/alg3do.rs` declarations committed yet. Plan starts with `sht3do` and `orbatak` once hashes are verified against a pinned revision, reusing `MeiDrive` stock CR-560B timing.
