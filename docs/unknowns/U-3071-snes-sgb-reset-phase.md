<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3071 — ICD2 reset retention and divider phase

- **System** — Super NES / Super Famicom Super Game Boy and Super Game Boy 2.
- **Impact** — medium — first-frame readiness and timing around resets or live speed changes.
- **Source keys and contract** — [X9-SNES-SGB](../../crates/top-core/src/snes/chips/sgb.rs), quirks 3–4, references 1–3, 5 and 10.

## Question

Which ICD2 registers, row bytes and controller latches survive GB-only reset and console reset? What is the oscillator output phase across a $6003 write, including a write during the prescaler period and release of GB reset?

## Evidence and settlement

Mesen2 and ares agree on the divider values and start the GB on run-bit assertion. They initialize the bridge's row buffer differently and reset different state on GB release. Existing emulators establish no silicon-level phase for a live divider transition. Monitor the ICD2-to-GB clock and reset pins while a synthetic SNES program strobes divider and run-bit transitions. Prime the pad, packet and video ports with known patterns and inspect them on both resets.

## Current implementation choice

Use the #951 exact phase accumulator and active reset behavior. The composition spec defines deterministic cold values, console reset and GB-only retention pending capture.
