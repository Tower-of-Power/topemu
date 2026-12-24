---
system: "gba / wswan"
component: "S-3511A RTC"
question: "How do partial serial transfers, resets and RTC register writes affect the divider, hour encoding and INT transitions?"
impact: low
impact_note: "applications sampling subsecond timing, interrupt transitions, or interrupted serial transfers"
filed_from: "[top-s3511a](../../crates/top-s3511a/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3541 — S-3511A timing at serial and divider transitions

**Question** — Does a write or reset restart the divider? What happens on a calendar read spanning a carry, a write interrupted by CS, a change of hour mode, or a switch between active interrupt modes? At what phase does the voltage detector update its latch?

**What the references say** — The Seiko Instruments [datasheet](https://abcelectronique.org/composants/telechargement_datasheet.php?id=836836&part-number=S-3511ASeries), pp. 3–4 and 9–13, describes normal transfers, register reset values, INT waveforms, and the detector sampling window. It does not give a divider restart rule or specify the interaction of serial accesses with ongoing carries. The INT diagrams show enable and disable sequences individually.

**How it could be settled** — Record SCK, CS, SIO and INT during writes and resets at known divider phases. Include aborted writes, reads crossing a carry, hour mode changes away from midnight, and switches between asserted interrupt modes. Sweep a short voltage drop over a 1 Hz INT period and read POWER.

**Current implementation choice** — Keep the divider running, capture reads when the command completes and apply writes after their full payload. Keep the represented time during hour mode changes, clear a held interrupt when leaving its mode, and sample the supply at the second boundary.
