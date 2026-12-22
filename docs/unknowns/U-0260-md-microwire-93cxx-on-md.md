---
system: md
component: "Cartridge serial EEPROM"
question: "Does any Mega Drive board fit a Microwire 93Cxx, and on which bits/window?"
impact: low
impact_note: "no known MD title needs it"
---
# U-0260 — Microwire 93Cxx on any Mega Drive board

- System: `md`
- Component: Cartridge serial EEPROM
- Impact: **low** — no shipped MD title is known to need it; a homebrew board that fits one would lose its save under an I²C-only model
- Source keys: Genesis-Plus-GX 93C46 Microwire machine and Master System / Game Gear board selection (`single-source`); Genesis-Plus-GX Mega Drive EEPROM database (`single-source`).

## Question

Does any Mega Drive cartridge board — licensed, unlicensed or homebrew — fit a Microwire 93Cxx serial EEPROM, and if so on which data bits and in which address window?

## Why it matters

The closed prior discussion draft specified a Microwire save for a Mega Drive board family. Re-verification for R131 found the complete device machine in the cited source but no Mega Drive board selecting it, so the merged spec records the machine without claiming an MD wiring. If a real MD board exists, its save needs the Microwire state machine, not the I²C one.

## What the references say

- **Genesis-Plus-GX device model** — a 93C46-class Microwire machine: data on D0, clock on D1, chip-select on D2, 64 words of 16 bits, write-enable gating erase and write (`single-source`).
- **Genesis-Plus-GX board selection** — that machine is installed only by Master System / Game Gear boards in the same source; the Mega Drive titles named by the draft use I²C J-Cart wiring in its database (`single-source`).
- **Other cores** — no Microwire board was found for Mega Drive in the ares or BlastEm trees read for R131 (`single-source` absence).

## How it could be settled

Inspect the save chip package marking on candidate boards (starting with the Codemasters family) and trace its clock, data and select pins to the data bus. A 93C46 marking with three-wire routing settles existence; an I²C marking settles the negative for that board.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
