<!-- SPDX-License-Identifier: MPL-2.0 -->
# SegaScope 3-D on Master System

Turn on **3-D** in the desktop app under **Settings → Video** (global or
per game), or in the libretro frontend's **Core Options**. Under
**Glasses**, choose the pair you have. Wear the **red lens on your left eye**
for red/blue or red/cyan, or the **green lens on your left eye** for
green/magenta. Turn on the game's own 3-D option if offered. Some titles
always play in 3-D.

| Glasses | Left eye | Right eye |
| --- | --- | --- |
| Red/blue glasses (default) | Red | Blue. Green stays at zero. |
| Red/cyan glasses | Red | Green and blue |
| Green/magenta glasses | Green | Red and blue |

**3-D colour: Full colour** is the default and keeps each selected channel at
its original value. Try **Reduced colour** if saturated colours are hard to fuse. It uses
the left image's luma (0.299 × red + 0.587 × green + 0.114 × blue,
rounded to the nearest integer) in the left lens's channel. The weights come
from [ITU-R BT.601-7 §2.5.1](https://www.itu.int/rec/R-REC-BT.601-7-201103-I/en).
With red/blue, this puts the left image's brightness into red and keeps the
original right-eye blue. The right-eye channels work the same way in all three views.
**3-D** starts off and shows one full-colour eye picture, holding it until
that eye updates. This avoids the double-image flicker of alternating stereo
fields without glasses. Choose **Both eyes, alternating (flickers)** explicitly
to display every field. Anaglyph views intentionally contain offset coloured
images; use the matching glasses to see depth, or turn **3-D** off for a flat
picture. If the effect looks wrong or does not appear, try
**Swap eyes** next to the other 3-D options. It starts off and exchanges the
eye pictures sent to the lenses in each anaglyph mode. It also makes
**Left eye only** show the right-eye picture and **Right eye only** show the
left-eye picture. It changes presentation only; the emulated shutter polarity
remains unchanged while [U-0453](../unknowns/U-0453-sms-3d-glasses-and-rapid-fire-timing.md)
awaits better evidence.

## Games

Sega's *Let the Games Begin* catalogue lists six of the eight titles. The
full list includes *Out Run 3-D* and the hidden 3-D mode in *Line of Fire*.
In *Line of Fire*, hold buttons 1 and 2 as the game starts. *Missile Defense
3-D* also uses the Light Phaser. [Sega catalogue](https://www.smspower.org/Scans/Sega-Catalogue-LetTheGamesBegin-US?gallerypage=2) ·
[*Line of Fire* instructions](https://www.smspower.org/Cheats/LineOfFire-SMS)

The table lists titles we have verified using original retail images from the
No-Intro *Master System - Mark III* set. The SHA-256 values identify the
uncompressed cartridge data. The mode also works with other software that
supplies both eye pictures.

| Cartridge | SHA-256 |
| --- | --- |
| Blade Eagle 3-D (World) | `ce73fc27f2e26507154c0a41e53a4c17e000f8e713e856f3109fbaa7e8dd32cb` |
| Line of Fire (Europe, Brazil) (En) | `58d15abf8001d1394341373fbe06c824e64dc9ff3dd20dcc59c9872939a3f8fd` |
| Maze Hunter 3-D (USA, Europe, Brazil) (En) | `fb025b111a4a0946b895b3c4904d631492775c815d4a14422500cc49c6848062` |
| Maze Walker (Japan) (En) | `91cf162ea1ddfb226eea798c62c152b5e0226c23a005ebdbf0b834a3ed1dd684` |
| Missile Defense 3-D (USA, Europe, Brazil) (En) | `aa6603336aad6296d98fae4c693ea2a01136c3581c052ae039dbdd0b7a5ac20e` |
| OutRun 3-D (Europe, Brazil) (En) | `2f7da259301a0b878229f1ac04d8a0467f7f3da7f34000053260b0cf1975e8a6` |
| Poseidon Wars 3-D (USA, Europe, Brazil) (En) | `507d442b78c23e93d90ec029a8c16c36aa0e6960078d608d7aa7aced9e14b534` |
| Space Harrier 3-D (USA, Europe, Brazil) (En) | `85a24e994a5b79fb2d75eee82ce6f66de0783dd872dae09c5a09012dfdccc96b` |
| Space Harrier 3D (Japan) (En) | `41246cf4503a7d607f985941acfc7b976c94538c38e70971a035b36f07c963ca` |
| Zaxxon 3-D (World) | `4603df4c3b8ffb69f8cfa5555f1227ef2ca81863aa8cf48f7a899dfc26a87dac` |

## Frame history

Anaglyph uses the most recent complete picture for each eye. A field without
an eye tag, or without a matching opposite eye from the previous four
fields, shows the normal picture. Desktop screenshots use the composed
image shown on screen. Debugger frame stepping updates the pair when it
finishes a field.

With **3-D** off, the presenter holds the left-eye picture for up to four
fields. If that eye has not appeared recently, it shows the current picture
instead. This keeps software that writes the shutter's shared WRAM addresses
without producing stereo pictures from freezing. Swap eyes does not affect
this flat view.

The eye pair is temporary presentation data under [ADR-0005](../adr/0005-presentation-enhancement-integrity.md).
Settings follow the frontend's normal presentation preferences. Save-state
loads, frontend-reported rewind, and resets start a fresh pair. Positional
restores keep the pair when the libretro frontend reports run-ahead.
Speculative session runs show the normal field without updating the pair.
Native Master System sessions currently offer frame stepping and save states.
Rewind and run-ahead for this core are frontend features.
