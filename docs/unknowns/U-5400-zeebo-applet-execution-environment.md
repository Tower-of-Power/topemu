---
system: zeebo
component: "Applet execution environment"
question: "In which processor mode and address-space layout does a BREW applet run on this console, is its code ARM or Thumb, and which float ABI does it use?"
impact: high
impact_note: "decides whether privileged ARMv6 instructions and CP15 must exist for games, and how the loader places a module"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5400 — Applet execution environment: applet execution environment

- **Question** — In which processor mode and address-space layout does a BREW applet run on this console, is its code ARM or Thumb, and which float ABI does it use?
- **Why it matters** — Decides whether privileged ARMv6 instructions and CP15 must exist for games, and how the loader places a module.
- **What the references say** — The developer guide says the module binary is loaded whole into a 32 MB heap, that the stack is 32 KB, and that floating point is emulated in software. It does not state the processor mode, the load address policy, or the instruction set of shipped games.
- **How it could be settled** — Inspect the entry code of an imported module with our own loader (a research agent, not the implementer); run a probe applet on a development-enabled console that reads the CPSR mode bits and its own address.
- **Current implementation choice** — The loader places a module at a fixed, documented address inside an emulated heap; the processor runs in a non-privileged mode; a privileged instruction raises the undefined trap and stops the session with a diagnostic.
