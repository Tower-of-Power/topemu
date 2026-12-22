---
system: md
component: "MD bus arbiter"
question: "What are the exact Z80-to-68K bank-access wait states, DRAM refresh-cycle stealing, and their interplay with VDP DMA, for each arbiter (315-5308 / ..."
impact: high
impact_note: "all 68K/Z80/VDP timing derives from it"
---
# U-0005 — Exact bus-arbiter waits: Z80 bank access, refresh stealing, VDP DMA interplay

- System: `md`
- Component: MD bus arbiter
- Impact: **high** — all 68K/Z80/VDP timing derives from it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the exact Z80-to-68K bank-access wait states, DRAM refresh-cycle stealing, and their interplay with VDP DMA, for each arbiter (315-5308 / 315-5364 / 315-5402 / 315-5433 / integrated)?

## Why it matters

Every tight 68K loop, Z80 sound driver and DMA transfer on the Mega Drive is timed against this arbiter. Refresh delays are currently approximated even in the best cores (BlastEm Trac #24/#25; Genesis Plus GX reference 407).

## What the references say

- **docs/research/docs-census.md, §12** — only SpritesMind t=1661, t=2470, t=2943 (`single-source`) and SEGAChips arbiter traces; status `partial`.
- **docs/research/emulator-census.md, §2.1 (BlastEm) and §3.2 item 9** — refresh-cycle delays and cross-CPU access timing are tracked as approximations (`single-source`).
- **docs/research/reviews/stack-review-fable.md, §2.4** — refresh exact pattern and cost called a spec item, likely with an unknowns entry; stack-review-astra.md likewise leaves slot/refresh collisions as an M1 spec dependency.
- **docs/research/test-rom-census.md, §6 gap 7** — nothing public tests the Z80-in-MD bus environment as a system (`unknown`).
- **crates/top-z80/src/lib.rs claim B-05 and §13.2, and docs/research/reviews/spec-z80-review-opus.md L7** (added 2026-11-29) — BUSREQ is modelled as granting at an M-cycle boundary. The hardware phase is unmeasured (`unknown`). BlastEm adds at least one Z80 clock before execution resumes after release (`z80_util.c:159-166` at `1935a96`, "at least a 1 Z80 cycle delay"). That delay is a divergence under this entry, not a new one. ADR-0002 §14 points the same sub-instruction phase here.
- **crates/top-z80/src/lib.rs claim B-06** — The Z80 side of a bank or `$7F` access stalls about 3 T-states (`consensus` as an average). The 68000 side is quoted as 56–68 master clocks, two single-source estimates. Per-phase truth stays here.

## How it could be settled

Self-measuring ROM (E1.7): 68K code times Z80 bank-window reads/writes, refresh-sensitive loops and DMA-overlapped accesses with the HV counter; results stored in save RAM, per arbiter/board. Interim oracle: Nuked-MD arbiter (`arbiter.c`, silicon-derived) for short traces, never as the final word.

## Current implementation choice

At `14a144aa`, `md/scheduler.rs::timing` adds +3 Z80 T per bridged
access, reserves the main bus for 56 MCLK plus any selected refresh wait,
and keeps the sound bus until the Z80 cycle ends. `earliest` rounds an
eligible grant to the requesting CPU clock. There is no separate retained
68000-BR claim while a Z80 request is posted. This is an inspection of our
implementation, not a hardware claim. The former “no emulation code” status
was stale.

Z80-spec interim for the one divergence that landed here (`crates/top-z80/src/lib.rs` §13.2): the grant is at an M-cycle boundary. BlastEm's extra Z80 clock on release is recorded, not adopted. The 68000 stall for a bank access is one documented value in the 56–68 master-clock range, not a measured per-phase cost.

## 2026-12-09 — selected baseline; remaining silicon questions

The [bus contract](../../crates/top-core/src/md/board.rs)
and PCM4 investigation now apply
owner policy reference 599: reference-emulator behavior selects an implementable
baseline. This entry does **not** block implementation.

| Question | Selected behavior / confidence | Evidence |
|---|---|---|
| Can ordinary future 68000 fetches repeatedly defeat the same pending Z80 request? | No; retain the request until its transfer is serviced. `consensus` on the ownership outcome. | GPGX@51348f6 `core/memz80.c:95–113,143–155`; BlastEm@1935a966 `genesis.c:1786–1798`; Exodus@07fe89d6 `MDBusArbiter.cpp:619–707`. Full citations are BR-G/BR-B/BR-X in the bus spec. Motorola MC68000UM §§5.2.1–5.2.3 independently supports current-cycle completion and external priority (`official`). |
| Does one POP or PCM loop keep bridge ownership across its separate byte reads? | No; each byte is a new transaction. `consensus` at transaction level. | GPGX/BlastEm per-byte handlers; Exodus asserts/releases BR for each operation and Z80 word reads invoke two operations: BR-X `Z80.cpp:1461–1468`. |
| What ordinary Z80 delay should implementation use? | Exactly +3 T per bank byte, inclusive of normal CPU arbitration; no additional search-for-idle delay. `single-source (BlastEm)` selected timing; GPGX agrees on +3 T, Exodus uses elapsed handoff instead. | BR-B `genesis.c:1790–1798,1828–1836`; BR-G `memz80.c:111–112`; BR-X `MDBusArbiter.cpp:648–707`. |
| What 68000 cost should implementation use? | Exactly +8 C / 56 MCLK per byte, accounted once. `single-source (BlastEm)`. | BR-B `genesis.c:1796–1798,1834–1836`. GPGX has no explicit ordinary-ROM CPU steal there; Exodus suspends by BG rather than a fixed cost. |
| What happens during external-source DMA? | Defer the access until the hold ends, preserve it, then apply one normal charge. `consensus` on delayed completion. | BR-G `memz80.c:97–108`, `vdp_ctrl.c:745–800`; BR-B `genesis.c:1075–1127,1790–1798`; BR-X `MDBusArbiter.cpp:626–645`. |

BlastEm is preferred for these numerical costs because it explicitly accounts
for both CPUs and the Z80 cost is corroborated by GPGX and Kabuto's measured
range. Exodus is useful for ownership ordering, but its inspected CPU
processes BR at instruction-step boundaries and does not model a fixed
turnaround; it is not the finer per-M-cycle timing reference for this
choice. This is a component-specific selection with divergences recorded,
not an assertion that any baseline equals every board's pins.

What remains unknown is **hardware confirmation/refinement**, not the
software contract: the exact per-ASIC BR synchronizer and release phases,
phase-dependent refresh interaction, and whether real adjacent accesses
need an additional turnaround cycle. BlastEm leaves the last idea as a TODO;
it is not implemented behavior to adopt. Keep the selected no-extra-cycle
profile until stronger evidence changes the spec.

Kabuto's [hardware notes](https://plutiedev.com/mirror/kabuto-hardware-notes),
bus section and note 1, remain `hw-measured` for the stated MD1 experiment.
The bus spec preserves their scope and fit. No new published named-board
run was found that closes the remaining electrical questions. The GPGX WAVs
and authored diagnostic ROMs in this investigation are emulator evidence,
not `hw-measured` results.

To confirm/refine the baseline, record MCLK, 68000 clock/AS/BR/BG/BGACK,
and Z80 clock/MREQ/RD/WR/WAIT on named MD1/MD2/MD3 boards. Sweep request
phase against continuous NOP fetches, internal CPU work, STOP, adjacent
bank reads/POP, RMW and VDP DMA. Publish the exact authored ROM hash and
run log. Separate initial CPU completion, bridge ownership and CPU resume;
do not infer all three from average DAC pitch. These measurements are
follow-up work; the bus contract already selects the implementation.
