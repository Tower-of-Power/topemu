---
system: ngp
component: "Watchdog and standby clocks"
question: "Which console clocks continue in standby and how is watchdog time scaled?"
impact: high
impact_note: "BIOS shutdown and resume"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1316 · Watchdog and standby clocks

**Question.** Which console clocks continue in standby and how is watchdog time
scaled?

**Why it matters.** High — BIOS shutdown and resume.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 23–28, 156–160 gates the MCU and programs a watchdog. [2] advances
peripherals through HALT and uses a one-second watchdog. [4] FF109F–1127 and
FF1830–1854 program STOP and restore gear. No evidence resolves Z80 or display clock
gating in deep sleep.

**How it could be settled.** At each gear measure INTWD relative to video for each
period with reset routing off. Enter each HALT mode with a Z80 counter, a running
timer and a scheduled alarm. Compare RAM, timer phase, display position and wake
latency.

**Current implementation choice.** Follow [1] for defined MCU gates and
watchdog periods. Provisionally count each fc period as one master tick for
watchdog and STOP warm-up, independent of gear. Retain the RTC per [8].
External deep-sleep clocks remain unknown.

See also [U-1332](U-1332-ngp-poweroff-retention-and-handshake.md) and [U-1333](U-1333-ngp-rtc-crystal-and-off-domain.md).

**Watchdog phase on a period change (MCU1).** When WDMOD changes the period while the watchdog runs, MCU1 keeps the elapsed phase modulo the new period. Provisional; measure the first overflow after a period change on hardware.
