---
system: ym2151
component: "BUSY and host bus timing"
question: "Which writes commit while BUSY, and which read data pins are driven?"
impact: medium
impact_note: "Fast patch loads and XM detection can diverge."
filed_from: "[YM2151 OPM specification](../../crates/top-ym2151/src/lib.rs) (issue #598)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1854 — YM2151 BUSY and host bus timing

**Question.** How soon does a write appear in the internal register scan,
when is BUSY visible, and are overlapping address and data writes accepted,
deferred or dropped? Which data pins are driven during an A0=0 read?

**Why it matters.** Fast patch loaders and XM detection loops can observe
different status bytes or write a different set of registers.

**Evidence.** A7800 v5.2 `src/devices/sound/ym2151.cpp:634–648,1676–1700`
returns $FF on the address port and makes data writes effective with no BUSY
interval. The address readback is reported as a hardware observation, but
that source does not establish how the bus is driven. MAME at 492ba87b
`3rdparty/ymfm/src/ymfm_opm.cpp:416–495` uses the same port decoding, accepts
writes and asserts BUSY for 64 master clocks after each data write. js7800
at 2c1b9146 `src/js/prosystem/Xm.js:97–121` reads zero at the address
port and has synthetic timer responses. These are single-source profiles
apart from the address/status port selection shared by A7800 and MAME.

**How to settle.** Capture A0, /CS, /RD, /WR, D0–D7 and clock on a YM2151
and XM. Vary address and data spacing around 64 clocks. Use an audible
parameter and the status read to distinguish acceptance and BUSY.

**Current choice.** Use A7800 port values and immediate writes for the XM
profile. See [the OPM spec](../../crates/top-ym2151/src/lib.rs).
