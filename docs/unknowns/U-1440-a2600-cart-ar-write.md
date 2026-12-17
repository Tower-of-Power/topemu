# U-1440 — Supercharger address transitions and tape gating

## Question

How do D7–D5 alter the calibrated write pulse, and what happens on repeated addresses, writes, or an audio read while BIOS ROM is out?

## Why it matters

An off-by-one write loses loaded data even when the real BIOS decodes a valid tape.

## What the references say

MAME c94e98d latches delay but uses five address transitions and unconditionally installs the tape read (src/devices/bus/vcs/scharger.cpp:95–218). The Cuttle Cart manual pp. 16, 19, 21 says the real BIOS sets a write pulse delay and describes the BIOS-mapped audio gate. These differ at the margins. Medium confidence.

## How it could be settled

Capture both RAM write enable and comparator output while replaying the same synthetic load with different delay settings, adjacent repeated addresses and both upper window selections.

## Current implementation choice

Use the MAME transition-count baseline and the documented BIOS-only audio gate.
