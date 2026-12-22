---
system: md
component: "MegaWiFi cartridge window"
question: "What is the register subdecode, peer interface and NOR descriptor?"
impact: medium
impact_note: "MegaWiFi homebrew"
---
# U-0266 — MegaWiFi cartridge window and NOR profile

- System: `md`
- Impact: **medium** — MegaWiFi homebrew uses the cartridge peripheral

## Question

Which byte lanes and register offsets qualify inside the window, which
bits are driven, and how are reads and writes handed to the network peer?
Which NOR descriptor belongs to each board revision?

## Why it matters

Homebrew accesses the network device through this aperture. The board
must preserve bus residue on any bits the peripheral leaves undriven.

## What the references say

[Cartridge spec B4](../../crates/top-cart/src/flash.rs)
identifies the `$A130C0–$A130CF` window and its pairing with NOR flash
(`single-source`). The spec leaves the peripheral protocol to a separate
spec and gives no subdecode or lane behavior.

## How it could be settled

Trace byte and word accesses across the whole window and its boundaries,
then document the cartridge-to-peer interface and identify the fitted NOR.

## Current implementation choice

The cartridge has no MegaWiFi profile. The window remains undriven on
ordinary boards.
