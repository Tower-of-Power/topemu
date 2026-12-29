---
system: arcade
component: "GV factory EEPROM"
question: "At what boot stage does the GV software check a disc against the factory EEPROM and which writes precede a failure?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6021 — GV factory EEPROM

- **Question** — At what boot stage does the GV software check a disc against the factory EEPROM and which writes precede a failure?
- **Why it matters** — An incorrect initial image can look like a SCSI fault and an unwanted retry could alter a save.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. V 149–153 reports a failed disc swap and V 1312–1458 declares factory regions. The order of serial writes versus the first disc read is unstated.
- **How it could be settled** — Use a separate test EEPROM on a spare board. Compare matched, blank and mismatched starts by timestamps of serial reads, write enables, SCSI commands and visible errors.
- **Current implementation choice** — No driver yet. Keep the initial verified image distinct from the writable copy. Leave acceptance to guest code.
