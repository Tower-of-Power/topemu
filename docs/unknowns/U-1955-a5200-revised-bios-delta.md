---
system: a5200
component: "What C019156A changes"
question: "What does the revised monitor's region check refuse, and which addresses move?"
impact: low
impact_note: "the open BIOS follows C019156"
filed_from: "[open BIOS contract](../../firmware/a5200-open/README.md) (#469)"
---
# U-1955 — what C019156A changes

## Question

What exact condition makes the revised 5200 monitor refuse a cartridge, what does it do
then, and which fixed addresses move relative to C019156?

## Why it matters

The open BIOS implements C019156. A user who selects the revised behaviour, or a title
that tests for it, needs the differences.

## What the references say

The [Altirra Hardware Reference Manual](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf)
(2026-01-02, Appendix F.2) says a PAL check was added to block PAL-only titles and that it
shifts much of the startup code (`official` for identity, `single-source` for the effect).
[Buchholz's update](https://atarimuseum.ctrl-alt-rees.com/videogames/consoles/5200/conv_to_5200.html)
(A.N.A.L.O.G. #16) gives `$02` at `$BFE7` for PAL compatibility and `$00` otherwise
(`single-source`). Two cartridges, SHA-1 `c1a56a1fc51e09b1d8e93af40ddd7596847e6164` and
`9547c56e2951e1b3a713b0b99d3edb43c9d3cdd8`, use `$FD58` instead of `$FD42` when `$FD32` is
not `$E8`, a shift of 22 bytes at that point. The research corpus holds no C019156A image,
so its firmware was not analysed.

## How it could be settled

Analyse a C019156A image (SHA-1 `1d2a3f00109d75d2d79fecb565775eb95b7d04d5`) on the
research side, or run the two cartridges and the three reported failures against it.

## Current implementation choice

The open BIOS follows C019156: no region check and no moved addresses.
