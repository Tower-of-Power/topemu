---
system: cdi
component: "CD-i system ROM"
question: "How is the system ROM mirrored in the select range, and on which board generation does each known image run?"
impact: medium
impact_note: "firmware identification and reads beyond the populated ROM"
filed_from: "[CD-i board](../../crates/top-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4672 — System ROM size and layout per model

## Question

How is the system ROM mirrored in the select range, and on which board generation does each
known image run?

## Why it matters

A read past the end of the ROM must return what the board returns, and the machine must not
start an image on the wrong board.

## What the references say

The MCD212 datasheet gives the ROM select range `0x400000`–`0x4FFBFF` (official). The
reference emulator lists nine system ROMs with SHA-1, all of 512 KB (`src/mame/philips/cdi.cpp`
lines 645–716 at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`, single source). It maps the
first 512 KB of the range and nothing above (line 98). It runs the images of the
CD-i 490 and of the GPI 1200 on its Mono-I and marks both as not working; the CD-i 910 has a
board definition of its own, also marked as not working. No firmware is in the project's pool.

## Current behaviour

`board::Device::Rom` reports the offset from `0x400000`. `firmware::KNOWN` has the size and the
digest of each image, and `Board::Unknown` for the CD-i 490, the GPI 1200 and the two CD-i 910
images. Mirroring is not modelled.

## How to resolve

Check the digests against the owner's dumps when they arrive; read the service manuals for the
ROM address lines and the board of each model.
