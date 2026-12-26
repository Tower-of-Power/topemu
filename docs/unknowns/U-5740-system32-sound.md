---
system: arcade
component: "System 32 Sound bus and analog output"
question: "What do the two PCM markings, F1 reads, FM IRQ pins and cabinet outputs do on each revision?"
impact: medium
impact_note: "Sound upload, command acknowledgement and stereo balance depend on the wiring."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5740 — System 32 Sound bus and analog output

## Question

What do the two PCM markings, F1 reads, FM IRQ pins and cabinet outputs do on each
revision?

## Why it matters

Sound upload, command acknowledgement and stereo balance depend on the wiring.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 333–336, 899–965, 1003–1018, 2276–2291, 2608–2621] models an
echo and selected gains. [D2 2267–2270, 2568–2572] differs on acknowledge wiring. [R
279–292] permits playback reads where [W 38–42] describes FF on another board.

## How it could be settled

Probe Z80 acknowledge data, FM select and IRQ for each chip. Compare wave reads during stop
and play and F1 reads after bus changes. Measure single-source pulses on each speaker path.

## Current implementation choice

No driver yet. Use the RF5C68 interface with direct window reads and first FM IRQ. Compare
both vector cases. Keep F1 echo out of the model pending evidence.
