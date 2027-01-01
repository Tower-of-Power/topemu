---
system: arcade
component: "CPS-2 cipher watchdog"
question: "How long does the protected processor decipher without its watchdog instruction, and what does it return afterwards?"
impact: low
impact_note: "Only a program that stops running its own watchdog instruction can see it"
filed_from: "[CPS-2 cipher](../../crates/top-arcade-cps2/src/cipher.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5643 — CPS-2 cipher watchdog

## Question

How long does the protected processor decipher without its watchdog instruction, and what
does it return afterwards?

## Why it matters

Each configuration holds a 68000 instruction of up to three words. The processor must run it
every few seconds, or the decryption stops. A modified program without the instruction would
run here and stop on the board. The original programs must run it in time, as they do on it.

## What the references say

MAME at `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab` describes the watchdog in
`src/mame/capcom/cps2crypt.cpp:104-112`, with "every few seconds" as the only figure, and
names its three configuration words in `cps2.cpp:10924-10926`. It does not model the timeout.
JTCORES at `559abcd0394fe5dc089321dde3a4717b1f26e77c` loads the words in
`cores/cps2/hdl/jtcps2_keyload.v` and does not use them. Neither states the deadline, whether
the operands must match, or whether only a reset restores the cipher.

## How it could be settled

On a protected B-board, run a program that omits the instruction and toggles an output. Time
the last toggle after reset. Repeat with one wrong operand word, and with the instruction
restored after the stop.

## Current implementation choice

Never stop the decryption. Ignore the three words, but keep them in the identity of the
program with the rest of the configuration.
