---
system: ngcd
component: "Media protection evidence"
question: "Which original anomalies survive raw and cooked CUE/CHD, and can media identity keep what Protection On needs?"
impact: high
impact_note: "Protection On correctness"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0726 — media protection evidence

- **Question** — Which original anomalies survive representative raw and cooked CUE/CHD provenance, and can current media identity preserve every evidence difference needed by Protection On?
- **Why it matters** — Silently regenerating checked data can change boot or in-game outcomes.
- **What the references say** — Current `crates/top-content/src/disc/chd.rs:591-695` at `c08cb917` reconstructs cooked sectors and substitutes bad P/Q. `ref: mame@7713cf7:src/lib/util/chdcodec.cpp:364-377,437-449` preserves inputs while regenerating verified ECC (single-source (MAME) for codec path). No private pressing was checked.
- **How it could be settled** — Round-trip synthetic malformed main sectors and valid/invalid Q, then compare hash-identified original and cooked captures. Record parser evidence and guest-visible results separately.
- **Current implementation choice** — Retain provenance for raw and derived bytes. Keep invalid Q available in an NGCD evidence view when supplied, and surface insufficient evidence only at a relevant protection probe.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
