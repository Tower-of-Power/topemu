# U-1437 — Tigervision 3F latch strobe

## Question

Which preceding address and signal edges determine when a physical 3F board latches bank data?

## Why it matters

Indexed dummy accesses and TIA mirrors can affect bank selection.

## What the references say

Stella d3b63f6 and MAME c94e98d qualify writes in $0000–003F (src/emucore/Cart3F.cxx:31–52; src/devices/bus/vcs/rom.cpp:385–405). Gopher2600 ad4c8d5 uses the preceding data on an A12 rising transition after A6 and A7 were low (hardware/memory/cartridge/mapper_tigervision.go:205–234). Stella remains the high-confidence emulation profile.

## How it could be settled

Probe PHI2 at the CPU and connector address/data while alternating reads, writes and mirrors with different next-cycle A12 states.

## Current implementation choice

Switch on writes in $0000–003F and include dummy writes.
