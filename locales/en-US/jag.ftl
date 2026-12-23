# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = This file is not for the Jaguar. { -product-name } expected a cartridge image (.j64, .jag or .rom) or an ABS, COFF or JagServer executable. If you know it is a Jaguar cartridge, choose its cartridge system and open it again.
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = { $size } MB cartridge, no boot header
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = { $format } executable
# Context: Launch-failure reason: an executable or headerless image without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = This file only starts from a Jaguar development boot ROM, and none was found. Put { $newer } or { $older } in the BIOS folder: { $folder }. The normal console boot ROM cannot start it.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Execution profile
    .help = Play is faster and is the right choice for playing. Exact follows the hardware timing step by step: it is much slower, and the timing debugger and integrity claims need it. Applies when the game is opened.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Exact
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-play = Play

# Context: An integrity claim was attempted while running the Play profile.
jaguar-claim-play = Integrity claims require the Exact Jaguar profile.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = Slot { $slot } requires the Exact Jaguar profile. Select Exact and reopen the game.
# Context: A savestate needs the Play schedule. The slot is a number.
jaguar-state-requires-play = Slot { $slot } requires the Play Jaguar profile. Select Play and reopen the game.

# Context: A timing debugger command was refused in the Play profile.
jaguar-debugger-requires-exact = Jaguar Play uses batched timing. Select Exact and reopen the game to use timing controls.

# Context: A savestate requires the older Play build that created it. The slot is a number.
jaguar-state-requires-older-play = Slot { $slot } requires the earlier Jaguar Play build that saved it.
