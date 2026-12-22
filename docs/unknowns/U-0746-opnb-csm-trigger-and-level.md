---
system: ngcd
component: "OPNB CSM trigger"
question: "Which synchronized Timer A load edges pulse CSM on YM2610, how long is a pulse, and when does it capture or inject TL with manual key already high?"
impact: low
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0746 — OPNB CSM trigger edges and level latch

- **Question** — Which synchronized Timer A load edges pulse CSM on YM2610, how long is a pulse, and when does it capture or inject TL with manual key already high?
- **Why it matters** — The difference is audible in Timer A synthesis, especially at the minimum period or when editing TL during a note.
- **What the references say** — Geolith's ymfm triggers only on expiry and consumes the extra key at its next channel preparation. The legacy neocd_libretro FM path tests mode bit 7 alone. The die-derived OPNB model decodes mode 10, combines the manual and CSM keys, triggers on initial load as well as overflow, and has an explicit CSM TL path. These exact timing claims are single-source per model. `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:158-167`, `ref: Geolith@b165a0d:src/ymfm/ymfm_fm.inc:406-416,1241-1259`, `ref: neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:3247-3270`, `ref: YM2608-LLE@7a2aca7:fmopna_impl.c:959-987,1523-1531,1636-1663`.
- **How it could be settled** — Capture FM serial output while stepping one operator on the special channel. Compare initial load and expiry, modes 10 and 11, sustained maximum-rate overflow and manual-key/TL changes at each relevant edge. Compare to the die-derived trace.
- **Current implementation choice** — Geolith mode decode and overflow trigger. In the baseline use a one-FM-update automatic request ORed with manual key, without importing OPN2's slot-level TL injection.
