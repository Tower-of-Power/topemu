<!-- SPDX-License-Identifier: 0BSD -->
# TopSound for Neo Geo AES / MVS Cartridge

Clean-room 0BSD runtime for playing a compiled `TopSound` subsong as a
standalone Neo Geo cartridge (`.neo` container or normalized region set):

- `cart.s`: 68000 P ROM program. Delegates VBlank to BIOS `SYSTEM_INT1`
  (`$C00438`) until `USER` (`$122`) runs, selects cartridge vectors/fix/M1
  (`Q1`/`Q5`), initializes the fix layer, starts the Z80 player (`CMD_START`
  `$20` -> `REPLY_READY` `$A0`), and sends `CMD_TICK` (`$21`) once per VBlank
  while kicking the hardware watchdog.
- `player.s`: Z80 M1 ROM player. Drives YM2610 FM1..FM4, SSG1..SSG3,
  ADPCM-A1..ADPCM-A6 and ADPCM-B from a 16 KiB banked stream mapped through
  NEO-ZMC window 3 (`$8000..$BFFF`, port `$0B`), pacing strobes 76 Z80
  T-states apart (152 YM2610 clocks).

Assemble with the pinned ngdevkit toolchain (`tools/build-ngdevkit-toolchain.sh`):

```sh
bash firmware/neogeo-sound/build-runtime.sh /path/to/output
```

## BIOS security block (U-2449)

`$0182` points to a 122-byte zero-filled hole at P offset `$10000`. No vendor
bytes exist in this repository or in exported `.neo` files. Booting on a real
MVS or AES BIOS requires filling that hole from the user's BIOS image at run
time in a private scratch copy (as `tools/neogeo_oracle.py` does).
