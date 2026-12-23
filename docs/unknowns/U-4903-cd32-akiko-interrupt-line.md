---
system: cd32
component: "Akiko interrupt"
question: "Which Paula interrupt request bit and processor level does the Akiko CD interrupt use?"
impact: high
impact_note: "every CD command completion and sector delivery"
filed_from: "[Akiko specification](../../crates/top-akiko/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4903 — Interrupt line of Akiko

- **Question** — Akiko raises an interrupt for CD events. Which `INTREQ` bit it sets (`PORTS` at level 2 is the candidate), whether it shares the line with CIA-A, and how the request is cleared, are not documented.
- **Why it matters** — The CD device driver in the extended ROM runs from this interrupt; a wrong level or clearing rule stops every disc at boot.
- **What the references say** — The Amiga Hardware Reference Manual assigns `PORTS` to CIA-A and the expansion `INT2` line and `EXTER` to CIA-B and `INT6` (official, for the computers). Secondary sources describe Akiko's functions without naming its interrupt line. The research note recorded level 2 as the author's recollection only.
- **How it could be settled** — The CD32 service manual schematics, or a research-only pass over the reference emulator (plan ticket R-2).
- **Current implementation choice** — None: `crates/top-akiko` has no interrupt output yet.
