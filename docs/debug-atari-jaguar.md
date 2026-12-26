<!-- SPDX-License-Identifier: MPL-2.0 -->
# Jaguar development cartridge console

Choose **Cartridge board** in the game's settings before launching a
cartridge from the library. Development boards work in Exact and Play.
Hardcore mode excludes them.

| Board choice | Text console | Input and files |
| --- | --- | --- |
| Skunkboard | Disconnected | None |
| Skunkboard with text console | Output | Empty replies to input and file reads |
| Skunkboard with files and input | Output | Queued lines and one open file |
| GameDrive | GDBIOS text output | No card |
| GameDrive with memory card | GDBIOS text output | Virtual card with four file or directory handles |

For Skunkboard, choose the board firmware in **Settings → BIOS**. On the
green screen press Up, or A and Up for games larger than 4 MB.

## Send a line

Open **Text console** in the debugger. Type a line and press Enter or
**Send line** before the program requests it. Skunkboard takes one line at
a time, up to 255 bytes per line. You can queue four lines. A request with
an empty queue gets an empty line immediately. Pausing the game lets you
queue input before the program runs. Turning off text capture leaves input
and file transfers available.

## Exchange files

The two file options start with an empty store unless you put a ZIP in
your Saves folder before launch. Use the game's save name with the ending
`.jag.zip`. For example, both `Demo.sav` and `Demo.skunkboard.srm` use
`Demo.jag.zip`.

Use a regular ZIP file up to 1 MiB with stored or deflated entries, up
to 32 files and 512 KiB of uncompressed data in total. File names must
be unique relative UTF-8 paths of at most 64 bytes. GameDrive supports
subdirectories. Put Skunkboard files at the root because it uses only the
last part of a name.

The game works on an in-memory copy. Choose **Export files as ZIP…** in
the text console to save a snapshot before quitting. To start a new game
with those changes, use the exported ZIP as its launch archive.

Keep the original files for loading states and playing movies. Both check
the starting contents and board configuration. Movies record when each
line reaches the program and disable live input during playback. States
and movies can contain your files and typed lines.
