# U-2662 — GBA Tilt conversion and rumble board variants

**Question.** What are the tilt register mirrors, PHI/ready timing and rumble-only pin wiring on each supported board?

**Why it matters.** Tilt polling, absent-device probes and GPIO input-mode changes depend on those details.

**Evidence.** GBATEK 4440–4480 and 4560–4577 gives tilt status and Wario rumble wiring. mGBA gpio.c 429–484 and Mesen2 GbaTiltSensor.h 73–106 model immediate tilt but differ on mirrors. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/sensors.rs).

**How to settle it.** Probe tilt aliases and ready time while switching PHI. Trace rumble drive on each supported board.

**Current choice.** Use exact tilt register offsets with immediate completion and board-selected GPIO 3 rumble.
