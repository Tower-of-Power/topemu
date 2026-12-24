---
system: intv
component: "CP1610"
question: "Does interrupt entry take the 9 cycles of the CP-1600 manual on a CP1610, and where are the idle cycles of a stack read, a jump and a taken branch?"
impact: medium
impact_note: "interrupt latency seen by every frame handler"
filed_from: "[CP1610 processor](../../crates/top-cp1610/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4310 — CP1610: interrupt request latching and entry sequence

- **Question** — Does interrupt entry take the 9 cycles of the CP-1600 manual on a CP1610, and where are the idle cycles of a stack read, a jump and a taken branch?
- **Why it matters** — The length of entry shifts every frame handler against the video timing, and the position of the acknowledge inside it decides when the video registers open.
- **What the references say** — Settled since filing: a maskable request is taken once per assertion and forgotten when the video chip ends it (the reference emulator and MAME agree). The CP-1600 manual (May 1975, §2.3) draws interrupt entry as INTAK, idle, DW, DWS, idle, IAB and three idle cycles, and reset as an idle cycle, IAB and three idle cycles (official). MAME also charges 9 cycles for entry; the reference emulator charges 12. The manual draws the direct and indirect reads and the indirect write, but not the other instructions. It honours bus requests before interrupt requests, samples both in the first quarter of a cycle, and gives INTAK as the sign that an interrupt was accepted (§2.2 C.5 and C.6). It also shows two idle cycles between the end of a bus request and the next address cycle.
- **How it could be settled** — Record the bus phase lines of a console with a logic analyser over an interrupt, a stack read, a jump and a taken branch.
- **Current implementation choice** — The sequences of the manual. The idle cycles of a stack read come before the read, those of a jump and a taken branch at the end. The two idle cycles after a bus request, and the acknowledge in INTAK, are decided in ADR-0050 and not yet in the code.
