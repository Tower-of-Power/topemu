---
system: cd32
component: "Akiko interrupt"
question: "Which Paula interrupt request bit and processor level does the Akiko CD interrupt use?"
impact: resolved
impact_note: "every CD command completion and sector delivery"
filed_from: "[Akiko specification](../../crates/top-akiko/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4903 — Interrupt line of Akiko

- **Question** — Akiko raises an interrupt for CD events. Which `INTREQ` bit it sets (`PORTS` at level 2 is the candidate), whether it shares the line with CIA-A, and how the request is cleared, are not documented.
- **Why it matters** — The CD device driver in the extended ROM runs from this interrupt; a wrong level or clearing rule stops every disc at boot.
- **What the references say** — WinUAE, MAME and Minimig-AGA, at the revisions of the [reference note](../research/cd32/references.md), all raise the `PORTS` request of Paula, processor level 2, which CIA-A uses too. WinUAE and Minimig-AGA hold the line while a request and its enable are both set in Akiko. Each Akiko request has its own way to be cleared; software clears it first and `INTREQ` after it.
- **How it could be settled** — Reading done under ticket R-2. A project test disc on a console would confirm it.
- **Current implementation choice** — The crate header states the line and the clearing rules. `crates/top-akiko` has no interrupt output yet.
