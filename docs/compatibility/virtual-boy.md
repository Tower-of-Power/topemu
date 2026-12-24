<!-- SPDX-License-Identifier: MPL-2.0 -->
# Virtual Boy compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts Virtual Boy cartridges with picture, sound, both direction
pads and saves. **No retail game has been run**: the launch is proven with test
programs in the session only. Expect games that do not work.

## What starts

- **Library and File → Open.** `.vb` files appear under the **Virtual Boy**
  (`VB`) sidebar row. A `.bin` or `.rom` file opens after **Virtual Boy** is
  chosen as its system, because a cartridge image has no mark of its own.
- **Size.** A cartridge image is a power of two in bytes, from 1 KiB to 16 MiB.
  Any other size is refused.
- **Firmware.** The console has none.
- **Saves.** Every cartridge gets 8 KiB of battery RAM. Its file appears in the
  saves folder once a game writes to it.

## Controls

The controls cannot be changed in the settings yet: the pages come with a later
step of [ADR-0065](../adr/0065-controls-pointers-and-vibration.md).

| Virtual Boy controller | Controller |
| --- | --- |
| Left direction pad | D-pad |
| Right direction pad | right stick |
| A, B, L, R | the same buttons |
| Select, Start | the same buttons |

**The right direction pad has no keys on the keyboard yet**, so games that need
it need a controller.

## Picture

The console shows one picture to each eye. These settings are in **Settings →
Video** and apply at once, also while a game runs.

| Setting | Choices |
| --- | --- |
| 3-D picture | left eye only (default), right eye only, side by side, or for red/blue, red/cyan or green/magenta glasses |
| Swap eyes | off (default) or on |
| Picture color | red (default) or white; pictures for glasses do not use it |

With glasses, the red or green lens goes over your left eye.

## Known limits

- The link port behaves as if no cable were connected.
- There is no debugger, cheat engine or achievement support for this console.
- The [open questions](../unknowns/README.md) about the hardware are `U-4120` to
  `U-4135`.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the cartridge by SHA-1. Never attach a cartridge image.
