---
system: arcade
component: "NSS RP5H01 security PROM"
question: "What are the exact RP5H01 polarity, bit order, simultaneous reset-release/clock-edge quirk and undumped Type-A/SMAS mappings?"
impact: medium
impact_note: "Affects authentication of authentic NSS cartridges without altering or hardcoding game checks."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6198 — NSS RP5H01 security PROM

## Question

What are the exact electrical polarity and bit order of the Ricoh `RP5H01`
serial 72-bit (64 + 8 dummy) PROM inside NSS cartridges, how does the IC
respond to a falling `/CLK` edge coinciding with `RESET` deassertion, and what
security PROM is fitted to `nss_smas` (`NO_DUMP`) and Type-A PCBs?

## Why it matters

Half of the NSS library fails the first BIOS PROM check if the simultaneous
reset-release + clock transition increments the address counter. Also,
`rp5h01.cpp` explicitly leaves polarity/bit-order uncertainty unresolved
against PlayChoice-10 and NSS dumps.

## What the references say

- `single-source` (MAME `rp5h01.cpp:7–15,103–153`, `nss.cpp:503–520,1084–1092`):
  describes 72 physical bits repeated in 7-bit mode via `0x57` mask (stored as
  16-byte overdump), notes `TODO` on polarity/bit order, bit-swaps and inverts
  each byte in `init_nss()`, and marks `nss_smas` `security.prm` as `NO_DUMP`.
  Checks `!m_old_reset && m_old_clock && !state`, ignoring clocks while reset
  was asserted on the prior write.
- `single-source` (`fullsnes.htm:23240–23285,23613–23615`): documents the
  glitch in the 1st PROM check (reset release coinciding with 1→0 clock must
  be ignored) and notes Type-A PCBs (`SMW`, `Super Tennis`, `Super Soccer`)
  may differ electrically from Type-B/C.

## How it could be settled

Read physical `RP5H01` chips from Type-A, Type-B and Type-C NSS cartridges
(including `nss_smas`) directly in a bench reader, sweeping `RESET`/`CLK`/
`TEST` transitions with controlled skew.

## Current implementation choice

No NSS driver yet. Never commit PROM byte tables or keys; implement the clean-
room `RP5H01` counter/gate interface reading user-supplied verified `security.prm`
media by hash, ignoring falling clock edges while reset was previously asserted.
