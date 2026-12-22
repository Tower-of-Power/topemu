---
system: a2600, nes
component: "NMOS RDY"
question: "Which strobes and pending edges survive a held read?"
impact: medium
impact_note: affects bank selection and interrupt timing
---
# U-1403 — Held NMOS reads, peripheral strobes and pending edges

**Question** — During an extended read, which VCS devices observe repeated
strobes? On full-pin NMOS, what happens to short IRQ levels and NMI edges
that overlap a held poll or its release?

**Why it matters** — Extra reads can switch banks. Repeating or losing an
interrupt decision moves handler entry by an instruction.

**What the references say** — [CPU spec §§9–10](../../crates/top-6502/src/lib.rs),
references 1, 7 and 9–13. MOS specifies read holds and continued writes
(official). Stella waits before a read, Gopher2600 checks instruction entry,
and MAME adjusts the CPU budget at WSYNC. NESdev documents observable
Ricoh repeats during DMA. These are different board models and do not
settle the VCS strobe count or all interrupt alignments (medium).

**How it could be settled** — Drive RDY from a clocked fixture. Count
read strobes and address transitions on a side-effect counter during holds
of one to seven clocks. Compare WSYNC followed by a hotspot fetch on a VCS.
On a full-pin part pulse IRQ and NMI separately before, during and after a
held branch poll. Log SYNC, stack writes, vector addresses and the first
handler fetch. Compare with Visual6502.

**Current implementation choice** — Keep one pending CPU read and accept
only release data. Use single-source (Stella) for VCS with no extra device
callbacks. Let the board expose physical repeats where appropriate. Retain
latched NMI and prior decisions, use live IRQ at resumed polls and take no
interrupt while held. The 6507 has neither interrupt input.
