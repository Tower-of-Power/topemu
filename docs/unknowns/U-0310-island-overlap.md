---
system: 32x
component: "Island scheduling"
question: "How much independent execution is available between joins?"
impact: high
impact_note: determines whether two threads can reach real time
---
# U-0310 — How much independent execution does the 32X boundary permit?

## Question

How often do MD and 32X require a rendezvous, and how much of their execution overlaps on the reference host and low-end hosts?

## Why it matters

Even with balanced total CPU costs, short grants, COMM polling or a busy FIFO can leave too little independent work to amortize a worker join.

## What the references say

The [32X system spec](../../crates/top-core/src/x32/mod.rs) defines the COMM, DREQ and PWM interfaces (`official`). It supplies no title-level access frequencies. The speed review §4 estimates an instruction mix and island costs. Composed-machine interaction rates, effective overlap and critical-path join cost remain `unknown`.

## How it could be settled

Replay identical hash-identified boot, rendering, polling and streaming movies. Count crossings by resource, joins, grant lengths and serial fallbacks per emulated second. On the same build measure each island's work and end-to-end one/two-thread wall times, reporting host, settings and frame digest equality.

## Current implementation choice

None yet. [ADR-0010](../adr/0010-island-threads.md) proposes a worker for qualified 32X Play with the serial scheduler as its oracle.

## Measurements required for r2

Before acceptance, measure the full join on the reference host at 1.84 M logical joins per emulated second under both arrival orders (stacked report, `docs/research/join-cost-prototype.md`). Budget about 22 ns for best-case real time and 490–540 ns for break-even. Measure host time per retired instruction with both cores busy, M under the 32X resource table, and external-cycle cost in the SH-2 pair loop (50 ns assumed versus 90 ns placeholder). Include the actual instruction mix, occupancy, grant and serial-fallback distributions, delay-injected counter equality and ADR-0002 §7 stream equivalence. Also measure incremental CD cost C under the combined table (U-0312) and the distribution of proven multi-cycle cartridge grants (U-0311). R-ADR10 §§2–3, 6
