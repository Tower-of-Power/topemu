---
system: arcade
component: "CIC-NUS-5101 lockout chip"
question: "What are the verified 8-bit seed, expected 48-bit IPL3 checksum, and 15-byte challenge response algorithm of CIC-NUS-5101?"
impact: high
impact_note: "blocks full PIF boot handshake and direct-boot CIC verification"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6116 — CIC-NUS-5101 seed, checksum, and challenge

## Question

What are the hardware-verified seed byte, expected 48-bit IPL3 checksum, and
15-byte challenge response (bit inversion like 6102 vs custom transform like
6105) implemented by the Aleck 64 `CIC-NUS-5101` lockout chip?

## Why it matters

`top-n64/src/pif.rs` and `top-n64/src/cic.rs` currently model only retail
`6101..6106` / `7101..7106` variants. Booting unmodified Aleck 64 images
through either full PIF boot or direct boot requires `CIC-NUS-5101` parameters.

## What the references say

- **N64brew wiki, *CIC-NUS*** (`consensus` for existence) identifies `5101` as
  the Aleck 64 arcade CIC variant, without listing its seed or checksum on the
  summary line cited in `docs/research/n64/hardware.md`.
- **Community tooling and flashcart documentation** (`single-source`:
  `sc64deployer`, `ipl3checksum`, SummerCart64 notes) report a seed value of
  `0xAC`.
- The expected 48-bit checksum value and whether `5101` implements a custom
  challenge transform were not verified from primary sources in this session.

## How it could be settled

Verify `CIC-NUS-5101` seed, checksum, and challenge response via hardware
logic capture on a real Aleck 64 cartridge, or cross-check against `PifChecksum`,
`ares`, and `n64brew` at pinned revisions.

## Current implementation choice

No driver yet. Keep `top-n64`'s `Cic` enum unchanged until verified, and plan
a parameterized CIC profile hook in `top-arcade-aleck64`.
