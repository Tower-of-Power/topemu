---
system: md
component: "Flash cartridges"
question: "What command set and latency does each shipping PRO, MegaSD and other flash-cart firmware use?"
impact: medium
impact_note: "menus and CD pairing"
---
# U-0167 — Flash-cart command matrix and CD overlay timing

- System: `md`
- Component: Flash cartridges (PRO MD+, MegaSD, other FPGA carts)
- Impact: **medium** — in-game menus and CD pairing depend on command timing
- Source keys: mega-ed-pub@7064f45 `mdp.sv` (`official` for that reference); Genesis-Plus-GX `megasd.c` (`single-source`); Terraonion product page (`official` for product scope). The DEV manual fetch returned 502 during the original research.

## Question

What is the command set, latency and overflow rule for each shipping PRO, MegaSD and other flash-cart firmware, including CD overlay timing?

## Why it matters

The PRO reference overlay matches the published key `$CD54`, the `RATE` id, one pending command slot, and reset that clears the overlay. MegaSD's emulator model uses `BATE` and a different command set, and leaves file commands unsupported. The manufacturer manual was not readable. None of that is a measurement of a shipping FPGA.

## What the references say

- **mdp.sv** — word writes only, exact key compare, busy read `$FFFF`/`$0000`, one replacing pending slot (`official` for the reference design).
- **Genesis Plus GX MegaSD** — `BATE` id, command high bytes `$10–$1B` recognised, `$1C–$21` unsupported (`single-source`).
- **Shipping latency and the unread DEV manual** — `unknown`.

## How it could be settled

Execute one paired command probe on each supported board and record guest-visible timestamps. Diff the result against the reference profile. Treat a difference as a firmware profile, not as a correction of the reference.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

## 2026-12-09 MegaSD documentation update

The vendor's Rev. 2 DEV manual is now inspected in full; see
[`crates/top-cart/src/megasd.rs`](../../crates/top-cart/src/megasd.rs) for its source locator and
SHA-1. It specifies commands `$10–$21`, numeric BATE ID, word-only command
submission and **high-byte-zero** completion (`official`). This partially
settles the documented MegaSD command matrix; the older source survey above
is historical and must not override the vendor contract. Shipping timing,
overflow and reset remain open in [U-0531](U-0531-mdplus-identification-reset-errors.md)
and [U-0532](U-0532-mdplus-audio-timing-mix.md). No other vendor's behavior is
settled by this update.
