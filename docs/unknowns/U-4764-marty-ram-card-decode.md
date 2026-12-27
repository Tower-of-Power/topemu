---
system: marty
component: "Memory"
question: "Which addresses does an aftermarket RAM card decode, with what waits and size byte?"
impact: medium
impact_note: "RAM probes and software that uses extended memory"
filed_from: "[Board specification, quirk 97](../../crates/top-marty/src/lib.rs) (#3206)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4764 — Marty RAM card address lines and timing

**Question** — Does a card respond continuously above 2 MiB, what does it
return at port `05E8h`, and does it share the board's row and refresh timing?

**Why it matters** — A memory test can distinguish an alias from a separate
bank. Firmware may also use the size byte to decide how far to probe.

**What the references say** — The [research note](../research/marty/README.md)
records agreement on a 4 MiB choice in two emulators. Geartowns at `c2fcd462`
models a single contiguous allocation and a card reporting total MiB
(`src/geartowns_core.cpp:2861-2862`, `src/system/system_control.cpp:165-170,333-335`,
`single-source`). Derek Pascarella's [report on an aftermarket
add-on](https://github.com/DerekPascarella/PuLiRuLa-ExpandedRAMPatchFMTownsMarty/blob/e46ebb1a24e5ca055af0629e79c22fe9bcc131df/README.md#L3)
mentions both 3 and 4 MB totals and different performance (`single-source`).
It gives no register trace or timing measurements. [U-4711](U-4711-marty-ram-expansion.md)
covers the separate question of a factory option.

**How it could be settled** — Record the card revision and jumper settings.
Read `05E8h` with and without the card. From a synthetic test in low memory,
save and restore distinct words either side of 2, 3 and 4 MiB and check for
aliases. Time the same sequential and alternating-row loops in each bank.

**Current implementation choice** — Follow the pinned Marty profile for the
optional 4 MiB total. Map the extra 2 MiB linearly with ordinary RAM waits and
return `04h` at the read-only port. The standard board leaves both open.
The reported 3 MiB variant awaits evidence of its mapping and size byte.
