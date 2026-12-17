# U-1355 — BIOS flash calls

## Question

What transactions does each monochrome and Color BIOS issue at boot and in flash write, erase-all, block erase and protect? Which return codes and parameters apply to protected blocks, unsupported IDs, absent chips and zero-count requests?

## Why it matters

The BIOS decides which chip type and sector address to use and can reject a command path independently of whether that command works directly.

## What the references say

[The flash spec](../../crates/top-cart/src/ngp/mod.rs) records NGPC Dev Wiki calling conventions and its report of a block-erase discrepancy, MAME’s boot probe account, and the limited Mednafen and RACE HLE evidence. Those sources do not supply a bus trace for each original firmware.

## How it could be settled

Archive traces from both console models by BIOS SHA-1, with fitted and absent second chips. Exercise valid and invalid arguments in project-authored guest code and compare SWI entry, bus cycles, final array data and return registers. Use safely backed-up hardware for destructive operations.

## Current implementation choice

Execute original guest firmware atop the normal cartridge device. Leave unresolved call-specific behavior to firmware execution and trace verification.

CART1 (#335) verifies the shared byte interface with a project-authored routine in BIOS space that issues the unlock and program cycles, and with direct bus commands. BIOS-hash-pinned call traces need the private firmware and games and stay open.
