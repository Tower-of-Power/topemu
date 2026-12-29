---
system: arcade
component: "ST-V Serial links and medal cabinet timing"
question: "Which controller owns each link, how are stations addressed and when do status and payout sensors change?"
impact: medium
impact_note: "Linked play, satellite startup and payout"
filed_from: "[ST-V study](../research/stv/README.md) §5"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6063 — ST-V Serial links and medal cabinet timing

**Question.** Which controller owns each link, how are stations addressed
and when do status and payout sensors change?

**Why it matters.** A permanent ready bit can skip a handshake. A motor
command alone cannot establish that a medal passed the sensor.

**Evidence** ([source key](../research/stv/README.md#references))

S p. 2 (official) locates the connectors. M
13–30,319–324,1302–1311,1411–1418,4248–4326 and G 105–120,156–168
(single-source) suggest a link aperture, serial modes, address jumpers,
extra processors and hopper drive. Fixed status there provides no timing
evidence.

**How to settle it.** Record PCB and station jumper settings. Trace serial
framing, interrupts and bus selects during isolated and paired service
starts. On a test hopper compare command, sensor pulses and empty indication
with the service count.

**Current choice.** No ST-V driver yet. Leave link and payout profiles
unsupported. Preserve separate output and sensor events. Do not synthesize
successful communication.
