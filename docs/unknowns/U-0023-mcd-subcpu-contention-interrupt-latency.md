---
system: mcd
component: "Sub-CPU contention / IRQ latency"
question: "How many cycles does the sub-CPU lose under Word-RAM/PRG-RAM contention, and what is the main-to-sub and sub-to-main interrupt latency?"
impact: high
impact_note: "streaming and FMV budgets depend on it"
---
# U-0023 — Sub-CPU cycle stealing and main/sub interrupt latency on Mega CD

- System: `mcd`
- Component: Sub-CPU contention / IRQ latency
- Impact: **high** — streaming and FMV budgets depend on it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How many cycles does the sub-CPU lose under Word-RAM/PRG-RAM contention, and what is the main-to-sub and sub-to-main interrupt latency?

## Why it matters

CD streaming, FMV and Mode 1 data paths budget sub-CPU cycles precisely. mcd-verificator covers functions, not contention stealing or interrupt latency, so emulators can pass all 18 tests and still mis-time streaming homebrew.

## What the references say

- **docs/research/test-rom-census.md, §6 gap 3 and §2.5** — no public suites for contention cycle-stealing or interrupt latency; mcd-verificator is 18 functional tests, hardware-derived (`hw-measured` provenance, Krikzz).
- **docs/research/known-bugs.md, rows CD-038/CD-022/CD-024 class** — sub-CPU timing hangs cleared only by overclock (mechanism unknown), PRG-RAM bus fixes, reset handling (`single-source`).
- **M1e strict trace** (report) — The first strict stop on all three regional BIOSes is this entry's `InterruptLatency`, on the BIOS's `bset` of SBRQ while the Sub is still held in reset (field 4–5). G (`mem68k.c:710–752`) and B (`segacd.c:1089,1394–1410`) apply that write at its effect, with no latency. G forces the status to `$02` whenever SRES is written 0 (comment: "verified on real hardware"). B grants Main access whenever reset is asserted.

## How it could be settled

Self-measuring ROM (E1.7): sub-CPU busy-loops with calibrated iteration counts while the main CPU hammers Word/PRG RAM at swept rates; interrupt round-trip timestamps via gate-array registers; stolen-cycle tables stored in backup RAM. Run in both disc-boot and Mode 1 (cartridge) configurations.

## Current implementation choice

Strict mode follows [`crates/top-core/src/mcd/gate.rs` §4.2](../../crates/top-core/src/mcd/gate.rs) (2026-12-10). Control writes are compared on effective state, with power-on SBRQ = 1. Writes that leave the Sub held, or release it, apply at their effect (G/B `consensus`). The stop remains only where a write asks a **running** Sub for its bus or asserts reset on it, and where a Main INT2 request coincides with a level-2 IACK (U-0124). Non-strict profiles apply every control write at its effect. Contention cycle-stealing is unmodelled beyond the Word RAM/refresh profile. No hack is registered.

## Open spec-review point: reset after a bus request

The §4.2 effective-latch rule is kept as written. Once Main has written
SBRQ = 1 during a Sub cycle, Strict does not stop again when Main asserts
SRES before the bus grant: the second write compares held → held even
though the in-flight Sub cycle has not yet finished. This is a local
implementation observation (`gate.rs::control_edge`), not a hardware
measurement. The initial request from running still has its ordinary
U-0023 stop. Whether the subsequent reset needs its own U-0023/U-0123
boundary, based on the outstanding cycle rather than the effective
latches, remains **unknown** for spec review; no behavior is adopted here.
