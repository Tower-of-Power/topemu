---
system: md
component: "Mega Net UART decode"
question: "Which address lines select the Mega Net UART, what do the even bytes and `$200010–$3FFFFF` return, and which UART part and crystal are fitted?"
impact: low
impact_note: one cartridge
filed_from: "Mega Net spec (meganet.md) on 2026-12-10"
---
# U-0590 — Mega Net UART address decode

- System: `md`
- Component: Tec Toy Mega Net cartridge (`Mapper::MegaNet`)
- Impact: **low** — one cartridge; the program only touches the decoded registers
- Source keys: MN1 ([`crates/top-cart/src/meganet.rs`](../../crates/top-cart/src/meganet.rs)); confidence per `docs/process/CLEAN-ROOM.md`.

## Question

Which address lines select the UART on the Mega Net board? Do the registers repeat
through `$200000–$3FFFFF`, and what do the even bytes and the space past `$20000F`
return? Is the ROM mirrored anywhere above its 256 KiB? Which UART part and which
crystal are fitted (the divisor 48 gives 2400 bit/s only with 1.8432 MHz)?

## Why it matters

Only for software other than the cartridge's own program, or for an exact open-bus
value. The program reads and writes only the odd bytes `$200001–$20000D` (MN1 §1).

## What the references say

- **MN1 §1** (`single-source`, code reading): every UART access in the program is at
  `$200001`–`$20000D`, odd bytes, stride 2. Nothing else in `$200000–$3FFFFF` is
  referenced. The crystal is not visible from the code (MN1 open question 3).
- No board photo, schematic or other implementation was found. Inspected: MN1 and the
  owner's `meganet-server` README.

## How it could be settled

A photo or trace of the board (UART part, crystal, decoder), or a test cartridge run
on a real Mega Net that reads `$200000–$3FFFFF` at several strides and both lanes.

## Current implementation choice

The UART decodes `$200001–$20000F` (odd bytes, A1–A3 select the register). Even bytes
and `$200010–$3FFFFF` are undriven. ROM below `$200000` is linear and not mirrored.
No hack is registered: this is the minimum the program needs, not a guess at extra
behaviour.
