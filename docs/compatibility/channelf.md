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

Choose **Console** in the Channel F settings. The default is the original
NTSC console. System II (NTSC) requires SL90025. The other profiles accept
either first chip. Automatic selection prefers SL31253 on first-generation
boards and SL90025 on second-generation boards. An explicit file takes
precedence. PAL firmware assignments are provisional.

## Memory and recordings

- Channel F cartridges use RetroAchievements console 57. RAM codes use
  hexadecimal `address:byte` in the same address space. The 3850 scratchpad
  is `0000–003F`. For cartridge RAM add `0840` to the bus address, so
  `3040:05` writes `05` at `2800` on the chess board. On 2102 boards use
  `10840–10C3F` with values `00` or `01`. ROM and video writes are refused.
- Movies record both controllers and the console buttons. Replay selects
  the recorded model and checks the firmware, cartridge board and program.
  If the selected first chip differs, the desktop looks for the recorded
  revision in the BIOS folder. It leaves your settings unchanged. A recording
  started during play includes the starting state. In the input roll,
  select a device sample to edit its buttons and seek to a later field
  to see the effect.
- `top-bench channelf` measures a synthetic F8 drawing and tone loop
  without external firmware or a cartridge.

## Known limits

- System II and both PAL generations follow MAME timing pending measurements
  of the clocks and tone taps
  ([U-4080](../unknowns/U-4080-channelf-second-board-and-pal-timing.md)).
- A cartridge with its own memory needs the `.chf` format, which says so. A plain
  image is taken as program only.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the console, the build and the cartridge by SHA-1. Never attach a
cartridge or console ROM.
