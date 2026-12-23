---
system: ngage
component: "ARM920T time model"
question: "What are the cache-miss penalty and the execute-in-place speed of flash on this phone, so that the cycle budget per 64 Hz tick matches the hardware?"
impact: high
impact_note: "the speed of every title that does not pace itself by the tick"
filed_from: "[N-Gage research](../research/ngage/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5303 — ARM920T time model

- **Question** — What are the cache-miss penalty and the execute-in-place speed of flash on this phone, so that the cycle budget per 64 Hz tick matches the hardware?
- **Why it matters** — The speed of every title that does not pace itself by the tick.
- **What the references say** — Instruction cycle counts and the cache geometry are in the ARM manuals. The memory and bus timing of the phone is not public.
- **How it could be settled** — Run a set of timing programs on a real phone (loop counts per tick with code and data footprints inside and outside the caches) and fit the penalties.
- **Current implementation choice** — Not implemented. The plan starts with a flat cost per instruction class and a calibration table, and labels the machine as calibrated, not cycle exact.
