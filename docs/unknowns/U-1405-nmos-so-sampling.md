---
system: "full-pin 6502"
component: "NMOS SO"
question: "When does a falling SO edge set V, and which update wins if the instruction also writes V?"
impact: low
impact_note: "affects overflow-dependent branches on boards that drive SO"
---
# U-1405 — Full-pin NMOS SO sampling and collisions with V updates

**Question** — At what phase does the full-pin NMOS 6502 latch a falling
SO edge, including during an RDY hold? Which result reaches V if the edge
coincides with an instruction that changes V?

**Why it matters** — A board can use SO to signal an external event. The
latch timing and collision priority can change the next BVC or BVS
decision.

**What the references say** — The MOS pin function specifies that a
falling SO edge sets V (official). The [CPU spec §§2 and 9](../../crates/top-6502/src/lib.rs)
leaves the exact sampling and collision timing unspecified. Current board
profiles supply no driven SO input.

**How it could be settled** — Pulse SO at successive offsets around the
input clock on a full-pin NMOS part. Repeat during an RDY hold and on the
final cycles of CLV, BIT, PLP and ADC. Read back P and record branch
outcomes to locate the sample window and determine collision priority.

**Current implementation choice** — Detect a falling edge at each cycle
completion sample or hold sample and set V before that cycle's instruction
update. When both write V on the same cycle, the instruction wins.
