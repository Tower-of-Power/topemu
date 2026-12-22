---
system: sms
component: "Glasses and Rapid Fire"
question: "How quickly do glasses shutters settle?"
impact: medium
impact_note: peripheral timing
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0453 — 3D shutter and Rapid Fire timing

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which shutter is open when $FFF8 bit 0 is 1? How quickly do glasses shutters settle? Can the adaptor drive the read bus? What are the two external rapid-fire rates and does the built-in Japanese Rapid circuit count sync serrations?

## Why it matters

Shutter latency affects left/right frame pairing. Rapid-fire period determines whether a polled press is visible.

## What the references say

Writes at $FFF8–$FFFB latch the eye and also reach enabled WRAM. [3D Glasses](https://www.smspower.org/Development/3DGlasses), [hardware notes §2](https://www.smspower.org/uploads/Development/smstech-20021112.txt) (consensus for addresses). MAME cites a shutter estimate of about ten scanlines. Its external RFU description identifies separate 27 kΩ/1 µF timing networks and models a transition each 100 ms. Its Japanese console instead toggles rapid state every 256 C-Sync pulses and LED state every 2048. `ref: mame@14a711c:src/mame/sega/sms_m.cpp:499-525,181-242`, `ref: mame@14a711c:src/devices/bus/sms_ctrl/rfu.cpp:17-29,116-120` (single-source).

### Polarity lead (2026-12-09)

The `system spec` (`crates/top-core/src/sms/mod.rs`) currently maps bit 0 = 0 to
right and bit 0 = 1 to left (`single-source`; not hardware-confirmed).
In the owner report supplied for the Swap eyes task (2026-12-09), *OutRun
3-D* produced no perceived depth with red-left/blue-right paper glasses in
our anaglyph view. An anaglyph YouTube video of the same game also did not
work for the owner. The owner relayed a viewer comment on that video:
“worked pretty good (blue=left eye; red=right eye); it didn't work as well
the other way around”.

Citation/provenance: owner report and relayed YouTube viewer comment in the
2026-12-09 task brief; the video/comment URL and commenter identity were not
supplied. This is an anecdotal, `single-source` lead to investigate, **not
evidence of hardware shutter polarity**. It does not establish how the video
assigned the eye images or why the owner did not perceive depth.

## How it could be settled

Observe on hardware which shutter is open with bit 0 held at 1 (and 0),
recording the write and the optical response, or find another documented
source explicitly identifying the open shutter when bit 0 = 1.

Measure optical response against a timestamped shutter write. Probe each external output during a held press for multiple cycles. Repeat on the built-in Rapid circuit with sync recorded.

## Current implementation choice

Use WRAM for reads and bit 0 for eye selection: 0 = right, 1 = left.
Keep this default polarity until better evidence exists. Provisionally model the external gate with ten transitions/s, five complete cycles/s. Keep the Japanese built-in divider separate.

With 3-D off, the host holds the latest left-eye picture while a recent stereo
pair exists, falling back to the current field after four fields without that
eye. Explicit alternating mode presents every field. Enabling 3-D defaults to red/blue
anaglyph, with other anaglyph pairs, single-eye and alternating views
available. Swap eyes is off by default and reverses the final presentation
assignment for anaglyph and single-eye views. It does not change emulated
shutter state. The machine retains shutter writes in state in every mode.
