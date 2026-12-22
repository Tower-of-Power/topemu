---
system: a2600
component: "Keypad"
question: "Is the ≈400 µs column settle wholly the RC circuit with a 4.7 kΩ idle resistance, and does any guest read inside it?"
impact: low
impact_note: keypad titles only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1452 — Keypad column settle time (≈400 µs) and idle-column resistance

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Is the Stella Programmer's Guide's ≈400 µs guest-side row-drive-to-read delay wholly explained by the INPT0–3 RC circuit (Stella: idle column ≈156 µs rise through 4.7 kΩ+R0; key-to-high-row ≈43 µs through the near-zero external path), or does real keypad hardware impose a different settle time? Does any known guest read columns inside the settle window?

## Why it matters

Keypad games (Star Raiders keypad, homebrew) scan rows and read columns immediately; a wrong settle model reads the previous row's column state.

## What the references say

Guide figure ≈400 µs quoted by Gopher2600 keypad.go, which does not emulate the delay (instantaneous column values). Stella instead routes columns through its RC model with a 4.7 kΩ internal resistance for idle columns (Keyboard.hxx) — single-source (Stella) for the mechanism and the resistance. MAME keypad reads columns instantaneously from the row register (keypad.cpp read_keys).

## How it could be settled

Hardware capture: test ROM driving each row and polling INPT0/1/4 per colour clock with each key pressed in turn; measure crossing times vs the RC prediction (~560 cc idle charge). Check known keypad games' poll spacing for reads inside the window.

## Current implementation choice

Model columns through the §3 RC circuit with Stella's 4.7 kΩ idle resistance meanwhile; no extra artificial delay (io.rs §5).
