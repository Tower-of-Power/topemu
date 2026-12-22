---
system: nes
component: "Ricoh indexed stores"
question: "Which high-byte and data masks survive DMA on each revision?"
impact: medium
impact_note: may change mapper writes and diagnostics
---
# U-1402 — Ricoh store corruption and an interrupted dummy read

**Question** — Which Ricoh revisions exhibit each SHA/TAS high-byte
corruption pattern, and which address and data masks survive a DMA hold
of the indexed dummy in SHA, TAS, SHX and SHY?

**Why it matters** — A single altered write can select a different mapper
register. A fixed mask can match every unstalled vector and still fail
AccuracyCoin during DMA.

**What the references say** — [CPU spec §8](../../crates/top-6502/src/lib.rs),
references 8, 13, 14 and 18. The nes6502 set agrees with Mesen2 in the absence
of holds (high for the generated cases). Mesen2 drops the data mask on a
held dummy while retaining address corruption. The NMOS netlist gives
the same result for the §8 probes (medium for Ricoh). AccuracyCoin distinguishes
several high-byte outcomes, including
an X-only mask for SHA/TAS, and tests loss of data masking. Its test
expectations are not a run log from an identified chip.

**How it could be settled** — Record CPU revision, ROM SHA-1, diagnostic
subresults and bus traces. Separate A from X with complementary bit patterns.
Sweep page carry and DMA placement across operand, dummy and following write.
Compare the write byte and address independently, plus S after TAS.
Board-side M2 timing, DMA alignment and controller clocks belong to M-NES.

**Current implementation choice** — Use the nes6502 rule without DMA.
If the dummy was held, drive unmasked data at the same address. Any
Ricoh hold here is DMA. No generic slow-cycle heuristic or SST waiver.
