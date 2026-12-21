# U-1849 — HSC against 52 KiB BankSet cartridges

- System: `a7800`
- Component: HSC and XM at $3000
- Impact: **low**

## Question

When a 52 KiB BankSet cartridge sits behind a HSC or XM, who drives `$3000–$3FFF` for the CPU and for MARIA, including with the XM's HSC ROM off?

## Why it matters

Such a game may read wrong graphics or code if the expansion hides its ROM.

## What the references say

- A7800@4dbf85ea `bankset.cpp:548–594` maps cart ROM at `$3000`; `a7800.cpp:1143–1184` installs handlers for the outer cartridge only, so the HSC or XM wins (`single-source`, low).
- MAME@492ba87b has no BankSet support at this address behind an expansion.

## How it could be settled

Read the expansion's address decode, or boot a 52 KiB BankSet test ROM through a real HSC and XM.

## Current implementation choice

The HSC ROM wins. Under an XM with the HSC ROM off the range reads `$FF`.
