---
system: saturn
component: "SCSP mixer"
question: "How does the SCSP round the 3 dB steps of pan and master volume, and where does it clip?"
impact: low
impact_note: "loudness and the lowest bits of every sound"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4845 — Rounding of the SCSP mixer

- **Question** — Which factor does an odd step of 3 dB have, how many bits does the sum of the slots keep, what is the level of each MVOL value, and is the sum clipped before or after the master volume?
- **Why it matters** — A pan of one step differs by half a decibel between three quarters and the square root of one half. A clip before the master volume sounds different at low volumes.
- **What the references say** — The SCSP manual (ST-077-R2, pp. 84-87) prints the send levels in steps of 6 dB and the pan in steps of 3 dB. It says that lowering MVOL does not remove the noise of an output that overflowed, which speaks for a clip before the master volume. It prints no levels for MVOL (official for the levels, unknown for the rest). The reference emulator takes three quarters for an odd step and for an even MVOL value, rounds each slot down to 16 bits and clips after the master volume.
- **How it could be settled** — A console recording of one slot at full level for each pan and MVOL value, and one of two slots that overflow at a low MVOL.
- **Current implementation choice** — The rules of the reference emulator (`crates/top-scsp/src/mix.rs`).
