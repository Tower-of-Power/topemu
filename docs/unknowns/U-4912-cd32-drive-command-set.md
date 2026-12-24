---
system: cd32
component: "CD drive commands"
question: "Which commands does the drive accept, how are they and the replies framed and checked, and when does each reply arrive?"
impact: high
impact_note: "no disc can be read without it"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4912 — CD drive command set

- **Question** — The drive is controlled by short packets through Akiko. The command codes, the parameters, the checksum rule, the reply formats, the unsolicited status packets and all delays need a source. `U-4910` covers the Akiko side of the same path.
- **Why it matters** — The firmware talks to the drive before it shows the boot screen, and it waits for well-formed replies.
- **What the references say** — No documentation-class description was found.
- **How it could be settled** — Read the reference emulators and write the specification in our own words (ticket R-3); then compare it with the traffic the original firmware produces.
- **Current implementation choice** — None. No drive code exists.
