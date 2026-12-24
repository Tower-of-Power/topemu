---
system: pippin
component: "8530 serial controller"
question: "How many clocks pass between an access to the 8530 and its effect, and what happens to a pending interrupt when its enable bit is cleared and set again?"
impact: low
impact_note: "a driver that polls right after a write can see a bit change too early"
filed_from: "[8530 serial controller](../../crates/top-scc8530/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5030 — 8530: behaviour in the clocks around an access

- **Question** — (a) How long after a write does a character move from the transmit buffer to an idle transmitter? (b) Is an external or transmit interrupt that was pending before its enable bit was cleared pending again when the bit is set? (c) For how many clocks does the zero count bit read as one, and how many clocks does the baud rate generator lose when it is enabled?
- **Why it matters** — Serial drivers poll the buffer bit after a write and change the enable bits in their interrupt routine.
- **What the references say** — Zilog, *Serial Communication Controllers User's Manual* (1992): a pending bit "will never be set" without its enable bit, an access needs a recovery time of four to six clocks, the generator reaches zero and needs one more clock to load, and an enable is "not reflected by the output of the BRG for two counts" (official). The manual does not answer (a) and (b).
- **How it could be settled** — A test program on a machine with the chip, or published measurements.
- **Current implementation choice** — `crates/top-scc8530`: (a) at once; (b) an external condition shows again while its latch is closed, a transmit interrupt does not; (c) one clock, and no loss.
