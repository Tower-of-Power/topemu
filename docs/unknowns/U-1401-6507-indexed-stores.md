# U-1401 — 6507 indexed stores on page carry

**Question** — On a 6507, which high address bits and data survive a carry
in SHA, TAS, SHX and SHY? Does a held dummy read change the outcome on MOS?

**Why it matters** — A redirected write can strobe a different TIA register,
RIOT location or bank selector. Flat RAM tests alone hide the board effect.

**What the references say** — [CPU spec §§8 and 11](../../crates/top-6502/src/lib.rs),
references 8–11 and 18. Stella and Gopher2600 retain the indexed address
and derive the mask from the adjusted page. MAME and both generated sets
use the original page plus one and corrupt the high address on carry.
Confidence is high for the software disagreement, medium for extrapolation
to a particular package. No RDY transitions occur in these vectors.

**How it could be settled** — On a fixture with external RAM and a bus
analyser, vary index just below and at carry, with distinct A and X.
Start with SHX $12FF,Y, X=$0F, Y=1. Capture A0–A12, data, R/W, RDY and
phase 2 on both transfers. Move a hold across the dummy. Repeat on a
full-pin part and compare with the netlist before projecting to 13 bits.

**Current implementation choice** — Use single-source (Stella) for 6507
and the generated pair for plain NMOS. Keep each formula across MOS holds.
The five 6507 exception selectors cover only changed final writes and their
RAM consequences. A future die-derived contradiction needs a recorded
correction with the three milestones' agreement.
