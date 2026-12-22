---
system: mcd
component: "Mega CD clock"
question: "What is the Mega CD oscillator frequency, and what divider clocks the sub-CPU?"
impact: high
impact_note: "every sub-CPU and CD-domain ratio uses this number"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0121 — Mega CD oscillator frequency and the sub-CPU divider

- System: `mcd`
- Component: Mega CD clock
- Impact: **high** — every sub-CPU and CD-domain ratio uses this number
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What frequency is the Mega CD oscillator on each board, and what divider produces the sub-CPU clock from it? The 68000 spec states 50.000000 MHz and a divide by 4 (12.5 MHz) as official. The timebase ADR says no board measurement of that pair exists in the cited material. Which oscillator clocks CD-DA and the sector rate is [U-0025](U-0025-mcd-cdda-clock-domain.md), and stays there even if this frequency is confirmed.

## Why it matters

The scheduler's CD domain is one edge of this oscillator. With a 50 MHz assumption and the NTSC rational master clock, one CD edge is 567/176 ticks. A different crystal, or a divider other than 4, moves every sub-CPU deadline against the Mega Drive picture. The 68000 spec and the ADR currently disagree on whether 50 MHz ÷ 4 is a fact.

## What the references say

- **crates/top-m68000/src/lib.rs §1.1** — Mega CD sub-CPU master oscillator "50.000000 MHz (Mega CD crystal)", CPU clock "`50 MHz / 4` = 12.500000 MHz", both tagged `official` in that table. The E clock is then `CLK/10` = 1.250 MHz, also tagged `official`. No board measurement or service-manual page is cited in the cell.
- **docs/adr/0002-timebase-and-scheduling.md §2.2** — The sub-68000 row is 4 edges per clock, level `placeholder`: "12.5 MHz appears in a desk note and the roadmap; the 50 MHz ÷ 4 derivation is a lead. The cited material holds no board measurement." The frequency row is "Mega CD oscillator | 50 MHz | `placeholder` (lead, no board measurement)." The cross-domain ratios in that section are labelled consequences of placeholders.
- **docs/adr/0002-timebase-and-scheduling.md §14** — Files this pair as an unknown. The conflict with the 68000 spec's `official` tag is the reason it cannot be closed by quoting that table.
- **Sega CD II / Mega CD II additional information** (`official` for the printed sentence) — The digital-oscillator line reads “XTAL OSC 50MHz”.
- **Sega CD II service manual 002, General Specifications** (`official` for the printed sentence) — “CPU 68000 (12.5MHz)”. The maintenance-manual block diagram’s clock lines are not legible. Neither manual shows the divider between those two rates. Four CD edges per Sub clock remains the arithmetic consequence of the two printed numbers, which is the ADR placeholder, not a traced net.

## How it could be settled

A frequency counter on the Mega CD crystal and on the sub-CPU clock pin, MCD1 and MCD2 (and a CDX if the board is opened). A self-measuring sub-CPU ROM that counts sub-CPU cycles against the Mega Drive HV counter over a known number of lines can check the *ratio* without opening the case, into backup RAM. The ratio test does not replace the counter if both crystals are off by the same fraction. The two service-manual sentences above are the document pass for the printed rates. They do not identify the divider.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

ADR interim (`docs/adr/0002-timebase-and-scheduling.md` §2.2): use 50 MHz and a sub-CPU divider of 4, tagged `placeholder`, not as a board measurement. Do not treat the 68000 spec's `official` tag on those two cells as settling the conflict.
