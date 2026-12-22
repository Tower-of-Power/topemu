---
system: gba
component: "Original e-Reader board and calibration variants"
question: "Which Flash IDs, ROM alias masks and factory calibration variants shipped on AGB-010 versus AGB-014, and which synthetic calibration settings work across the firmware revisions?"
impact: unrated
filed_from: "e-Reader spec (#475)"
---
# U-2668 — Original e-Reader board and calibration variants

**Question.** Which Flash IDs, ROM alias masks and factory calibration variants shipped on AGB-010 versus AGB-014, and which synthetic calibration settings work across the firmware revisions?

**Why it matters.** Geometry controls the battery file size and bank select behavior. Incorrect blank-save initialization can prevent the scanner UI from becoming ready.

**What the references say.** GBATEK and the AGB accessory catalog describe 64 KiB on the original and 128 KiB on later hardware. The pinned mGBA overrides use 128 KiB on all listed IDs and seed two calibration sectors. GBATEK documents the calibration record structure and reports Type 1 on the inspected device.

**How it could be settled.** Survey chip markings and on-device ID reads, probe ROM aliases, and compare factory calibration layouts by hash and parsed metadata. Boot each owner-supplied firmware against fresh synthetic Flash when the differential or hardware harness is available.

**Current implementation choice.** Select the documented Flash capacities by revision and use the shared Flash defaults until there is chip evidence. Seed a checksummed synthetic Type 1 calibration on fresh saves. Preserve supplied Flash.
