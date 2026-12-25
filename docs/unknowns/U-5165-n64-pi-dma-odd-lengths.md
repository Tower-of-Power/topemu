---
system: n64
component: Peripheral interface
question: "How many bytes does a peripheral-interface DMA really transfer when the length is odd or the main-memory address is misaligned, and what do the registers read afterwards?"
impact: medium
impact_note: "some titles start transfers with odd lengths; a wrong count corrupts the bytes after the buffer"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5165 — Peripheral interface DMA with odd lengths

## What is known

The direction from the cartridge bus to main memory is settled. A published test ROM (`n64_pi_dma_test`, commit `fea460b063f6f3069c67ff8c6c200455f2224db0`) carries console recordings of 64 memory addresses with 383 lengths each. The rules in the header of `crates/top-n64/src/pi.rs` reproduce all of them, registers included.

The recorded times fit 25 RCP cycles for each block beyond the bus words and addresses, to within a few cycles, because the recording processor polls the status.

Open: the direction from main memory to the cartridge bus, misaligned bus addresses, and the exact cycle at which each block starts.

## Current code path

`Pi::block` in `crates/top-n64/src/pi.rs`. The test `recorded_transfers` compares the hash of all recordings. Transfers towards the bus move whole blocks and round an odd length up.

## How to settle

The same test ROM idea for the other direction, with a writable cartridge memory, and a logic analyser on the cartridge bus for the block times.
