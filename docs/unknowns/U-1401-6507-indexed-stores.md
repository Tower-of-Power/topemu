---
system: a2600
component: 6507 indexed stores
question: "Do 6507 revisions match the NMOS netlist on page carry and held dummy reads?"
impact: medium
impact_note: "may redirect an I/O or bank write"
---
# U-1401 — 6507 indexed stores on page carry

**Question** — Do physical 6507 revisions reproduce the NMOS netlist's
address and data on SHA, TAS, SHX and SHY, including a held dummy read?

**Why it matters** — A redirected write can strobe a different TIA register,
RIOT location or bank selector. Flat RAM tests alone hide the board effect.

**What the references say** — [CPU spec §§8 and 11](../../crates/top-6502/src/lib.rs),
references 3, 8–11, 16, 18 and 20. The reduced package shares the NMOS
execution logic (consensus high). Stella and Gopher2600 retain the indexed
address and derive the mask from the adjusted page. MAME and both generated
sets use the original page plus one and corrupt the high address on carry.

The pinned perfect6502 model (die-derived, high for that netlist) agrees
with the generated sets on the unstalled witness. With X=$0F and Y=1,
SHX $12FF,Y reads $1200 and writes $03 to $0300. Holding that dummy for
one, two or seven clocks moves subsequent reads to $0300 and changes the
write data to $0F. A two-clock hold on the high operand leaves the normal
write intact. SST has no RDY transitions. Extrapolation to individual
packages remains medium confidence.

**How it could be settled** — On a fixture with external RAM and a bus
analyser, vary index just below and at carry, with distinct A and X.
Start with the SHX case above. Capture A0–A12, data, R/W, RDY and phase 2
through release and write. Repeat on a full-pin part and compare with
the netlist before projecting to 13 bits.

**Current implementation choice** — Follow the shared NMOS rule and
held-dummy behaviour in §8. Apply the package mask last. No 6507 waiver
or alternate expected RAM image.
