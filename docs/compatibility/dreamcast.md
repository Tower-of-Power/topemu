<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Dreamcast Compatibility

The Sega Dreamcast (`dc`, ADR-0060) uses the exact SH-4 interpreter (`top-sh7750`), Holly system chip (`top-holly`), software tile-based PowerVR2 renderer (`top-pvr2`, split across worker jobs under ADR-0068), AICA sound chip and ARM7DI (`top-aica`, `top-arm`), GD-ROM drive (`top-gdrom`), and Maple controller bus (`top-maple`).

## Requirements

- **Boot ROM:** 2 MiB image verified by SHA-1 (`dc-boot` in **Settings → BIOS**). Revision 1.01d (`8951d1bb219ab2ff8583033d2119c899cc81f18c`) is catalogued.
- **Disc images:** GD-ROM (`.gdi`, compressed `.chd`) and MIL-CD (`.cdi`).

## Current Status

- Boots retail boot ROM 1.01d through the swirl animation, audio jingle, date/time page (skipped automatically via the ADR-0069 clock witness), and main menu.
- Boots verified retail GD-ROM software (e.g., US CHD `991ba4a4b7eebdca178833e6daf380a23c67e28b`) past the licence screen and `GDCC_INIT` into rendered 3D game graphics.
- **Not yet implemented:** flash persistence to disk, VMU / Puru Puru / keyboard / mouse Maple peripherals, SH-4 recompiler, GPU renderer, and rewind history (26 MiB memory blocks wait for ADR-0071).
