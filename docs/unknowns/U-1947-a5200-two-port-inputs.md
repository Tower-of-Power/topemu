---
system: a5200
component: "5200 two-port selector and absent inputs"
question: "What are the effective keypad/upper-trigger paths with CONSOL values 2 and 3, and what voltages and POT/TRIG outcomes do the unpopulated channels have?"
impact: low
impact_note: "the two missing jacks only"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1947 — 5200 two-port selector and absent inputs

## Question

What are the effective keypad/upper-trigger paths with CONSOL values 2 and 3, and what
voltages and POT/TRIG outcomes do the unpopulated channels have?

## Why it matters

Diagnostics and multiplayer games can read the extra signals even when only two jacks
are fitted.

## What the references say

Atari FD100127, June 1983 ECN #0036, pp. 1-1–1-2 describes the deleted jacks and parts.
The A.N.A.L.O.G. #16 update (February 1984) calls those channels and bit 1 of CONSOL
unused. The service manual's p. 3A-8 describes diagnostic readings that can appear in
additional port columns. MAME at 83e7f7b
(`src/mame/atari/atari400.cpp:965-984,2371-2379`) forces POT4–7 callbacks to zero.
Altirra 4.40 models four selectable ports and noncharging disconnected axes
(`src/Altirra/source/inputcontroller.cpp:976-1001`, `portmanager.cpp:204-225`,
`src/ATAudio/source/pokey.cpp:1248-1283`). Physical readings remain unknown.

## How it could be settled

Read keyboard return lines, POT4–7 and TRIG2/3 on an original two-port console while
scanning all four selector patterns with instrumented controllers in jacks 1 and 2.

## Current implementation choice

Expose only two jacks. Use bit 0 to select either attached keypad and upper trigger,
consistent with the period description of bit 1 as unused. Treat the absent axes as
disconnected, with POKEY owning the timeout behaviour. Keep absent triggers idle.
