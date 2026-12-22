---
system: sms / gg
component: "VDP status"
question: "What five low bits are returned before, during and after overflow in each mode and on each family?"
impact: medium
impact_note: sprite polling
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0406 — Status D4–0 versus sprite evaluation

**Question.** What five low bits are returned before, during and after overflow in each mode and on each family? In legacy modes, can transparent-colour or offscreen sprites set D5?

**Why it matters.** Status-based detection and legacy code may inspect more than the three documented Mode 4 flags.

**What the references say.** TI §2.3.3 defines the fifth sprite index on TI silicon (official). Sega's GG manual p. 16 leaves these bits meaningless (official). MacDonald reports $10 on GG with $D0 SAT fill (hw-measured). ares uses an overflow index. MAME combines index-dependent bits (single-source each). [TI data manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf), [Sega GG manual](https://www.smspower.org/Development/GGOfficialDocs), [MacDonald’s GG tests](https://www.smspower.org/forums/1716-GameGearStuff).

**Implementation evidence.** [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:43-59`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L43-L59), [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/sprite.cpp:25-56`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/sprite.cpp#L25-L56), [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:743-756`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L743-L756), [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1153-1167`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1153-L1167).

**How to settle it.** Use different ninth (or legacy fifth) SAT indices, including odd/even indices around 14. Vary $D0 fill, X/opacity, mask, display state and D7. Read twice and sample before, on and after the evaluation dot. Record the full byte for each part. In a separate legacy test, overlap set pattern bits and vary the colour nibble and clipping. Compare D5 to the TI behaviour in §2.3.2.

**Current implementation choice.** For Mode 4 use the low five bits of the first ninth sprite’s SAT index when D6 first sets. Hold the value until status acknowledgment. At reset and after acknowledgment use $1F on SMS2 and $10 on GG. This gives GG the observed value with a terminated SAT while allowing the bits to vary with other SAT contents. On SMS2 follow the tester’s border collision and overflow cases and MAME’s suppression of masked-column collision. On GG follow Sega’s effective-area and D7 qualifications. For the documented TI modes use the TI fifth-sprite index and TI transparent-pattern collision rule provisionally. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).

**Legacy-mode follow-up.** At which dots does the fifth-sprite index become visible, and do blanking, display disable and D7 qualify it? The current model stages the index for the next active line and uses the SMS status dot or GG line event to expose it. It applies the existing revision-specific idle low bits on acknowledgment. Legacy collision uses pattern overlap, including clipped and transparent-colour pixels, on active lines with display enabled.
