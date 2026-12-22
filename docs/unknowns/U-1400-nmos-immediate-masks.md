---
system: a2600, nes
component: "NMOS ANE/LXA"
question: "Which masks vary with silicon revision and bus history?"
impact: low
impact_note: affects unofficial immediate results and flags
---
# U-1400 — ANE and LXA immediate masks

**Question** — Which masks describe $8B and $AB on specific 6507, NMOS 6502
and Ricoh revisions? Does a held operand or preceding bus value change them?

**Why it matters** — Even one affected bit can change NZ and the next branch
in unofficial-opcode diagnostics and software using these loads.

**What the references say** — See [the CPU spec §8](../../crates/top-6502/src/lib.rs)
and its pinned references 8–11, 13 and 14. Both generated sets independently
constrain the constant in each expression to $EE (high for those files).
Stella agrees. Gopher2600 uses zero for LXA, Mesen2 effectively uses $FF
for LXA, and MAME effectively selects zero and $FF respectively. AccuracyCoin
isolates invariant cases and displays masks (single-source test expectation,
medium). These observations do not establish silicon invariance.

**How it could be settled** — Run a synthetic fixture on identified parts.
Clear A, set X and the immediate to all ones, record A, X and stacked P.
Sweep one-hot inputs and preceding bus values, then vary RDY on the operand.
Compare repeated cold starts and a matching Visual6502 trace.

**Current implementation choice** — Specify $EE separately for each operation
and profile, independent of RDY. Compare every vector without a waiver.
