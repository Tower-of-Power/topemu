---
system: gg
component: "EXT port"
question: "What are the exact serial clock dividers, flag-clear edges, one-instruction enable delay, and simultaneous parallel/serial NMI behaviour?"
impact: medium
impact_note: link transfers
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0444 — Game Gear EXT timing and NMI

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

What are the exact serial clock dividers, flag-clear edges, one-instruction enable delay, and simultaneous parallel/serial NMI behaviour? What does disconnected hardware return on unassigned bits?

## Why it matters

Software can wait on TX-full, RX-ready and framing-error transitions or use PC6 as a separate interrupt source.

## What the references say

Sega specifies PC6 falling-edge NMI when configured as input with $02 bit 7 clear. Disable and re-enable to re-arm it. Serial receive NMI is enabled by $05 bit 3 and released by a read of $04. Sega instructs serial-NMI software to disable the parallel source. The p. 13 diagram connects two request latches to an inverted OR driving /NMI. PC6 sets the parallel latch and NINT resets it. Reception sets the serial latch and reading $04 resets it. A held request masks a new falling edge from the other source. Supplement B advises a dummy $04 read if startup finds the serial request pending. The diagram leaves coincident set/reset timing open. The $01 output latch is indeterminate. [Sega system control and supplement B](https://www.smspower.org/Development/GGOfficialDocs) (official). MacDonald lists $7F on the parallel port and $00 on the serial status port at startup. [Hardware notes §3](https://www.smspower.org/uploads/Development/smstech-20021112.txt) (single-source). MiSTer returns $38 with its link facility disabled. `ref: mister-sms@bb77fbd:rtl/io.vhd:496-505` (single-source).

Sega does not say what clears the framing-error flag ($05.D2). MAME, MiSTer and Gearsystem clear it together with receive-ready when $04 is read. `ref: mame@f8e4e45:src/devices/machine/sega_md_ioport.cpp:440-456`, `ref: mister-sms@bb77fbd:rtl/io.vhd:345-349`, `ref: gearsystem@090621c:src/GameGearIOPorts.cpp:553-562` (consensus). None cites a hardware capture.

They disagree on a bad stop bit. MAME stores the byte and sets both flags. MiSTer and Gearsystem set only the error flag and keep the previous byte.

## How it could be settled

Use a logic analyser between two GGs. Sweep baud selection, overwrite TX while full, and timestamp PC6, serial receive, status reads and NMI with and without a peer.

**Framing-error sweep.** Use an identified GG and a wire driver (a second GG in parallel mode or a microcontroller) on PC5. Record the board revision, RX wire, /NMI and CPU I/O strobes.

1. Seed a known good byte and consume it. Send a different byte with a low stop bit. Return the wire high and keep it idle.
2. Read $05, $04, $05, $04 and $05. The first $05 read shows how the bad stop is reported, the first $04 read shows whether the byte was stored, and the second $05 read shows whether D2 cleared.
3. Repeat with $05 reads only, to exclude clearing by a status read or by time.
4. Repeat with a good stop as the control, and with a good frame after an unread bad one.
5. Move the $04 read across the receive completion in single Z80 clocks, with a bad and with a good stop. Record D2, D1, the byte and /NMI for each offset.
6. Repeat steps 1 and 2 with $05.D3 clear and set, and at all four baud settings.

## Current implementation choice

On a linked pair the consuming $04 read clears ready, framing error and the serial request (system §5.3 rule 5 in `crates/top-sms/src/link.rs`). Use the §5.2 controls, EXT map and §3.2 preset. At rest an unlinked demo starts with $05 reading $00, with no pending events. Preserve the distinction between input pull-ups and output latch contents.
