---
system: ngp
component: "Pocket-to-Pocket cable"
question: "How do RTS, CTS, link sense and the UART start edge propagate between two powered Pockets and across reset or STOP?"
impact: medium
impact_note: "Peer detection, simultaneous transfers and clock changes"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1357 — Pocket-to-Pocket cable

**Question.** Does sense follow a cable contact, peer power or CTS? What
happens at coincident RTS and start edges, or if a peer changes gear,
resets or stops its clock mid-byte?

**Why it matters.** A title can probe for the other console before sending
anything. The Japanese editions of *Dive Alert* explicitly support this
cable. A false absence or a lost start can keep a game in a wait loop.

**What the references say.** The [SNK software and hardware
indices](../research/ngp-wireless-adapter.md#supported-games) identify
the cable, its five-pin connector and the two editions (official). The
[serial manual](../research/ngp-dreamcast-link.md#handheld-port-official)
specifies 19,200 bit/s, 8N1 and active-low RTS permission (official).
The [panel sources](../../crates/top-core/src/ngp/mod.rs#L155) suggest
low sense with a peer (single-source). They give no edge measurements.
See also U-1320 for gear dependence and the other accessories.

**How it could be settled.** Trace TX, RX, RTS, CTS and reads of $B1.2
on two consoles. Open one end, power down the peer, then repeat with
both running. Sweep RTS across the start of the second of two successive
bytes and change gear or reset between the first start and stop bits.
Compare an NGP and an NGPC at each end.

**Current implementation choice.** A fitted pair holds sense low and
crosses RTS to CTS. Both machines see the old pins on a tie. Matching
8N1 receivers begin on the same tick as TX and finish on their own
clocks. TX waits for a running clock. A disabled, unclocked or busy
receiver misses the start. Once the stop bit is sampled, the next start
can arrive before the receiver's last local timer tap. Once accepted,
a byte is not corrupted by a later sender reset. The model does not
simulate mismatched baud, framing errors or synchronous pins.
