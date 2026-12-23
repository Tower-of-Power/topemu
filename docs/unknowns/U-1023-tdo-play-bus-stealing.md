---
system: tdo
component: "Play execution profile / MADAM bus arbitration"
question: "How much ARM60 time do CEL and audio DMA beats take on hardware, and what lump charge gives Play the same frame rate?"
impact: medium
impact_note: "Play charges ARM60 nothing for DMA beats. A guest whose frame rate is limited by CPU work can run faster than on hardware."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1023 — Bus time that DMA takes from ARM60 in the Play profile

- **System** — `tdo`
- **Impact** — frame pacing of CPU-bound guests under Play. Exact is not affected.
- **Contract** — ADR-0026, "Opt-in Play execution profile", "Bus stealing"; `crates/top-core/src/tdo/machine/play.rs` rule 4

## Question

How much ARM60 time do CEL and audio DMA beats take on hardware while both sides want the bus, and which lump charge per CEL list and per audio burst reproduces it in the Play profile?

## Why it matters

Under Exact a granted DMA beat stretches the ARM60 cycle that waits for it. Under Play, ARM60 runs a whole turn before the DMA beats of that turn are placed, so nothing stretches. CPU work that overlaps a CEL list ends sooner than under Exact.

## What the references say

- The reference emulator charges ARM60 nothing for CEL or audio DMA (ADR-0026, reference R1).
- Exact models one grant at a time from the documented slot lengths. Its total has not been compared with a hardware trace. Confidence: medium.

## How it could be settled

1. Compare the number of frame-buffer swaps over 600 fields between Exact and Play in a CPU-bound scene with heavy CEL use. ADR-0026 allows a difference of 2%.
2. On hardware, time a fixed ARM60 loop in DRAM with and without a CEL list of known size running.

## Current implementation choice

No charge. If the comparison in step 1 differs by more than 2%, ADR-0026 requires a lump charge per CEL list and per audio burst, spread over the busy window.
