<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3103 — Accumulator, flags and completion-frame count at the loader handoff

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

What accumulator value and which of the D and I flags does a game see at its first instruction after a real load, and does the value depend on the tape that was played?

## Why it matters

Some titles use the accumulator at entry as a random seed. A fast load that sets it to a constant, or to a value that varies with host state, can change a game's first random numbers or break determinism.

## What the references say

Starpath's notes list A as a seed for random numbers, X as $FF and Y as zero (note 20, \[17] "MEMORY", official, second-hand). Stella randomises A "as the real BIOS does" (`CartAR.cxx:399–403`, `CartAR.hxx:60–72`, \[5]; high that it is unspecified). A static reading of the NTSC BIOS gives X $FF and Y $00 (high), and shows A is a frame counter of the loader's completion screen. The loader keeps drawing that screen until it has gone five frames without recognising tape signal, so A follows the tape's trailing signal (medium, \[19]). The D flag is not changed by a multi-load entry and the I flag is set only by the power-on path (medium, \[19]). V is clear.

## How it could be settled

Run the real loader on synthesised tapes with different trailing silence (media-gated) and read A, D and I at the first fetch of $00FA. If A follows the trailing signal, the fast load can reproduce it from the synthesised waveform, or may treat it as a seed byte. Either is deterministic.

## Current implementation choice

Implemented in issue #1098. X is $FF, Y $00, S $FF and V clear. A first load sets I and clears D, as the power-on path does. A later load leaves D and I as the guest had them. N, Z and C are left to the stub's compare. A is a byte drawn from the session seed keyed by the position of the consumed load on the tape, so it is the same on every run of a session and differs between loads. The differential test prints the real accumulator next to it; no rule from the tape is implemented.
