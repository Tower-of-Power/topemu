---
system: 32x
component: "SH-2 pipeline / instruction fetch"
question: "Overrun fetches of an illegal-instruction exception"
impact: low
impact_note: "Only code that executes undefined opcodes or slot-illegal instructions is affected: one extra instruction fetch, which can fill a cache line and costs its time"
---
# U-0186 — Overrun fetches of an illegal-instruction exception

- System: `32x`
- Component: SH-2 pipeline / instruction fetch
- Impact: **low**. Only code that executes undefined opcodes or slot-illegal instructions is affected: one extra instruction fetch, which can fill a cache line and costs its time
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When an illegal or slot-illegal instruction is received at ID, does the exception sequence fetch only the next instruction (the IF in the ID slot), or also the instruction after that (an IF in the first EX slot)? Fig. 7.97 says this "depends on the instruction that was to be executed", but not how.

## Why it matters

When the third instruction lies in a line that is not cached, the extra fetch fills that line before the stack writes start. It is visible as a line fill on the bus, as the delay it adds, and as a changed cache tag. The round-2 ADR-0004 §6.3 lockstep found 20 of 5,000 default programs divided by this alone (`docs/research/sh2-lockstep-report.md`, FX-16a): the fold fetches the third instruction and the stage reference does not.

## What the references say

- **Hitachi SH-1/SH-2 programming manual, fig. 7.97 and its text.** The figure draws "Next instruction IF" in the illegal instruction's ID slot and "(Third instruction IF)" in parentheses in the first EX slot. The text says an overrun fetch occurs, and that whether there is an IF only in the next instruction or in the one after that as well depends on the instruction that was to be executed (`official`, conditional).
- **Same manual, fig. 7.93 (TRAPA)** draws both IFs without parentheses, and figs. 7.95 and 7.96 (interrupt, address error) draw only the next (`official`).
- **Mednafen SH7095** (beetle-saturn-libretro `7126d65`, `mednafen/ss/sh7095_ops.inc`). `ILLEGAL` and `SLOT_ILLEGAL` are `BEGIN_OP_DLYIDIF` ops, which issue no further fetch. At that point PC is the instruction plus 4, so only the next word has been fetched (`single-source`).
- **srg320 SH** (`e5edb8a`, `core/SH_core.sv`). The exception sequence is multi-state, and `IFID_STALL` masks every fetch while it holds ID, so only the already-latched next word is fetched (`single-source`).

## How it could be settled

The fetch-overrun ROM of S-SH2's test plan. Place an undefined opcode at 16k+12 (≡ 0 mod 4) and at 16k+14, purge the cache, take the exception, and read the address array for line 16k+16 in the handler. Repeat for slot-illegal under BRA and under BT/S, and for several undefined encodings. A valid line means the third IF ran. FRT timing against a copy where that line already hits shows whether the CPU waited for the fill.

## Current implementation choice

S-SH2 "Lockstep rulings, round 2" sets the default for both models: only the next instruction's IF. The fetch of the third instruction is the selectable alternative. The stage reference implements the default. No hack is registered.
