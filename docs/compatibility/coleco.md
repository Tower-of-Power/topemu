<!-- SPDX-License-Identifier: MPL-2.0 -->
# ColecoVision compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

**The console starts from the desktop and shows its picture, but it takes no
input yet: no pad, key or mouse reaches the controllers.** The controls come
with the declared devices of
[ADR-0065](../adr/0065-controls-pointers-and-vibration.md).

No retail game has been run: the console's ROM was not available to this
project. The launch is proven with programs written for it and with the refusal
below, and nobody has listened to the sound.

## What starts

- **Library and File → Open.** Cartridges appear under the **ColecoVision**
  (`CV`) sidebar row. `.col` files are recognised by name, and a file of
  another name when it starts with the cartridge header and no other system
  claims it.
- **Boards.** Plain cartridges, MegaCart boards and the bank-switched
  Activision board, chosen by the size and the header of the file.
- **Console.** The 60 Hz console.
- **Reset.** **Reset** presses the console's button: the processor restarts,
  and the video chip and the sound chip keep their state.
- **Saved states.**

## ROM image

The console's ROM is required and there is no replacement. Choose it in
**Settings → BIOS**, or put it in the BIOS folder under any name. A launch
without it is refused and names the missing image.

| Slot | Bytes | SHA-1 |
| --- | --- | --- |
| `coleco-bios` | 8,192 | `45bedc4cbdeac66c7df59e9e599195c778d86a92` |

## Known limits

- Both controller ports hold a Hand Controller that nobody touches.
- The European 50 Hz console, the Super Game Module and the memory chip that
  some cartridges save to are not available from the desktop.
- There is no debugger or cheat engine for this console.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the cartridge by SHA-1. Never attach a cartridge or console
ROM.
