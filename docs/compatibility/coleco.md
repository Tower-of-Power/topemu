<!-- SPDX-License-Identifier: MPL-2.0 -->
# ColecoVision compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts ColecoVision cartridges with two Hand Controllers unless
a setting or a [catalogue entry](../../crates/top-content/data/coleco.toml)
selects another controller. The expansion and save tests use programs written
for this project. They do not establish retail game compatibility.

## What starts

- **Library and File → Open.** Cartridges appear under the **ColecoVision**
  (`CV`) sidebar row. `.col` files are recognised by name, and a file of
  another name when it starts with the cartridge header and no other system
  claims it.
- **Boards.** Plain cartridges, MegaCart boards and the bank-switched
  Activision board. Automatic selection looks up the SHA-1 of the whole
  cartridge, then falls back to its size and header position.
- **Console.** Choose the 60 Hz or 50 Hz console and its matching BIOS.
- **Super Game Module.** A catalogue requirement enables the module unless
  the console or game settings specify otherwise. Software can enable
  24 KiB of RAM, switch another 8 KiB in place of the BIOS and play the
  AY-3-8910 alongside the console sound chip.
- **Cartridge saves.** Automatic detection recognises a 64 KiB Activision
  board with a cartridge header. The header does not identify a save chip.
  Choose the matching 24C02, 24C08, 24C16 or 24C256 under **Cartridge board**
  in the game settings. Completed writes go to a raw `.sav` file for that
  cartridge. A file of the wrong size is never silently resized.
- **Reset.** **Reset** presses the console's button: the processor restarts,
  and the video chip and the sound chip keep their state.
- **Saved states.** A state includes pending EEPROM writes. Loading a file
  with different save data detaches that data from the cartridge save file.
- **Roller Controller.** Choose it under **Controllers** before launch.
  Mouse motion drives the ball. The unit occupies both ports and passes
  through the two hand controllers and their keypads.
- **Required controllers.** With no explicit setting, a matching entry
  selects the Roller Controller across both ports, two Super Action
  Controllers, or a steering wheel in port 1 and a hand controller in
  port 2 for shifting gears. The controls page without a cartridge shows
  the configured devices. Optional controller support leaves them alone.
- **Controls.** These are the defaults. The Controls page of the console and of
  each game changes them.

  | Hand Controller | Controller | Keys, player 1 | Keys, player 2 |
  | --- | --- | --- | --- |
  | Stick | D-pad | arrows | I J K L |
  | Left button | bottom face button | S | M |
  | Right button | right face button | D | full stop |

- **Keypad.** The keypad on the screen and these keyboard keys. A page to change
  them comes with a later step of
  [ADR-0067](../adr/0067-keypads-and-keyboards.md).

  | Keypad | Player 1 | Player 2 |
  | --- | --- | --- |
  | 0 to 9 | number row | numeric keypad |
  | `*` | `[` | numeric `*` |
  | `#` | `]` | numeric Enter |

  These are places on a US keyboard. The full stop is also the shortcut that
  advances one frame. Change that shortcut in the settings when the second
  player uses the keyboard.

## ROM image

The console's ROM is required and there is no replacement. Choose it in
**Settings → BIOS**, or put it in the BIOS folder under any name. A launch
without it is refused and names the missing image.

| Slot | Bytes | SHA-1 |
| --- | --- | --- |
| `coleco-bios` | 8,192 | `45bedc4cbdeac66c7df59e9e599195c778d86a92` |
| `coleco-pal-bios` | 8,192 | `160077afb139943725c634d6539898db59f33657` |

## Known limits

- The Roller Controller sends horizontal movement to port 1 and vertical
  movement to port 2. Its JOYSTICK switch behaviour is unverified (U-4011).
- The AY clock and gain (U-4002) and the EEPROM read bit (U-4006) still
  need hardware measurements.
- There is no cheat engine for this console.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the cartridge by SHA-1. Never attach a cartridge or console
ROM.
