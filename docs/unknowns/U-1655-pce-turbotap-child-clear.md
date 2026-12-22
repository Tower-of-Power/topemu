---
system: pce
component: "CLR edges behind a TurboTap"
question: "Which levels does a TurboTap drive to unselected sockets, and which CLR rises does a mouse, turbo pad or Pad 6 behind it see?"
impact: medium
---
# U-1655 — CLR edges behind a TurboTap

## Question

Which SEL and CLR levels does a real TurboTap drive to the sockets it has not selected, and so which CLR rising edges does a mouse, a turbo pad or an Avenue Pad 6 behind it see?

## Why it matters

The mouse advances its packet and the Pad 6 changes phase on CLR rises. With unselected sockets held at SEL=1, CLR=1, a child's rise comes when the tap moves past it instead of when the console raises CLR. A mouse behind the tap would then return its packet one scan later than a mouse in the console socket. The first write after reset also gives every child one rise.

## What the references say

Mesen2 forwards the console levels to the selected child and drives 03 to the others, and has no mouse. The other references were not compared for this case. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Probe SEL and CLR on an unselected TurboTap socket during a full scan, and capture mouse reads through the tap on hardware.

## Current implementation choice

Follow board note 11: unselected sockets get 03.
