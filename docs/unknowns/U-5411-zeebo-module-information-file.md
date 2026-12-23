---
system: zeebo
component: "Module loader"
question: "What is the byte layout of the module information file: class identifiers, applet names, icons, privilege flags, exported classes, dependencies, notifications?"
impact: high
impact_note: "the shell cannot know which class to create, with which privileges, without it"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5411 — Module loader: module information file

- **Question** — What is the byte layout of the module information file: class identifiers, applet names, icons, privilege flags, exported classes, dependencies, notifications?
- **Why it matters** — The shell cannot know which class to create, with which privileges, without it.
- **What the references say** — The public MIF editor guide lists the fields (recalled). No public document read in this session gives the binary layout; it is recalled to share the resource-file container.
- **How it could be settled** — Public SDK documentation of the resource container; a structure dump of our own MIF produced with the public editor.
- **Current implementation choice** — The parsed form is a plain record of the fields the editor guide names; the parser is a stub that returns a typed error until the layout is sourced.
