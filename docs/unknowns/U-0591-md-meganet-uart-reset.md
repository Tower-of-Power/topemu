---
system: md
component: "Mega Net UART reset"
question: "Is the UART reset wired to the slot reset, and what does it hold at power-on?"
impact: low
impact_note: the program initialises it
filed_from: "Mega Net spec (meganet.md) on 2026-12-10"
---
# U-0591 — Mega Net UART power-on and reset state

- System: `md`
- Component: Tec Toy Mega Net cartridge (`Mapper::MegaNet`)
- Impact: **low** — the program initialises every register it uses
- Source keys: MN1 ([`crates/top-cart/src/meganet.rs`](../../crates/top-cart/src/meganet.rs)).

## Question

Is the UART's master-reset pin wired to the cartridge-slot reset? What do its
registers hold at power-on, and what does a console reset clear?

## Why it matters

The program runs its UART init (`$97C8`) before every modem command batch (MN1 §1),
so neither value is observable to it. A different program, or a reset in the middle
of a session, could see the difference.

## What the references say

- **MN1 §1** (`single-source`): the init writes LCR, DLL, DLM, IER and MCR and drains
  RBR with 256 reads before each batch. Nothing about reset wiring is visible.
- An 8250-class part clears IER, LCR and MCR on master reset; that is the generic part,
  not this board (`unknown` for the board).

## How it could be settled

A board trace, or a test program that writes SCR/LCR, presses reset, and reads them back.

## Current implementation choice

Power-on: every register reads 0 except IIR (`$01`) and LSR (`$60`). Console reset
leaves the UART registers and both byte queues unchanged.
