---
system: zeebo
component: "Application processor"
question: "Does the Zeebo's system software enable unaligned word and halfword data accesses (CP15 c1 bit U)?"
impact: medium
impact_note: "changes how misaligned LDR, STR, LDRH, STRH and LDRSH behave"
filed_from: "[ADR-0072](../../adr/0072-top-arm-levels-coprocessors-exits.md) §2.4"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5404 — Application processor: unaligned access setting

- **Question** — Does the Zeebo's system software enable unaligned word and halfword data accesses (`CP15 c1` bit `U`)?
- **Why it matters** — With `U = 0`, misaligned word and halfword loads rotate the aligned value and misaligned stores ignore the low address bits (legacy ARMv4/v5 behaviour). With `U = 1`, `ARMv6` performs unaligned single-register word and halfword transfers without rotation.
- **What the references say** — The hardware research note ([docs/research/zeebo/README.md](../research/zeebo/README.md)) records that the processor is ARM11 at 528 MHz running Qualcomm BREW, and cites no developer-guide specification for the `CP15 c1` control register bits set before an applet runs.
- **How it could be settled** — Run a probe applet on a development-enabled console that performs a misaligned `LDR` from a known 8-byte buffer and observes whether the result is rotated or unaligned.
- **Current implementation choice** — `ArmCore<V6>` exposes `with_unaligned` / `set_unaligned` / `unaligned` defaulting to `false` (legacy `U = 0`, matching the hardware reset state of `CP15 c1`).
