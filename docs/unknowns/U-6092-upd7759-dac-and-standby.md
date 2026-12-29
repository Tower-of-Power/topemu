---
system: arcade
component: "NEC uPD7759 9-bit DAC and standby mode"
question: "How does the uPD7759 9-bit current-sink DAC saturate or wrap, and when does the 3-second standby timeout trigger?"
impact: low
impact_note: "speech distortion limits and standby wake latency"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6092 — NEC µPD7759 9-bit DAC curve, pop-noise circuit, and standby timeout

## Question

Does the NEC µPD7759's 9-bit signed ADPCM accumulator saturate (`-256..=255`) or wrap on overflow, what is the exact analog behavior of the current-sink DAC and pop-noise preventive circuit, and does the datasheet's 3-second idle standby mode alter `/BUSY` or next-phrase startup latency?

## Why it matters

Clipping versus wrapping affects loud voice peaks, and standby entry/exit may explain the wide startup-latency variance (`35..~24,000` clocks) noted in U-6090.

## What the references say

NEC's µPD7759 datasheet (`official`) specifies a 9-bit current-sink D/A converter, pop-noise preventive circuit, and standby mode after >3 seconds without `/CS`/`/ST`/`/RESET` activity. MAME `upd7759.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 12–13, 307–316, 680–682, `single-source`) omits standby mode (marked `TODO`), does not explicitly clamp `m_sample` inside `update_adpcm`, and scales linearly by `128 / 32768`.

## How it could be settled

Feed a synthetic maximum-step nibble sequence (`7, 7, 7, ...`) into a real µPD7759 in slave mode while probing `DAOUT` on an oscilloscope, and measure startup delay before and after a 4-second idle interval.

## Current implementation choice

No `top-upd7759` crate yet. Clamp the internal 9-bit signed accumulator to `-256..=255` (preserving clean `i16` scaling without overflow) and omit standby delay until measured.
