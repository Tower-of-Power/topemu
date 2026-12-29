---
system: dc
component: "SCIF rear serial link"
question: "What are the bit-level signal skew and hardware CTS2/RTS2 pacing requirements on the Dreamcast rear 3.3 V SCIF connector for external cables and link peers?"
impact: low
impact_note: "affects Coder's Cable consoles, console-to-console cables, and handheld link timing"
filed_from: "[SCIF serial connection point](../../crates/top-dc/src/serial.rs) (`BRD-09`, #2829)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5291 — SCIF serial link: connector timing and flow-control pacing

- **Question** — On the Dreamcast rear 3.3 V serial connector (`TxD2`, `RxD2`, `RTS2`, `CTS2`), what are the exact electrical pull states when unconnected, bit-level rise/fall skew across retail/third-party cables (Coder's Cable, console-to-console cable, and the Neo Geo Pocket link cable), and whether retail Dreamcast link menus depend on hardware `CTS2`/`RTS2` pacing or tolerate gapless byte-level hand-off?
- **Why it matters** — External serial peers (including the Neo Geo Pocket link cable documented in `docs/research/ngp-dreamcast-link.md`) can drop frames or overrun the `SCIF` receive FIFO if flow-control polarity or inter-byte timing differs from the console.
- **What the references say** — Renesas *SH7750 Hardware Manual* ch. 16 (*official*) specifies active-low `RTS2`/`CTS2` and idle-high `TxD2`/`RxD2` at the chip pins. Marcus Comstedt's Dreamcast serial adaptor notes (*single-source*) report 3.3 V CMOS levels and RTS/CTS usage on his PC adaptor. `docs/research/ngp-dreamcast-link.md` (*single-source* capture notes) notes that record gaps can cause timeouts on the handheld side, while leaving exact cable driver polarity and retail Dreamcast menu flow-control requirements open (alongside `U-1320` on the handheld side).
- **How it could be settled** — Logic-analyser captures across the rear serial jack while idle (unplugged), with a Coder's Cable, and during retail Neo Geo Pocket and console-to-console link exchanges.
- **Current implementation choice** — `top_dc::serial` models active-low `RTS2`/`CTS2` and idle-high `TxD2`/`RxD2` matching `top_sh7750::scif::Scif::new` (`EmptySerial` presents `CTS2` low and `RxD2` high so an unattached board keeps default power-on behaviour). Byte ordering and emulated-time `advance` hooks are deterministic; `Board::serial_exchange` pauses polled incoming delivery when host `RTS2` is high.
