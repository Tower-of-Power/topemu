---
system: arcade
component: "ZN SIO0 routing"
question: "Which select combinations enable the input MCU and when can it drive DSR or return data?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6000 — ZN SIO0 routing

- **Question** — Which select combinations enable the input MCU and when can it drive DSR or return data?
- **Why it matters** — The bus is shared with two CAT702 interfaces. A stale selection can stall startup or lose an input report.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 129–149,270–289 describes the connections but questions the MCU select condition. I 43–140 models delayed DSR pulses.
- **How it could be settled** — Capture select, clock, DSR and line direction during normal DIP and motion polls. Deselect during each bit of an input byte. Record edge times only.
- **Current implementation choice** — `zn1_capcom` lets the routing register alone select the devices. The input controller answers only while it is selected, 50 µs after the selection and after each byte, with a pulse of 5 µs (timing of I). Deselecting it releases the acknowledge. The stand-in is registered in [HACKS.md](../process/HACKS.md#input-controller-of-the-sony-zn-boards). Security replies come from the keys of the set, never from a made-up value.
