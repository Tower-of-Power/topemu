---
system: md
component: "I/O chip UART"
question: "Does the UART send 8N1 with bit 7 as written, is TX double-buffered, when does TFUL clear (also with SOUT off), and where does RX sample?"
impact: medium
impact_note: "serial homebrew; The Animals! needs TFUL to clear"
---
# U-0171 — I/O chip UART framing, holding register and receiver timing

- System: `md`
- Component: I/O chip serial mode (TxData / RxData / S-Ctrl)
- Impact: **medium** — modem, link-cable and serial-debug homebrew; one Mega CD title depends on TFUL behaviour
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On real I/O chips:

1. Does a frame carry eight data bits with bit 7 as written, framed as 8N1?
2. Is the transmitter double-buffered (a byte written while one is shifting waits for the next frame), or does a write replace or disturb the frame in flight?
3. When does TFUL clear, and does it clear with SOUT (serial out) disabled?
4. Where does the receiver sample: start qualification, sample point within each bit, framing-error rule, and the instant RRDY and RxData change?
5. What happens on overrun (a second frame before RxData is read), on malformed starts, on rate or mode changes mid-frame, and when status clear coincides with completion?

## Why it matters

Serial homebrew and the Mega Modem/XBAND class use the UART. The Animals! (Mega CD) writes TxData with serial out disabled and hangs if TFUL never clears. The only die-derived model is broken on exactly these points, so a core built from it would send wrong bytes and never receive.

## What the references say

- **Genesis Technical Overview 1.00 p. 75** — S-Ctrl fields, the four nominal rates and the RRDY/RERR/TFUL meanings. No frame format is given (`official`).
- **Nuked-MD FC1004 model** (`iochip.c`), checked in two independent harness runs (S43 author, R43 reviewer):
  - The bit periods are 1600/3200/6400/25600 VCLK (NTSC) and 1584/3168/6336/25344 (PAL), LSB first. TFUL clears one bit period after the start edge.
  - The transmitter always sends d7 as 1, so `$00` and `$80` give the same frame.
  - A write while TFUL is set replaces the staged byte. A write after TFUL clears produced no second frame, and at +8000 VCLK it altered the frame in flight.
  - The receive path never sets RRDY in loopback, and its shifter assembles bits MSB-first.
  - With SOUT clear, TFUL still clears after the normal delay.
  - This is `single-source`, and the TX bit-7 and RX behaviour are judged model defects.
- **BlastEm** (`io.c`) — 10-bit frames, fixed bit periods of 11186/22372/44744/178976 MCLK, a double-buffered transmitter, and RX ready cleared on read (`single-source`).
- **ares** — UART marked incomplete. TFUL is never set on write, so that The Animals! boots (`single-source`, compatibility lead).
- **Hargreaves mega-drive-serial-port** — real-hardware link to a PC USB-TTL UART at 4800 bit/s. ASCII transmit stream, interrupt-driven receive, and polled receive reported unreliable above 1200 bit/s. Evidence for ordinary 8N1 interoperation for bytes below `$80` only (`single-source`, hardware).
- **../../crates/top-io/src/lib.rs** and **docs/research/reviews/spec-io-review-opus.md** — full probe results.

## How it could be settled

Self-measuring ROM with TL looped to TR, plus an external logic analyser or a microcontroller UART. Transmit `$00`, `$80`, `$7F`, `$FF` and `$96` at all four rates in both regions, then decode the frame externally. Write TxData at timed offsets during a frame (before TFUL clears, after it clears, after the stop bit) and log the wire. Time TFUL with SOUT set and clear. Inject bytes from the microcontroller with shifted bit timing, short starts, low stops and back-to-back frames, and record RRDY/RERR/RxData. Run on a discrete-chip board and on an integrated one.

## Current implementation choice

`crates/top-io` (prior discussion, reviewed in R3f). No hack is registered.

- TX: FC1004 bit periods for both regions, 8N1 with bit 7 as written, LSB first. The first start edge is on the next bit clock of a free-running grid whose origin is `Config::uart_phase`. TFUL clears at the start edge (BlastEm double buffer), with SOUT set or clear. A write while TFUL is set replaces the staged byte. A frame in flight keeps the bit period it started with when BPS changes; a pending start is re-timed to the new rate.
- RX: no wire receiver. The composition delivers a decoded completion as `Event::Receive { data, error }` at its accepted time. It is deposited only while SIN is set; with SIN clear it is dropped (the event is still accepted). A second completion before RxData is read overwrites the byte and the error flag (no overrun flag). RxData reads clear RRDY and RERR on both byte lanes. TL looped to TR therefore does not receive. Each choice is pinned by a `crates/top-io/tests/spec_coverage.rs` test so that a measurement changes a visible test.

Spec interim (`../../crates/top-io/src/lib.rs`): FC1004 bit periods, 8N1 framing with bit 7 as written, BlastEm-style double buffer, and TFUL cleared after the transfer delay regardless of SOUT. Receive deposits a frame after 10 bit periods and sets RRDY (BlastEm). Tests covering any of this are tagged `single-source`.
