<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo 64 compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts Nintendo 64 cartridges with picture, sound, four controllers,
Controller Paks, Rumble Paks and saves. **No retail game and no boot ROM has been
run**: the launch is proven with test programs only. Expect games that do not
work, and expect them to be slow.

## What starts

- **Library and File → Open.** `.z64`, `.n64` and `.v64` files appear under the
  **Nintendo 64** (`N64`) sidebar row. Every byte order opens, whatever the name
  says: the first four bytes decide.
- **Firmware.** Most cartridges start without the console's boot ROM. Those
  whose lockout chip is a 6105 or 7105 need it, and are refused with the size and
  SHA-1 of the image that starts them. With the image in **Settings → BIOS**,
  every cartridge starts from it, as on the console.

  | Boot ROM | Bytes | SHA-1 |
  | --- | ---: | --- |
  | NTSC | 1,984 | `b7a0070cbe4b9bcaa08ec0b76b8c4955b2ae535a` |
  | PAL | 1,984 | `15c23c3b671a8828302603f30c81d464b24a7fb1` |
  | PAL-M | 1,984 | `a749c815e858a2487f4105022d23e7001ee6f0ec` |

- **Programs without a valid boot code** are refused. A console does not start
  them either.
- **Settings.** The video standard follows the region of the cartridge, and the
  Expansion Pak is in. Both can be changed for all games or for one.

## Saves

- **Cartridge.** Most cartridges do not say which save memory they have, and
  there is no table of games yet. If a game does not save, choose its memory in
  the game's own settings (**Cartridge save memory**) and start it again.
- **Controller Pak.** Each controller port has one of its own, shared by all
  games. The controller in port 1 starts with it plugged in.

## Controls

**Settings → Controls** changes them, for every game or for one. What is in each
port is in the Nintendo 64 settings and applies at once.

| Nintendo 64 controller | Controller |
| --- | --- |
| Stick | left stick |
| C buttons | right stick |
| Control Pad | D-pad |
| A, B, L, R, Start | the same buttons |
| Z | left trigger |

## Known limits

- Rewind, run-ahead and rollback are off: a state holds all of main memory.
- The reset button works only after a start from the boot ROM.
- The 64DD, the Transfer Pak, the voice unit and cartridge clocks are not
  emulated.
- There is no debugger, cheat engine or achievement support for this console.
- The [open questions](../unknowns/README.md) about the hardware are in the
  range `U-5100` to `U-5199`.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the cartridge by SHA-1. Never attach a cartridge image.
