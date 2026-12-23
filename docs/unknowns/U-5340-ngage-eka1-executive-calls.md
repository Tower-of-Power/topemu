---
system: ngage
component: "Kernel executive"
question: "Which software-interrupt numbers does the first-generation kernel use for its executive calls, and what are the argument and return conventions of each?"
impact: high
impact_note: "the whole kernel boundary"
filed_from: "[N-Gage research](../research/ngage/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5340 — Kernel executive

- **Question** — Which software-interrupt numbers does the first-generation kernel use for its executive calls, and what are the argument and return conventions of each?
- **Why it matters** — The whole kernel boundary.
- **What the references say** — The book on the second-generation kernel documents its own mechanism. Nothing public lists the first-generation numbers.
- **How it could be settled** — A research agent (never an implementer) derives the table from the user library of a system image identified by hash, and writes it as data with a meaning per entry.
- **Current implementation choice** — The dispatch skeleton has an empty table and reports every call as unimplemented with its number.
