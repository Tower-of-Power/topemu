---
system: a5200
component: "5200 Masterplay and Wico analog outputs"
question: "What exact POT levels, transients and fire/control mapping result at the console inputs for each accessory revision and switch position?"
impact: low
impact_note: "third-party controllers only"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1950 — 5200 Masterplay and Wico analog outputs

## Question

What exact POT levels, transients and fire/control mapping result at the console inputs
for each accessory revision and switch position?

## Why it matters

Digital stick adapters can prevent calibration or lose analog response in games that
expect a continuous axis.

## What the references say

The 1983 Wico operating instructions p. 6 document the analog stick and keypad Y harness
(official). Computer Entertainer Vol. 2 No. 11 p. 6 and the Digital Press FAQ §6.2
describe Masterplay keypad passthrough, digital stick and auxiliary switch input. No
bench traces were found.

## How it could be settled

Measure the console-facing POT lines and keypad/trigger returns under every switch
setting, digital axis transition and Wico deflection.

## Current implementation choice

Use the same board signals as a CX52, with analog Wico input and three axis positions
for digital input. Leave revision-specific transfer curves unspecified.

Wico and Masterplay are separate jack profiles in the machine identity. The three
digital positions are the CX52 guest values 0, 128 and 255 (1, 114 and 227 slow-scan
counts), and the Masterplay profile refuses any other value. These endpoints are a
TopEmu choice. The auxiliary fire button and the remote Start selection have no state in
the machine: the host maps them onto the fire levels and the keypad Start key. The host
helpers read two opposite digital directions held together as the centre.
