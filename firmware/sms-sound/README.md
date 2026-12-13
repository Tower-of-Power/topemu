<!-- SPDX-License-Identifier: 0BSD -->
# TopSound for SMS, Game Gear and SG-1000

The native Z80 runtime plays port-write records clocked by VBlank. TopMusic
assembles and verifies the 0BSD player at build time, then exports a
cartridge with the selected subsong and its loop point.

Build the drivers with GNU Binutils 2.44 for `z80-elf` and `m68k-elf`:

```sh
bash firmware/sms-sound/build-runtime.sh /path/to/firmware-output
```

The runtime SHA-256 tracks the assembled player before cartridge
configuration and song packing. The driver contract describes its timing,
record format and the header checksum.
[TopSound driver](../../docs/specs/music/topsound-driver.md#sms-game-gear-and-sg-1000)
