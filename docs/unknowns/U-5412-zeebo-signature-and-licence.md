---
system: zeebo
component: "Content protection"
question: "What do the signature file and the licence interface cover on this console: which files, bound to which device identifier, checked when, and is any game file encrypted at rest?"
impact: high
impact_note: "decides whether copied titles are runnable as they are and what the importer must verify"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5412 — Content protection: signature and licence

- **Question** — What do the signature file and the licence interface cover on this console: which files, bound to which device identifier, checked when, and is any game file encrypted at rest?
- **Why it matters** — Decides whether copied titles are runnable as they are and what the importer must verify.
- **What the references say** — Secondary sources say BREW has a developer signature and a tested signature, that test signatures are bound to a device identifier and that handsets have a test mode. The developer guide describes side-loading on development units with a per-console signature.
- **How it could be settled** — Documentation of BREW signing (a public Qualcomm paper on code authentication exists by title); a structure survey of imported titles by a research agent.
- **Current implementation choice** — No rights check is re-created. The importer records the presence and hash of the signature file; the licence interface answers that the applet is licensed without limit, as a numbered quirk.
