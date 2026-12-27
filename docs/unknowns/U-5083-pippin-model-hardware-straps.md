---
system: pippin
component: "Pippin models"
question: "Do Bandai Pippin @WORLD or Katz Media KMP 2000 differ from Atmark in Aspen board ID/revision/GPIO straps, Taos version, MPC603 PVR, or external SCSI controller routing?"
impact: low
impact_note: "model-specific hardware probes and KMP 2000 external SCSI"
filed_from: "[Pippin model specification](../../crates/top-pippin/src/model.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5083 — Model hardware straps across Atmark, @WORLD and KMP 2000

- **Question** — Do the Bandai Pippin `@WORLD` or Katz Media `KMP 2000` differ from the Bandai Pippin `Atmark` in Aspen board identification (`0xF800_0010`), Aspen revision (`0xF800_0014`), Aspen GPIO input straps (`0xF800_0030`), Taos version (`0xF080_008C`), `MPC603` `PVR` revision, or external 50-pin SCSI controller wiring (`Unit::Scsi` vs `Unit::ScsiFast`)?
- **Why it matters** — System software or diagnostics could probe board straps, version registers, or external SCSI buses to distinguish the three retail models.
- **What the references say** — Secondary hardware sources (`docs/research/pippin/README.md` §§2.6, 2.9–2.10, vendor FAQ \[R11], community wiki \[R6]) report that Atmark, `@WORLD` and `KMP 2000` share the Mitsubishi/Bandai Apple Pippin logic board, differing in shipped ROM revision (`1.0`/`1.2` vs `1.2` vs `1.3`), regional TV standard (NTSC vs PAL on the same Brooktree `Bt856` encoder), stock memory (6 MiB vs 8 MiB combined; see U-5022), power supply, shielding/battery socket mechanics, and KMP 2000's optional external 50-pin SCSI port. Open Firmware trees \[R13] show an `@WORLD` with ROM 1.2 and an `Atmark` with ROM 1.3 (`PVR = 0x00030302` on the dumped console; see U-5001), while Aspen's register dump (`0x4001_0000`, `0x0100_0000`, `PINS = 0b1101_1000`, see U-5027) comes from a single console. Neither MAME `43299ee9` nor DingusPPC `82aa59be` distinguishes Aspen/Taos registers or `PVR` between models, and neither documents which Grand Central SCSI block drives KMP 2000's external 50-pin port (see U-5055).
- **How it could be settled** — Register dumps (`0xF800_0000..0xF800_07FF`, `0xF080_008C`, `PVR`) and Open Firmware device trees from retail Atmark, `@WORLD`, and KMP 2000 boards, plus continuity tracing of the KMP 2000 external SCSI connector.
- **Current implementation choice** — All three models share the documented Aspen (`0x4001_0000` / `0x0100_0000` / `PINS = 0b1101_1000`), Taos (`0xA500_0000`), and `PVR` (`0x0003_0302`) register values without guessing unverified strap differences. `Model::has_external_scsi()` records the KMP 2000 external connector capability while `Unit::Scsi` remains explicitly refused until external SCSI is modelled.
