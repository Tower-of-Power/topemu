---
system: wswan
component: "KARNAK cartridge mapper"
question: "What are the exact ADPCM conversion latency phase, port 0xD7/0xD8 readback, timer reload/pulse width, and physical GPO/Self-Flash pin wiring on KARNAK silicon?"
impact: medium
impact_note: "KARNAK timer ISR timing and KarnakTest timing/IO checks"
filed_from: "[top-wswan::karnak](../../crates/top-wswan/src/karnak.rs) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4387 — KARNAK ADPCM latency, port readback, timer pulse and physical pins

**Question** — On real Bandai KARNAK cartridge silicon:
1. What is the exact pipeline latency and clock phase between a write to port
   `0xD8` and the decoded sample appearing at port `0xD9`?
2. What do reads of port `0xD7` and port `0xD8` return across enable states?
3. When port `0xD6` is written while the timer is already enabled, does the
   running countdown reload immediately or wait for the next underflow, and
   how many 384 kHz cartridge clocks does the cartridge interrupt line stay
   asserted on each expiration?
4. Are the Bandai 2003 GPO (`0xCC`-`0xCD`) and Self-Flash (`0xCE`) registers
   physically bonded out on the 48-pin KARNAK package?

**Why it matters** — Pocket Challenge V2 titles use the KARNAK timer interrupt
and ADPCM decoder for speech playback, and `KarnakTest` exercises tight write-to-read
timing and register readback on hardware.

**What the references say** —
- [WSdev, KARNAK](https://ws.nesdev.org/wiki/KARNAK) documents ports `0xD6`,
  `0xD8` and `0xD9`, the `(period + 1) * 2` timer period at 384 kHz, the NEC
  uPD775x 10-bit wrapping accumulator with output saturation, and notes that
  physical bonding of GPO (`0xCC`-`0xCD`) and Self-Flash (`0xCE`) is unverified
  (`single-source (WSdev)`).
- [KarnakTest v0.1.0](https://github.com/FluBBaOfWard/KarnakTest) (`800f7281`,
  `README.md`) reports hardware observations: `0xD8` reads back its last written
  value whether enabled or disabled, writes to `0xD9` have no effect, writing
  the same value to `0xD6` does not reset ADPCM, and conversion takes between
  0 and 16 CPU clocks (up to 2 cartridge clocks, hypothesized to align with
  the 192 kHz divider). It leaves GPO pin probing as a to-do item
  (`single-source (KarnakTest)`).
- `ref: ares@99a40a48:ares/ws/cartridge/karnak.cpp:48-56` and
  `ares/ws/cartridge/io.cpp:79-94,178-188` decode immediately on write to
  `0xD8`, return `0xFF` for both `0xD7` and `0xD8`, let a running timer finish
  its countdown before loading a new period, and drive the cartridge interrupt
  line for one 384 kHz cartridge clock when the countdown reaches zero
  (`single-source (ares)`).

**How it could be settled** — Run a cycle-timed V30MZ probe on a KARNAK
cartridge that samples `0xD9` at every CPU-clock offset after writing `0xD8`,
reads `0xD7`/`0xD8` when enabled and disabled, polls `0xB4` bit 2 across
`0xB6` acknowledges after a timer expiration and period rewrite, and probes
the 48-pin TQFP package pins while toggling `0xCC`/`0xCD`.

**Current implementation choice** — Decode ADPCM immediately on write to
`0xD8`, return the last written byte on `0xD8` read (`KarnakTest`), treat
`0xD7` as open bus, assert the cartridge interrupt for one 384 kHz cartridge
clock on each `(period + 1) * 2` expiration (latching any expiration crossed
by a multi-cycle step so pulses are never dropped), keep running countdowns
across enabled writes to `0xD6`, and expose `0xCC`-`0xCE` identically to
Bandai 2003.
