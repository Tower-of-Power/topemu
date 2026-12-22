---
system: gba
component: "Solar/gyro conversion edges"
question: "How are solar/RTC pin sharing, counter rollover and gyro conversion readiness gated in silicon?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2661 — GBA Solar/gyro conversion edges

**Question.** How are solar/RTC pin sharing, counter rollover and gyro conversion readiness gated in silicon?

**Why it matters.** Calibration and fast GPIO loops can sample different thresholds or stale data.

**Evidence.** GBATEK 4382–4545 describes hardware and sample routines. NanoBoyAdvance solar_sensor.cc 18–36 counts falling edges with a strict threshold. mGBA gpio.c 344–424 uses rising-edge solar counting and gates on RTC CS. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/sensors.rs).

**How to settle it.** Probe the comparator near saturation and toggle RTC CS during a ramp. Measure gyro first-data availability at varied GPIO rates.

**Current choice.** Use the documented digital paths and reference edge rules in the sensor header.
