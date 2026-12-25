<!-- SPDX-License-Identifier: MPL-2.0 -->
# Fairchild Channel F compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts the console with a cartridge or with an empty slot. The
released firmware (SL31253 with SL31254) runs with an empty slot: it draws its
prompt, sees each button of the console, and starts its two games. How the games
play has not been compared with a console. No released cartridge has been run.

## What starts

- **Library and File → Open.** Cartridges appear under the **Channel F** (`CHF`)
  sidebar row. `.chf` files are recognised by name, and a file of any name when
  it starts with the header of that format. Another `.bin` file opens after
  **Channel F** is chosen as its system.
- **The console's own games.** The firmware has two games, Tennis and Hockey,
  which run when no cartridge is in the slot. The library lists them as one
  title under the **Channel F** row. Without a library folder, All Games asks
  for one; choose the Channel F row.
- **Controls.** Both hand controllers (four directions, twist, pull and push)
  and the five buttons of the console.
- **Starting a game.** The firmware shows `G?` and waits for one of the four
  buttons on the console: Time (1), Mode (2), Hold (3) or Start (4). By default
  they are the keys A, W, R and Enter, or West, North, Back and Start on the
  first controller. The status bar names them until one was pressed and a hand
  controller moves after it. The mouse presses them, and Reset, in **Console
  controls** in the Game menu. With an empty slot, Time and Mode start the two
  games; after Hold or Start the firmware asks again.
- **Saved states** work. The empty slot has its own.

## ROM images

Both chips are required and there is no replacement. Choose them in
**Settings → BIOS**, or put them in the BIOS folder under any name. A launch
without them is refused and names each missing image.

| Slot | Bytes | Chip | SHA-1 |
| --- | --- | --- | --- |
| `channelf-1` | 1,024 | SL31253 | `81193965a374d77b99b4743d317824b53c3e3c78` |
| `channelf-1` | 1,024 | SL90025 | `759e2ed31fbde4a2d8daf8b9f3e0dffebc90dae2` |
| `channelf-2` | 1,024 | SL31254 | `8f70d1b74483ba3a37e86cf16c849d601a8c3d2c` |

Either image fits the first slot.

## Known limits

- Only the first American console is emulated. The timing of System II and of
  the PAL consoles is not known
  ([U-4080](../unknowns/U-4080-channelf-second-board-and-pal-timing.md)).
- A cartridge with its own memory needs the `.chf` format, which says so. A plain
  image is taken as program only.
- There is no debugger or cheat engine for this console.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the console, the build and the cartridge by SHA-1. Never attach a
cartridge or console ROM.
