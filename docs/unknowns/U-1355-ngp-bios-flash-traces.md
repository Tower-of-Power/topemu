---
system: ngp
component: "BIOS flash calls"
question: "What command, status and return sequences do individual retail BIOS builds use?"
impact: medium
impact_note: may affect boot and saves on specific firmware revisions
---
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

## Evidence so far (CART1b, #1090)

The media-gated tests `stock_flash_save_mono` and `stock_flash_save_color` in `crates/top-core/src/ngp/tests/stock_save.rs` drive two retail games through a first-start save under the stock World BIOS images, with the baseline timing profile (every operation completes immediately). They are emulator results, not hardware traces, and every claim below holds for these builds only:

| BIOS (SHA-1) | `VECT_FLASHWRITE` / `FLASHALLERS` / `FLASHERS` entry | Game (SHA-1) | Calls on the first start | Durable change |
|---|---|---|---|---|
| `470781ddb614d4eca11e5a3d8a97be0e04314af6` (NGP, monochrome) | `$FF623C` / `$FF62A6` / `$FF62E6` | `30e8a0264922a050d3d674df4043c7d67ebde62b`, 1 MiB | 1 write, 2 block erases | chip 0 block 16, the first 8 KiB block of the 8 Mbit top split |
| `edc13192054a59be49c6d55f83b70e2510968e86` (NGPC, Color) | `$FF6FD8` / `$FF7042` / `$FF7082` | `0d137a2cac0a03ab55dfeb4dbaf3929477cfb5d0`, 1 MiB | 1 write, 3 block erases | chip 0 block 16 |

- Both games find no save in a pristine cartridge, erase their save area through the BIOS call and program it through the BIOS call. The tests assert that every flash mutation after field 1500 is issued by an instruction inside the BIOS image, that the entries to `VECT_FLASHWRITE` and `VECT_FLASHERS` are reached, and that no durable diff exists at field 1500. A boot from the resulting save makes no `VECT_FLASHWRITE` or erase-all call and leaves the arrays and the diff unchanged; the Color resume still enters `VECT_FLASHERS` once (below). Entries are counted as instruction fetches at the call-table targets, not as dispatched calls.
- Both games write block 16, the first 8 KiB block of the top split. The flash spec calls the second 8 KiB block the conventional save location and grants no protection by use, so this is a game choice, not a divergence.
- Trace observations, made by the author from an instruction trace of the Color run and not asserted by the committed tests: the Color BIOS programs a run of 128 bytes at chip 0 offset `$FDB80` (inside the 16 KiB block 18) during the game start, by programming `$AA` and then `$55` into each byte and waiting for the byte to read `$00`, and block 18 is erased afterwards. The first start makes three erase entries and the resume makes one. The tests assert only the entry counts and that the block 18 content ends equal to its base. On a 16 Mbit cartridge the same run is at `$1FDB80` (#4286). The BIOS chooses the poll by maker ID: `$98` waits for `$00` or DQ5 with no time limit after the `$55` program, the others have a bounded wait. The purpose of the sequence is not known; it may be a write test of the top block. The monochrome BIOS makes no such write in these runs.
- The runs name no failure status. Unsupported IDs, protected blocks, absent chips, zero-count requests and the protect call (`VECT_FLASHPROTECT`) are not exercised, and no second BIOS revision is covered.

Still open: hardware traces for any of the above, the purpose of the Color block 18 sequence, and every revision other than the two World images.

## Block numbers above the chip (#5455)

Disassembly of the World Color BIOS (`edc13192054a59be49c6d55f83b70e2510968e86`) shows that `VECT_FLASHERS` does not check RB3 against the chip. It reads the block start from a table chosen by `$6C58` or `$6C59`. The 4 Mbit table has 11 entries and the 8 Mbit table follows it, so on a 4 Mbit chip block 16 erases `$50000` and block 17 erases `$60000`, both with RA3 `$00`. This agrees with the change at `$50000` that was seen in an emulator run. The monochrome BIOS was not read for this.
