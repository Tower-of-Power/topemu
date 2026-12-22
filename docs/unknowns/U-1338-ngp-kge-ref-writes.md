---
system: ngp
component: "Terminal-line register writes"
question: "How do privilege and live changes affect the terminal-line comparator?"
impact: medium
impact_note: programmable cadence and wrap
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1338 · Terminal-line register writes

**Question.** Which callers can write REF at `$8006`, what values are legal, and when do changes
alter the terminal comparison?

**Why it matters.** A shorter frame changes LCD cadence, HINT timing and when blanking releases.
An incorrect rollover can leave an interrupt asserted.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK reserves writes to privileged K2GE software and shows a 199-line nominal frame (official [2]
§§4-7, 6). ares accepts writes from any PC, updates readback immediately, clamps to at least 152 and
uses the current value at line advance ([7],
`kge/memory.cpp:115–117`, `kge/kge.cpp:61–77`). Mednafen accepts all bytes and checks equality
after advancing ([9], `gfx.cpp:158–176,251–256`). MAME and RACE use a fixed reset-length frame
([8], `k1ge.h:37`, [10], `graphics.c:738–746`).

**Current choice.** Reset to `$C6` and count it inclusively. Apply the ares write rule and compare against
the current REF at the next line transition. Hardware privilege and endpoint cases await
confirmation.

**Experiment.** Compare readback and subsequent pulse counts for writes from stock firmware and
a cartridge at several line phases. Test values below 152, `$C6`, and `$FF`, including a new end
earlier than the current line.

See also [U-1335](U-1335-ngp-terminal-line-write-timing.md).
