---
system: a2600, nes
component: "NMOS reset bus"
question: "Which pre-entry RES reads reach external devices?"
impact: medium
impact_note: may affect bank selection before the vector fetch
---
# U-1404 — NMOS bus visibility before reset entry

**Question** — Which reads during asserted RES and the delay from release
to the first SYNC-qualified reset fetch reach peripherals on each board?
How does the assertion phase change that sequence?

**Why it matters** — An early read can change a bank before the reset
vector fetch. Treating every RES clock as a normal CPU transfer can also
duplicate an effect from a cycle already granted.

**What the references say** — [CPU spec §§2, 5 and 9](../../crates/top-6502/src/lib.rs),
references 7, 9, 10, 17 and 18. Visual6502 and MAME support the seven
entry reads (high). Stella loads the vector directly. In the pinned
perfect6502 SHX witness, asserting RES during φ1 of the write and releasing
it five clocks later allowed the write and showed reads while RES was low.
After release, two reads with SYNC low preceded the SYNC-high start of
the seven reads. This is one model trace (high for that input), with no
evidence that every board decodes all those strobes (unknown).

**How it could be settled** — Sweep RES assertion and release across
instruction fetch, both RMW writes and stack pushes. Capture address,
phase 2, R/W, RES, SYNC where bonded, and device selects. Use a bank
latch or read counter to separate driven addresses from decoded accesses.

**Current implementation choice** — Respect prior irrevocable grants under
ADR-0013. An occupied cycle applies its bus effect once and keeps its
register updates at completion. After reset acceptance, the board advances
time through assertion and any board-defined release delay. The next
transfer is the reset F!, which starts the seven entry reads. The board
defines the release delay and any peripheral strobes before that fetch.
