---
system: arcade
component: "ST-V Photo capture and print transport"
question: "How are exposure, image transfer, printer status, paper faults and completion presented to each photo cabinet?"
impact: medium
impact_note: "Print Club and Name Club operation"
filed_from: "[ST-V study](../research/stv/README.md) §7"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6070 — ST-V Photo capture and print transport

**Question.** How are exposure, image transfer, printer status, paper faults
and completion presented to each photo cabinet?

**Why it matters.** A working video preview or cartridge test does not prove
that the cabinet can finish a print transaction.

**Evidence** ([source key](../research/stv/README.md#references))

M 4094–4102,4413–4468 (single-source) distinguishes photo board populations
and mentions a cartridge operation during printing. The declarations do not
establish camera or printer registers, transport or timing.

**How to settle it.** Obtain the service and wiring manuals for a matched
board and printer. With a synthetic target, record control edges, transfer
lengths, request spacing and completion for a normal cycle and paper-out.
Keep image payloads out of traces.

**Current choice.** No ST-V driver yet. Inventory photo hardware separately
from the cartridge device. Leave capture and print unsupported until the
transport is identified.
