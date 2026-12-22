---
system: ngcd
component: "Seek latency"
question: "What determines the physical seek-to-first-sector time (distance, mode, rotation, spindle)?"
impact: medium
impact_note: "small-file load times"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0724 — mechanical latency model

- **Question** — What distances, mode changes, rotational phase and spindle/TOC transitions determine the physical seek-to-first-sector time?
- **Why it matters** — Many small-file loads are governed by requests and seek gaps, even on a faster mechanism.
- **What the references say** — `ref: geolith@b165a0d:src/geo_cd.c:492-545,1759-1815` uses immediate positioning plus scheduler phase (single-source (Geolith)). `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:199-243` ignores explicit seek position (single-source (NeoCD)). [Loading time](https://wiki.neogeodev.org/index.php?title=Loading_time&oldid=4396) gives qualitative overhead and rough limits (single-source (NeoGeoDev)).
- **How it could be settled** — Time exact command acceptance, first response and first decoded LBA at a matrix of starting/target positions, repeated with warm/cold spindle and 1×/2× media modes.
- **Current implementation choice** — Use the immediate Geolith model and next due data event. Keep seek latency separate from the data multiplier.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
