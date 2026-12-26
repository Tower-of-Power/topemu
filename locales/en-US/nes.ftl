# SPDX-License-Identifier: MPL-2.0
### NES / Famicom.

# Context: NES / Famicom Hardware mods tab, switch that shows the sprites past the hardware limit of eight on a picture line. Room: ~36 characters.
option-nes-sprite-limit-removal = Show more than 8 sprites per line
    .help = Draw the sprites the console drops, which reduces flicker (refused under integrity claims).
# Context: NES / Famicom sprite limit switch, the console's own behaviour. Room: ~16 characters.
option-nes-sprite-limit-removal-off = Off
# Context: NES / Famicom sprite limit switch, extra sprites shown. Room: ~16 characters.
option-nes-sprite-limit-removal-on = On

# Context: Launch failure for a raw NES image without a matching board record. Room: a paragraph.
error-nes-headerless = This NES cartridge needs an iNES, NES 2.0 or UNIF header or a known payload SHA-256 hash.
