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
