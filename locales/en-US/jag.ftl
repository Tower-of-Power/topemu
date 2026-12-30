# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = This file is not for the Jaguar. { -product-name } expected a cartridge image (.j64, .jag or .rom) or an ABS, COFF or JagServer executable. If you know it is a Jaguar cartridge, choose its cartridge system and open it again.
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = { $size } MB cartridge, no boot header
# Context: Library table, list, grid and details badge: a cartridge image without its first 8 KiB, beside a whole image with the same title. Room: ~16 characters.
library-badge-no-boot-header = No boot header
# Context: Library row, a sentence for screen readers only.
library-row-no-boot-header = No boot header.
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = { $format } executable
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-open-boot = This cartridge file has no boot header, so the TopEmu boot ROM started it.
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-no-boot-rom = No Jaguar boot ROM was found, so the TopEmu boot ROM started this cartridge.
# Context: Launch-failure reason: a program file (ABS, COFF or JagServer) without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = This is a Jaguar program file, not a cartridge. It only starts from a development console's boot ROM, and none was found. Put { $newer } or { $older } in the BIOS folder: { $folder }. The boot ROM of a normal console cannot start it.
# Context: Launch-failure reason: the game's Boot ROM setting holds a name that this build does not have. $value is that name, not translated. Room: a paragraph.
jaguar-unknown-boot-rom = This version of { -product-name } does not know the Boot ROM setting “{ $value }”. Choose another Boot ROM in this game's settings.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Execution profile
    .help = Fastest uses less processing time. Accurate follows the hardware timing step by step. It is slower and is required for the timing debugger and integrity claims. Applies when the game is opened.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Accurate
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-jag-execution-profile-play = Fastest

# Context: An integrity claim was attempted while running the Fastest profile.
jaguar-claim-play = Integrity claims require the Accurate Jaguar profile.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = Slot { $slot } requires the Accurate Jaguar profile. Select Accurate and reopen the game.
# Context: A savestate needs the Fastest schedule. The slot is a number.
jaguar-state-requires-play = Slot { $slot } requires the Fastest Jaguar profile. Reopen the game with Fastest in a compatible build.

# Context: A timing debugger command requires the reference model.
jaguar-debugger-requires-exact = Select Accurate and reopen the game to use the Jaguar timing debugger.

# Context: A savestate requires the older build that created it. The slot is a number.
jaguar-state-requires-older-play = Slot { $slot } requires the earlier Jaguar build that created it.

## CD BIOS call trace

# Context: CD BIOS debugger heading for the current hardware used by the CD player and Virtual Light Machine.
debug-jag-player-live = CD player and VLM hardware · live
# Context: CD BIOS debugger heading for a snapshot taken when the named function began. $call is its name.
debug-jag-player-entry = Hardware on entry to { $call }
# Context: The CD mechanism reset line is asserted while the console continues to run.
debug-jag-player-reset = Drive held in reset
# Context: The CD drive is starting the disc motor.
debug-jag-player-spin-up = Spinning up
# Context: The CD drive is moving to a requested position.
debug-jag-player-seeking = Seeking
# Context: CD drive volume. $volume is the raw level, from 0 to 255.
debug-jag-player-volume = Volume { $volume }/255
# Context: Position from CD subchannel Q. $track and $index are numbers, $kind is audio or data, $relative and $absolute are times in minutes, seconds and frames.
debug-jag-player-position = Q · Track { $track } ({ $kind }) · Index { $index } · Track time { $relative } · Disc time { $absolute }
# Context: No trustworthy position frame in the staged Q subchannel during playback or pause.
debug-jag-player-no-position = No valid Q position

