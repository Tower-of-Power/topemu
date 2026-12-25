---
system: n64
component: Transfer Pak
question: "How does the NUS-019 Transfer Pak behave on non-standard power writes, status reset bits, address mirroring inside 0x8000..=0xBFFF, unmapped Game Boy bus ranges, and clocked Game Boy mappers?"
impact: low
impact_note: "edge cases of the Transfer Pak (NUS-019) register interface; standard software writes 0x84/0xFE to 0x8000, bank 0..=3 to 0xA000, access mode 0/1 to 0xB000, polls 0xB000, and accesses the Game Boy cartridge through 0xC000..=0xFFFF"
filed_from: "[top-joybus](../../crates/top-joybus/src/transfer_pak.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5198 — Transfer Pak edge cases

## What is known

The Transfer Pak (NUS-019) attaches to a Nintendo 64 controller connector and
exposes four register windows on the 16-bit pak bus (`TransferPakReference.md`,
`libdragon`, and N64brew wiki):

- `0x8000..=0x8FFF`: power control (`0x84` turns cartridge power on, `0xFE`
  turns cartridge power off).
- `0xA000..=0xAFFF`: 2-bit bank select (`0..=3`), choosing which 16 KiB slice
  of the Game Boy cartridge bus (`0x0000..=0xFFFF`) appears in
  `0xC000..=0xFFFF`.
- `0xB000..=0xBFFF`: access mode (bit 0) and status byte (`0x80` cartridge
  present, `0x40` no cartridge, `0x08` reset released, `0x04` resetting,
  `0x01` access mode).
- `0xC000..=0xFFFF`: 16 KiB window mapped to
  `(bank << 14) | (address & 0x3FFF)` on the Game Boy cartridge bus.

## What is not known

- Exact behaviour when a value other than `0x84` or `0xFE` is written to
  `0x8000..=0x8FFF` (power enable). Current code ignores unrecognized values
  and leaves the power state unchanged.
- Exact hardware timing and clearing condition for status bits `0x04`
  (resetting) and `0x08` (reset released) in `0xB000`. Current code sets
  `resetting` on power-on (`0x84`), returns `0x88 | 0x04` (plus bit 0 when
  access mode is enabled) on the first status read after power-on, and clears
  `resetting` on that read.
- Whether `0x9000..=0x9FFF` and offsets inside `0x8000..=0xBFFF` mirror the
  power, bank, and status registers or return open-bus/zero bytes, and whether
  a write samples the last byte, the first byte, or every byte of the 32-byte
  pak payload. Current code decodes `0x8000..=0x8FFF`, `0xA000..=0xAFFF`, and
  `0xB000..=0xBFFF`, returns `0x00` for `0x9000..=0x9FFF` and `0x0000..=0x7FFF`,
  and samples the last byte of the 32-byte write payload.
- Whether the bank register resets on power-off (`0xFE`) or cartridge swap, and
  what `0xC000..=0xFFFF` returns when power or access mode is off or no Game
  Boy cartridge is inserted. Current code resets `bank`, `access_mode`, and
  `resetting` on power-off and returns `0x00` when power, access mode, or the
  cartridge is absent.
- What voltage/pull-up value the Transfer Pak returns for unmapped Game Boy
  cartridge addresses (`0x8000..=0x9FFF` and `0xC000..=0xFFFF`). Current code
  returns `0xFF` on reads and ignores writes inside the `GbCartWindow` adapter.
- How cartridges requiring a live `PHI` clock or RTC ticking (for example
  Pocket Camera, MBC3+RTC, HuC3, TAMA5) behave while powered through the
  Transfer Pak. Current code does not tick `PHI` or RTC clocks while mounted.

## Current code path

`top_joybus::transfer_pak::TransferPak`, wired by
`top_machine_n64::plugs::Plugs` through `GbCartWindow` and `TransferPort`.

## How to settle

A test program running on a Nintendo 64 console with a Transfer Pak (NUS-019)
and a test cartridge, probing each register window, status transition, power
value, and unmapped range above.
