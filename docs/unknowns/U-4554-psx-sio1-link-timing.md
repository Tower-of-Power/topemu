---
system: psx
component: "Serial link (SIO1)"
question: "What are the cable propagation delay, RX bit-sampling phase, mid-byte CTS deassertion rule, TX invert scope, 32-bit RX FIFO pop count, and CPU SIO1 access timing relative to fetch waits?"
impact: medium
impact_note: "tight baud mismatches, break signalling, mid-frame RTS/CTS toggling, and sub-instruction link timing"
filed_from: "[PlayStation serial link cable](../../crates/top-psx/src/link.rs) (#2805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4554 — PlayStation SIO1 serial link edge timing

- **Question** — Between two consoles joined by an SCPH-1040 Link Cable,
  what is the exact wire propagation latency, on which system clock inside
  a bit period does SIO1 sample `RXD`, what happens if `CTS` drops while a
  frame is mid-shift, does `SIO_CTRL` bit 3 invert only idle and stop bits
  or the entire `TXD` output, how many entries does a 32-bit load from
  `SIO_RX_DATA` pop, and how does `SIO_MODE` stop-bit encoding `0` behave?
- **Why it matters** — Titles that run near the baud-tolerance limit,
  toggle `RTS` back-to-back between bytes, send break pulses, or use narrow
  vs. word FIFO reads can observe phase boundaries, framing errors, or
  byte ordering differences.
- **What the references say** — `psx-spx`, "Serial Interfaces (SIO)",
  documents the register layout, baud divider formula, 8-byte receive FIFO
  with 4-byte preview on `0x1F80_1050` (recommending 8-bit reads while
  noting 16-bit pops 1 and 32-bit pops 4 on the controller interface),
  overrun overwriting the newest entry, sticky parity/overrun/bad-stop
  flags, `SIO_STAT` bit 6 updating after the stop bit, `SIO_CTRL` bit 3
  inverting during inactivity and stop bits, `TXEN` latching / `TX_RDY1`
  timing notes, and `SIO_MODE` stop-bit encoding `0` as reserved. Note also
  that versions of `psx-spx` differ on `SIO_MODE` bit 5 parity polarity
  (`0 = Even, 1 = Odd` vs `0 = Odd, 1 = Even`). It does not measure
  console-to-console cable propagation, exact `RXD` sample phase, mid-byte
  `CTS` drop behaviour, or the exact cycle offset of a CPU register access
  inside an uncached instruction fetch.
- **How it could be settled** — Connect two SCPH-1000..9000 consoles with
  an SCPH-1040 cable and a logic analyser on `TXD`/`RXD`/`RTS`/`CTS`/
  `DTR`/`DSR`. Sweep `TXD` transitions across one bit period, drop `RTS`
  mid-byte, toggle `SIO_CTRL` bit 3 mid-frame, test `SIO_MODE` bit 5
  polarity and bits 7..6 = `00`, and issue 8/16/32-bit loads from
  `0x1F80_1050` with four bytes queued.
- **Current implementation choice** — The bench models one system clock
  (`33,868,800 Hz`) of causal wire delay (`ADR-0040` §2.7 C4). The receiver
  detects a low start level (requiring a high level first after a low stop
  bit), verifies the start bit at `clocks_per_bit / 2`, and samples data,
  parity, and stop bits every `clocks_per_bit` clocks (plus half a bit for
  1.5 stop bits). `SIO_MODE` bit 5 uses `0 = Even, 1 = Odd` (symmetric for
  console-to-console links) and stop-bit encoding `0` acts as 1 stop bit.
  Deasserting `CTS` mid-frame lets the shifting byte finish and stalls any
  waiting holding byte; `TX_RDY1` rises when the holding byte enters the
  shifter. `SIO_CTRL` bit 3 inverts `TXD` during idle and stop bits. Reads
  of `0x1F80_1050` return the 4-byte FIFO preview and pop one byte. On the
  linked bench, CPU accesses to `0x1F80_1050..0x1F80_105E` are evaluated at
  the instruction's start system clock so output drives never cross an
  exclusive bench cut.
