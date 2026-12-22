---
system: ngp
component: "Z80 signal acknowledgement"
question: "Which OUT addresses release IRQ and INT5 and can a repeated $C000 write retrigger without OUT?"
impact: high
impact_note: audio handshakes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1319 · Z80 signal acknowledgement

**Question.** Which OUT addresses release IRQ and INT5 and can a repeated $C000 write
retrigger without OUT?

**Why it matters.** High — audio handshakes.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
[2] requires low byte $FF and lowers both lines. [3] decodes any OUT and questions
INT5 release. [5] clears IRQ on any OUT and posts INT5 per write. [6] also signals
per write. [5] and [6] tie sound interrupts to T3 events.

**How it could be settled.** Count INT5 deliveries for pairs of writes separated by
no OUT, OUT $00, $FF and $12FF. Repeat with TO3 low, high and toggling, and sample
pending before CPU acknowledge. Test BA while stopped and repeated B9 enables
separately.

**Current implementation choice.** Spec only. Single-source (ares) [2] for low-byte
$FF, independent pending and wire state, TO3 rising latch, reset on enable and
coalesced NMI.

See also [U-1328](U-1328-ngp-sound-interrupt-latches.md).
