---
system: n64
component: Controller Pak
question: "How do third-party multi-bank Controller Paks handle bank-switch addresses above 0x8000, payload bytes, out-of-range banks, and disconnected A15?"
impact: low
impact_note: "affects multi-bank third-party paks and non-standard bank-switch writes; standard 32 KiB paks and SDK writes to 0x8000 with uniform bytes work identically"
filed_from: "[Controller Pak specification](../../crates/top-joybus/src/pak.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5182 — Multi-bank Controller Pak edge cases

## What is known

The N64brew wiki, page *Controller Pak* (revision `oldid=5635`, read 2026-12-25), documents three memory maps on the joybus accessory port:

- **OEM 32 KiB pak:** `0x0000..=0x7FFF` accesses the SRAM; reads of `0x8000..=0xFFFF` return 0 and writes are ignored.
- **Multi-bank pak (up to 62 banks of 32 KiB):** `0x0000..=0x7FFF` accesses the active 32 KiB bank; reads of `0x8000..=0xFFFF` return 0; writes in the upper half select the bank. The filesystem ID block (offset `0x20 + 0x1A`) records the bank count (up to 62).
- **Clone pak with address line A15 disconnected:** `0x8000..=0xFFFF` mirrors `0x0000..=0x7FFF`, so a bank-switch write to `0x8000` overwrites block `0x0000`.

## Divergences and open questions

- **Switch address range:** The wiki describes writes to `0x8000..=0xFFFF` as bank-switching. `ares` (`99a40a48677075c4b6b120ef69c656fe48fbed98`, `ares/n64/controller/gamepad/gamepad.cpp`) decodes bank switching only at `address == 0x8000`.
- **Selected payload byte:** A joybus pak write carries 32 bytes. `ares` takes the first byte of the payload (`data[0]`); the wiki states "the LSBs of the written word" without naming which of the 32 bytes a physical latch samples. Standard SDK writes repeat the bank byte across the block.
- **Out-of-range bank number:** The wiki notes that behaviour for a bank number at or above the pak's capacity is not fully investigated, and appears to mirror modulo the bank count (for example bank 5 on a 4-bank pak selecting bank 1). `ares` ignores writes where `requested >= bank_count`.
- **Power-on / reinsert bank:** Assumed to start at bank 0; not measured on third-party hardware.
- **A15-disconnected clone mode:** Not modelled here.

## Current code path

`crates/top-joybus/src/pak.rs` follows `ares` (`99a40a48677075c4b6b120ef69c656fe48fbed98`) as the reference emulator: bank switching happens at `address == 0x8000`, reads the first payload byte (`data[0]`), ignores bank numbers at or above the pak's bank count, and starts at bank 0.

## How to settle

Test real multi-bank third-party paks with a joybus harness writing distinct bytes across a 32-byte block to `0x8000`, `0x8020`, `0xC000`, and `0xFFE0`, and writing bank numbers beyond the physical capacity.
