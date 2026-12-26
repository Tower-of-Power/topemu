---
system: tdo
component: "FMV cartridge, CL450 host interface"
question: "Which host word holds interrupt status, how deep is the command queue and when does the program service it?"
impact: medium
impact_note: "busy polling, interrupt delivery and playback command ordering"
filed_from: "[CL450 host interface](../../crates/top-cl450/src/lib.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3748 — CL450 host memory and command service

## Question

Which host word does the cartridge program reserve for interrupt status? How
many commands can it hold, and how many chip clocks elapse before it clears
the ready word, takes a command, executes it or publishes accumulated events?
What happens on a full queue, on a write past word 15, or if the host
acknowledges an interrupt out of order?

## Why it matters

The host polls for acceptance and can reuse the argument words as soon as the
program takes the command. A premature acknowledgement can also lose the next
interrupt.

## What the references say

[The cartridge spec](../specs/tdo/fmv-cartridge.md) §6, claims 10 and 13
(`official` for the standard program), gives the handshake, the distinction
between immediate and queued commands and the order for clearing an interrupt.
It does not specify those limits or latencies. U-3741 tracks the program
version and U-3745 tracks picture decoding time.

## How it could be settled

Check the host memory layout and queue limits for the matching program in
the CL450 manual, then trace consecutive command writes, polls and interrupt
acknowledgements against the chip clock on a cartridge.

## Current implementation choice

The standalone interface takes the status location and queue capacity as
inputs. Its caller supplies service events. Unsupported accesses and a lack
of queue space return model errors without acknowledging a command. No
machine uses those errors as bus responses. Before connecting the cartridge,
choose the layout from evidence and schedule service in guest clocks using
measured latencies or a documented bound.
