---
system: ngcd
component: "Disc recognition"
question: "Which disc signal drives report 7, what do the extra protection command bytes request, and what is the failure code?"
impact: high
impact_note: "Protection On"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0723 — disc recognition queries

- **Question** — Which disc signal drives report 7 and what do the extra protection command bytes request? What is the correct failure code when the signal is missing?
- **Why it matters** — Protection On needs a hardware-derived recognition response. Compatibility overrides can allow boot or mask a title-specific distinction.
- **What the references say** — `ref: geolith@b165a0d:src/geo_cd.c:474-480,617-625` returns fixed recognition and status-only extra replies (single-source (Geolith)). `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2857-2875` uses an extra title-specific value (single-source (FBNeo)). `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:171-179,309-322` reports candidate codes without a native derivation (single-source (NeoCD)).
- **How it could be settled** — Trace CDZ serial responses on originals, authored homebrew and CD-R reproductions with the same layout. Capture lead-in Q, sector reads and firmware state transitions.
- **Current implementation choice** — Use Geolith fixed recognition only under Off compatibility. On retains available evidence and returns provisional zero payload and an evidence diagnostic when a supported result is unavailable.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
