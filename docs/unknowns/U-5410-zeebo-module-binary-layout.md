---
system: zeebo
component: "Module loader"
question: "What is the byte layout of a module binary as shipped: is it a flat image whose first instruction is the load function, does it carry a header or relocation data, and how are writable static data handled?"
impact: high
impact_note: "the loader cannot be written without it"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5410 — Module loader: module binary layout

- **Question** — What is the byte layout of a module binary as shipped: is it a flat image whose first instruction is the load function, does it carry a header or relocation data, and how are writable static data handled?
- **Why it matters** — The loader cannot be written without it.
- **What the references say** — The public BREW documentation describes the load function as the first function of the module and describes modules as position independent (recalled, not re-read). Tool documentation for a later GCC route mentions a converter that adds relocation information (recalled).
- **How it could be settled** — Re-read the public SDK documentation and tool guides; confirm on an imported module with a structure dump by a research agent.
- **Current implementation choice** — The loader structures carry both forms (flat image and image with a relocation table) as an enum; the form with relocations is not interpreted until its layout is sourced.