# Context: Title and menu item of the debugger panel that lists CD BIOS calls.
debug-jag-bios = CD BIOS calls
# Context: CD BIOS calls panel, explanation above the list. $3000 is a memory address.
debug-jag-bios-note = Calls that enter the jump table at $3000. Names follow the developer documentation; a program that puts its own code there also appears.
# Context: CD BIOS calls panel when nothing was recorded.
debug-jag-bios-empty = No call recorded yet. Run the game with this page open.
# Context: CD BIOS calls panel: names of the six list columns, in order. Ticks are time units.
debug-jag-bios-columns = Start tick · Returns to · Call · Arguments · Result · Duration in ticks
# Context: CD BIOS calls panel, duration column: the call has not returned.
debug-jag-bios-running = running
# Context: CD BIOS calls panel, duration column: a console reset ended the call.
debug-jag-bios-reset = reset
# Context: CD BIOS calls panel, duration column: the program left the call without returning from it.
debug-jag-bios-abandoned = never returned
# Context: CD BIOS calls panel: heading above the drive commands and sectors seen during the selected call. $call is a function name.
debug-jag-bios-traffic = Drive traffic during { $call }
# Context: CD BIOS calls panel, selected call: the raw version value found in memory at $3004. $word is a hexadecimal number.
debug-jag-bios-version = Version word at $3004: { $word }
# Context: CD BIOS calls panel, selected call: the drive did nothing in that time.
debug-jag-bios-no-traffic = No drive command, response or sector was recorded.
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-single = single speed
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-double = double speed
# Context: CD BIOS call argument: the drive reads audio, not data.
debug-jag-bios-audio = audio
# Context: CD BIOS call argument: the drive reads data, not audio.
debug-jag-bios-data = data
# Context: CD BIOS call argument: CD data is sent to Jerry, a chip.
debug-jag-bios-jerry-on = to Jerry
# Context: CD BIOS call argument: CD data is not sent to Jerry, a chip.
debug-jag-bios-jerry-off = not to Jerry
# Context: CD BIOS call argument: the call returns before the drive finishes.
debug-jag-bios-at-once = return at once
# Context: CD BIOS call argument: the call waits for the drive.
debug-jag-bios-wait = wait
# Context: CD BIOS call argument: move to the position without storing data.
debug-jag-bios-seek = seek only

# Context: Jaguar General tab, the circuit board the cartridge image is put on. Room: ~24 characters.
option-jag-cartridge-board = Cartridge board
    .help = Skunkboard needs firmware in Settings → BIOS. On the green screen press Up, or A and Up above 4 MB. GameDrive takes images up to 16 MB. Both boards can print to the debugger’s text console. The files and memory card choices load an optional .jag.zip named after the game’s save from the Saves folder. Use the text console to export changes or send Skunkboard input. Unavailable in Hardcore mode.
# Context: Cartridge board choice: the board games were sold on.
option-jag-cartridge-board-standard = Standard
# Context: Cartridge board choice: Skunkboard is a product name.
option-jag-cartridge-board-skunkboard = Skunkboard
# Context: Cartridge board choice: the Skunkboard, connected to a computer that shows the program's text. Room: ~32 characters.
option-jag-cartridge-board-skunkboard-console = Skunkboard with text console
# Context: Cartridge board choice: GameDrive is a product name.
option-jag-cartridge-board-gamedrive = GameDrive
# Context: Cartridge board choice with file and keyboard services enabled.
option-jag-cartridge-board-skunkboard-files = Skunkboard with files and input
# Context: Cartridge board choice with a virtual memory card inserted.
option-jag-cartridge-board-gamedrive-card = GameDrive with memory card
# Context: Text console button that saves a snapshot of all virtual files.
debug-jag-export = Export files as ZIP…
# Context: Skunkboard text field label with maximum line length.
debug-jag-input = Input (255 bytes)
# Context: Button to queue one line for the next Skunkboard input request.
debug-jag-send = Send line
# Context: Launch error for an invalid development cartridge ZIP at $path.
jaguar-host-invalid = Could not load { $path }. Use a ZIP with up to 32 files and 512 KiB of data. Names must be relative paths of up to 64 bytes.
# Context: Debugger button and window title: text a program sends through its development cartridge. Room: ~24 characters.
debug-jag-console = Text console
# Context: Debugger text console, checkbox that turns the console on.
debug-jag-console-capture = Capture text from the program
# Context: Debugger text console with no text yet.
debug-jag-console-waiting = Waiting for text from the program.
# Context: Launch-failure reason: a development board is chosen and Hardcore is on. $board is Skunkboard or GameDrive. Room: a paragraph.
jaguar-board-hardcore = A { $board } cartridge cannot run in RetroAchievements Hardcore mode. Turn Hardcore off or choose the Standard cartridge board.
# Context: BIOS settings row and launch-failure text: the Skunkboard development cartridge's own program. Room: ~32 characters.
settings-bios-slot-jag-skunkboard = Skunkboard firmware
# Context: BIOS settings row, description of the Skunkboard firmware. Room: one line.
jaguar-bios-skunkboard-detail = The program in the Skunkboard's flash. Optional, used by games set to that board.
# Context: Launch-failure reason: the Skunkboard is chosen without its firmware. $folder is a path. Room: a paragraph.
jaguar-need-skunkboard = This game is set to the Skunkboard, and no Skunkboard firmware was found. Choose it in Settings → BIOS or put it in the BIOS folder: { $folder }. You can also choose the Standard cartridge board.
