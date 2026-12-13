<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0022 — XBAND disconnected modem status

- Status: active
- Affects: USA XBAND SHA-1 `f4d9c4e2b09f1cb9ba9137b5cdc4f5e92d8d8bd6` with a game fitted
- Component: XBAND cartridge modem decode
- Symptom without the hack: The late initialization at $206406 can wait indefinitely for D3 of $3BC1BD on the undriven bus.
- What the hack does: Drive D3 high at $3BC1BD and D7 low at $3BC197, on the odd byte lane. Other bits retain bus residue. D3 presents an empty modem transmit buffer. D7 presents no energy at the call-progress tone detector.
- Hardware evidence: The archived Genesis driver and Rockwell interface documentation identify both bits. The settled values agree with an empty transmitter and absence of dial tone. The hack holds them constant and leaves other bits to bus residue.
- Evidence that would settle the remaining approximation: Capture the timing, full bytes, lane drive and preceding modem writes after reset and in dial mode on a Genesis XBAND. Compare a disconnected jack and a line simulator.
- References: [Data-pump mapping and offline status](../../crates/top-cart/src/xband.rs) (behaviour note 7).
- Disable in the XBAND session’s hypothesis settings.
- prior discussion
