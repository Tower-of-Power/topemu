---
system: ngcd
component: "CD audio gain and response"
question: "What is the RCA transfer per source from DAC or SSG level to volts, including SSG DC removal, low-pass response, analog headroom and per-revision gain?"
impact: medium
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0750 — Neo Geo CD board gain and analogue response

- **Question** — What is the RCA transfer per source from DAC or SSG level to volts, including SSG DC removal, low-pass response, analog headroom and per-revision gain?
- **Why it matters** — All sources can be active together. Board and DAC choice affect their balance, clipping and deterministic output identity.
- **What the references say** — The [CD-ANA-2 schematic](https://wiki.neogeodev.org/images/e/ef/Cd-ana-2_audio_schem.png) shows 10 kΩ FM/ADPCM and SSG feeds and a 13 kΩ CD-DA feed per summing node. The [NEO-CDA board notes](https://wiki.neogeodev.org/index.php/NEO-CDA_board) show a changed DAC and amplifier arrangement on later top loaders. These are single-source board traces. Geolith uses unit weights in its own digital units. MAME routes the sources with 0.98/0.84/0.50 gains and FBNeo uses 1.00/0.20 for the chip stems in its own units. They are single-source emulator policies rather than interchangeable voltage calibration. `ref: Geolith@b165a0d:src/geo_ymfm.c:129-147`, `ref: Geolith@b165a0d:src/geo_mixer.c:62-84`, `ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1967-1972`, `ref: MAME@7713cf7:src/mame/shared/megacdcd.cpp:1145-1153`, `ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:4283-4291`.
- **How it could be settled** — Measure RCA output with known CD-DA samples, FM operator programs, generated ADPCM-A and SSG gated/DC levels. Use stepped amplitude and frequency sweeps and record PCB, DACs and load per measurement.
- **Current implementation choice** — Follow Geolith's relative weighting in its documented source units for the first deterministic profile, pending ADR-0016. Keep the 10/13 ratio as equal-voltage circuit evidence. Host filters and gain revisions are explicit machine identity.
