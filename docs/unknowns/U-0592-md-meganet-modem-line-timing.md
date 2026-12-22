---
system: md
component: "Mega Net modem (HLE)"
question: "Does anything depend on 2400 bit/s pacing, and which result codes and hang-up behaviour did the real modem have?"
impact: low
impact_note: the session works without them
filed_from: "Mega Net spec (meganet.md) on 2026-12-10"
---
# U-0592 — Mega Net modem line timing and result codes

- System: `md`
- Component: Mega Net host modem (`top-runtime::meganet`, high-level emulation)
- Impact: **low** — the cartridge program works without these; other uses might not
- Source keys: MN1 ([`crates/top-cart/src/meganet.rs`](../../crates/top-cart/src/meganet.rs)).

## Question

1. Bytes cross the UART only at field boundaries, without 2400 bit/s pacing. Does
   anything in the program depend on bytes arriving between its own transmissions?
2. What did the production modem answer to `+++` without a guard time, and did it send
   `1` or `10` for CONNECT? Which chipset accepts `%L3L3`?
3. What did the real modem do when the remote side hung up in data mode?

## Why it matters

1. The training step sends DLE up to 10 times, checking for a byte after each one, then
   NUL up to 300 times (MN1 §3 step 6). At 2400 bit/s the server's ACK arrives after a
   few DLEs. Here no byte can arrive inside a field, so the whole burst is sent first.
   The server ignores the surplus (MN1 §3), so the session still works, but the wire
   traffic differs.
2. A result code the program does not expect would end the session with code `B`.
3. Only the program's own timeouts are modelled.

## What the references say

- **MN1 §1** (`single-source`): DR is checked before every receive and TEMT before
  every send; an emulator "should pace received bytes at the line rate", but the
  program polls, so a small queue is harmless.
- **MN1 §2.1, §2.4, §10** (`single-source`): numeric results (`V0`), `1` and `10` pass,
  `+++` is sent with no guard time, NO CARRIER is never looked for in data mode.
- The modem chipset is unidentified (MN1 open question 3).

## How it could be settled

Line captures from a real Mega Net, or identifying the modem chipset and its manual.

## Current implementation choice

No pacing; both queues hold 1024 bytes and a full transmit queue clears THRE/TEMT.
CONNECT is `1\r`. `+++` followed by CR escapes and answers `0\r`. A server hang-up stops
delivery silently and drops guest bytes until `+++\r`. Pacing in emulated time can be
added later without changing the host interface.
