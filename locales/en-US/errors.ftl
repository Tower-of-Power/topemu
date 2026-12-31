# SPDX-License-Identifier: MPL-2.0
### Errors shown to the player. Keep the technical detail ($detail) as the
### system reported it; translate only the sentence around it. Paths, file
### formats and console names arrive as they are and stay so.

# Context: Dialog line when a game file cannot be opened; $detail is the system's error text. Room: a paragraph.
error-open-game = Could not open the game. { $detail }
# Context: Dialog line when the settings file cannot be saved; $detail is the system's error text. Room: a paragraph.
error-save-settings = Could not save the settings. { $detail }

## Launch-failure dialog (UX-B3): its title, buttons and notes. The lines
## below come from typed failures and are worded again on every frame, so
## a language switch reaches an open dialog.

# Context: Launch-failure dialog title; $game is the game's title. Room: one line.
error-launch-title = “{ $game }” did not start
# Context: Launch-failure dialog title when the library entry no longer names a game. Room: one line.
error-launch-title-unknown = The game did not start
# Context: Launch-failure dialog, note under the reason when the disc can be started as Mega CD instead. Room: one line.
error-mega-cd-retry-note = Starting as Mega CD also saves it as the system for this disc or playlist.
# Context: Launch-failure dialog button: start the refused disc as a Mega CD disc. Room: ~20 characters.
error-action-start-mega-cd = Start as Mega CD
# Context: Launch-failure dialog button: open the game's settings at its cartridge board menu. Room: ~28 characters.
error-action-choose-board = Choose a cartridge board…
# Context: Launch-failure dialog button: open the game's settings at its cartridge system menu. Room: ~28 characters.
error-action-choose-system = Choose a cartridge system…
# Context: Launch-failure dialog button: open the BIOS settings page. Room: ~24 characters.
error-action-open-bios = Open BIOS settings
# Context: Launch-failure line for one Game Gear of a linked pair; $seat is "Game Gear A" or "Game Gear B", $message the reason (already translated). Room: a paragraph.
error-seat-could-not-start = { $seat } could not start. { $message }

## Why a game did not start: the library, the loader's preparation and the
## desktop's bookkeeping.

# Context: Launch-failure reason: the library entry has no file any more. Room: a paragraph.
error-not-in-library = This game is no longer in the library. Choose Refresh library, then open it again.
# Context: Launch-failure reason: the background loader could not be started. Room: a paragraph.
error-queue-failed = { -product-name } could not start loading this game. Open it again; if this keeps happening, restart { -product-name }.
# Context: Launch-failure reason: the background loader crashed. Room: a paragraph.
error-worker-stopped = This file could not be loaded: { -product-name } hit an internal error while reading it. Please report it with the diagnostic log.
# Context: Launch-failure reason: a step before the start failed. $step selects it; $path is the disc description file for attach-disc. Room: a paragraph.
error-launch-setup = { -product-name } could not { $step ->
        [mega-cd-system] save Mega CD as this disc's system
        [mega-cd-pairing] save the Mega CD pairing
        [attach-disc] attach { $path }
        [megasd-firmware] use this game's MegaSD firmware setting
       *[mdplus-pack] save the MD+ pack choice
    }, so the game was not started. Check that the game's files can be read and that { -product-name }'s settings folder can be written to, then try again.
# Context: Launch-failure reason: settings changed during loading. Room: a paragraph.
error-settings-changed = Settings changed while this game was loading, so it was not started. Open it again to start it with the new settings.
# Context: Launch-failure reason: a data folder moved during loading. Room: a paragraph.
error-data-folders-changed = A data folder changed while this game was loading, so it was not started. Open it again.
# Context: Launch-failure reason when nothing more specific is known. Room: a paragraph.
error-could-not-start = { -product-name } could not start this game.
# Context: Launch-failure reason: the running game's save could not be written, so the new file was not opened; $folder is the save folder. Room: a paragraph.
error-save-kept = The running game's progress could not be saved, so that game is still running and this file was not opened. Check that this folder can be written to, then open the file again: { $folder }

## The file itself.

# Context: Launch-failure reason: the file is gone (the dialog offers Locate file… and Remove from library). Room: a paragraph.
error-file-missing = The file is no longer there. It may have been moved or renamed.
# Context: Launch-failure reason: the system refuses to let the app read the file. Room: a paragraph.
error-permission-denied = { -product-name } is not allowed to read this file. Check its permissions.
# Context: Launch-failure reason: a folder was opened as a game. Room: a paragraph.
error-folder = This is a folder. Add it to the library in Settings → Game list.
# Context: Launch-failure reason: any other read failure. Room: a paragraph.
error-unreadable = The file could not be read.
# Context: Launch-failure reason: the file has no bytes. Room: a paragraph.
error-empty-file = The file is empty. It may not have finished copying: copy it again.
# Context: Launch-failure reason: the file is not a Mega Drive cartridge. Room: a paragraph.
error-not-cartridge = This file is not a Mega Drive cartridge.
# Context: Launch-failure reason: the file is a console's firmware (BIOS), not a game. Room: a paragraph.
error-firmware-file = This file is console firmware.
# Context: Launch-failure reason: an archive; $format is its format's name, such as ZIP or 7z. Room: a paragraph.
error-archive = This is a { $format } archive. { -product-name } cannot open this format: extract the cartridge from it, then open that file.
# Context: Launch-failure reason: a Mega CD disc opened alone. Room: a paragraph.
error-mega-cd-disc = This is a Mega CD disc. Standalone Mega CD boot is unsupported. Open the companion cartridge to use a soundtrack.
# Context: Launch-failure reason: a disc description file; $format is its type, such as cue or CHD. Room: a paragraph.
error-disc-file = This is a disc file ({ $format }). Standalone Mega CD boot is unsupported. Open the companion cartridge to use a soundtrack.
# Context: Launch-failure reason: a 32X cartridge opened as a Mega Drive one. Room: a paragraph.
error-needs-32x = This cartridge requires the 32X adapter. Select automatic cartridge system detection.
# Context: Launch-failure reason: another console's image; $system is that console's name. Room: a paragraph.
error-other-system = This is a { $system } image. This build runs Mega Drive, 32X, Master System, Game Gear, SG-1000 and SC-3000 cartridges.
# Context: Launch-failure reason: the cartridge fits two systems; $first and $second are their names. Room: a paragraph.
error-ambiguous-family = The cartridge could be for { $first } or { $second }. Choose its cartridge system, then open it again.
# Context: Launch-failure reason: no system recognises the cartridge. Room: a paragraph.
error-unidentified = { -product-name } could not identify this cartridge. If you know which system it is for, choose its cartridge system and open it again.
# Context: Launch-failure reason: the battery save file is the wrong size; $path is that file. Room: a paragraph.
error-battery-size = The battery save does not fit this cartridge. Move { $path } aside to start without it.
# Context: Launch-failure reason: the game's save file is the wrong size; $path is that file. Button: error-action-start-without. Room: a paragraph.
error-unfit-save = The save file { $path } has the wrong size for this game, so the game was not started. Without it, the game starts with no saves and the file stays as it is.
# Context: Launch-failure reason: the SVP internal ROM file chosen cannot be used; $path is that file. Room: a paragraph.
error-svp-irom-file = The 2,048-byte SVP internal ROM at { $path } could not be used. Choose its file in Settings → BIOS.

## The cartridge loader's refusals. $feature names what the header leaves
## open: serial-eeprom, extended-mapper, known-unresolved or another board.

# Context: Launch-failure reason: a ROM too large for the widest supported mapper. Room: a paragraph.
error-board-wide-ssf-capacity = This ROM exceeds the 128 MiB capacity of the Wide SSF compatibility mapper.
# Context: Launch-failure reason: a ROM larger than any board this build has. Room: a paragraph.
error-board-large-image = This cartridge uses more than 32 MiB of ROM, beyond the default mappers. This build has no matching cartridge board, so it cannot start this game. Images this large are usually made for a flash cartridge's own mapper. Please report the file so that mapper can be added.
# Context: Launch-failure reason: the cartridge needs a board this build lacks; $feature selects what it uses. Room: a paragraph.
error-board-unsupported = This cartridge uses { $feature ->
        [serial-eeprom] a serial EEPROM save chip (a T-5740 board)
        [extended-mapper] an extended bank-switching mapper (SSF)
        [large-image] more than 32 MiB of ROM, beyond the default mappers
        [wide-ssf] more than 128 MiB of ROM
       *[known-unresolved] a known unresolved board
    }. This build has no matching cartridge board, so it cannot start this game.
# Context: Launch-failure reason: the player must choose a board in the game's settings (a button opens them); $feature selects what the cartridge uses. Room: a paragraph.
error-board-needs-profile = This cartridge uses { $feature ->
        [serial-eeprom] a serial EEPROM save chip (a T-5740 board)
        [large-image] more than 32 MiB of ROM, beyond the default mappers
        [wide-ssf] more than 128 MiB of ROM
        [known-unresolved] a known unresolved board
       *[extended-mapper] an extended bank-switching mapper (SSF)
    }, which its header does not fully describe, and the loader needs a board profile. Choose a cartridge board in this game's settings.
# Context: Launch-failure reason: Virtua Racing's SVP internal ROM is needed. Room: a paragraph.
error-svp-irom = This cartridge needs its 2,048-byte SVP internal ROM with the current settings. Choose the file in Settings → BIOS.
# Context: Launch-failure reason: a damaged SMD or MDX copier image. Room: a paragraph.
error-image-container = The file looks like a copier image (SMD or MDX), but its contents are damaged. Try another copy of the game.
# Context: Launch-failure reason: one part of a split copier image. Room: a paragraph.
error-image-part-chain = This is one part of a split copier image. This build opens a game only from a single file, so it cannot start split images: use a single-file copy of the game.
# Context: Launch-failure reason: out of memory. Room: a paragraph.
error-image-allocation = There was not enough memory to load this file.
# Context: Launch-failure reason: the saved game does not fit the cartridge's save memory; $path is the save file. Room: a paragraph.
error-save-length = The saved game for this cartridge does not fit its save memory, so the game was not started. To start without it, move this file elsewhere: { $path }
# Context: Message when the game's own saves stop reaching their file, because the player loaded a state with other save data. Room: a paragraph.
save-detached-loaded = The loaded state has different save data, so the game's own saves are no longer written to its save file. The file keeps the saves made before the load. To write the saves you have now to the file, choose “Keep these saves” in the Game menu. To go back to the file, start the game again.
# Context: Message when the game's own saves stop reaching their file, because another running game has the save file open. Room: a paragraph.
save-detached-locked = Another running game uses this save file, so the game's own saves are no longer written to it. Save a state to keep new progress. To use the file, close the other game and start this one again.
# Context: Message when the game's own saves stop reaching their file, because another program changed the save file during the game. Room: a paragraph.
save-detached-replaced = Another program changed the save file, so the game's own saves are no longer written to it. To write the saves you have now to the file, choose “Keep these saves” in the Game menu. To use the changed file, start the game again.
# Context: Message when the game's own saves stop reaching their file, because the game started without a save file of the wrong size or format. Room: a paragraph.
save-detached-unfit = The save file has the wrong size or format for this game, so it stays as it was and the game's own saves are not written to it. To write the saves you have now to the file, choose “Keep these saves” in the Game menu. A copy of the old file is kept.
# Context: Message after the player chose “Keep these saves” (shell-menu-keep-saves). Room: one line.
save-keep-done = The game's saves go to their file again
# Context: Message: “Keep these saves” (shell-menu-keep-saves) was not possible, for example while a movie plays. Room: a paragraph.
save-keep-refused = These saves could not be kept in their file. Save a state to keep new progress.
# Context: Launch-failure reason: the chosen board is too small; $bytes and $capacity are byte counts written as plain digits. Room: a paragraph.
error-image-too-large = This cartridge has { $bytes } bytes, but the selected board can address only { $capacity } bytes. Choose a larger board in this game's settings.
# Context: Launch-failure reason: the chosen board needs a header that declares SRAM. The quoted text is the board's name in the board menu. Room: a paragraph.
error-board-mismatch = The cartridge board does not fit this cartridge: "SRAM at the header's range" needs a header that declares SRAM. Choose another board in this game's settings.
# Context: Launch-failure reason: the console profile has no cartridge slot. Room: a paragraph.
error-no-native-interface = This console profile has no native Mega Drive cartridge interface.
# Context: Launch-failure reason: the XBAND modem image is not the USA one. Room: a paragraph.
error-xband-modem-image = The modem image must be XBAND (USA).
# Context: Launch-failure reason: the game paired with XBAND uses an unsupported board. Room: a paragraph.
error-xband-game-board = The game fitted to XBAND must use a supported linear Mega Drive board.
# Context: Launch-failure reason: the emulated console could not be built from the settings. Room: a paragraph.
error-machine-setup = The console could not be set up with the current settings. Check Settings → Machine and Input, or return them to their defaults.

## 32X CD firmware. $slot is a BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: a 32X CD firmware file is missing; $slot names it. Room: a paragraph.
error-x32cd-firmware-missing = Choose { $slot } in Settings → BIOS.
# Context: Launch-failure reason: the chosen 32X CD firmware file is unusable; $slot names it. Room: a paragraph.
error-x32cd-firmware-invalid = 32X CD could not use the selected { $slot }. Check the file in Settings → BIOS.
# Context: Launch-failure reason: a Japanese console board at 50 Hz has no Mega CD. Names the options Region and Console board and its choice Match the region. Room: a paragraph.
error-x32cd-unsupported-board = The Japanese console board at 50 Hz has no Mega CD, so 32X CD cannot start. In Settings → General, choose another region or set Console board to Match the region.
# Context: Launch-failure reason: the Mega CD BIOS is for another region. $actual is the BIOS's region and $expected the console's: japan, usa or europe. Room: a paragraph.
error-x32cd-region-mismatch = The Mega CD BIOS is for { $actual ->
        [japan] Japan
        [usa] USA
       *[europe] Europe
    }. Choose a BIOS for { $expected ->
        [japan] Japan
        [usa] USA
       *[europe] Europe
    } in Settings → BIOS.

## Game Boy / Game Boy Color firmware. $role is a BIOS role's name as the BIOS page shows it.

# Context: Launch-failure reason: Official boot ROM mode is selected, and the official boot ROM for $role was not found. $fallback is open or handover. Room: a paragraph.
error-gb-firmware-missing = { $fallback ->
        [open] { $role } was not found. Add the official image in Settings → BIOS, or switch Boot ROM to Auto to play with the open boot ROM.
       *[handover] { $role } was not found. Add the official image in Settings → BIOS, or switch Boot ROM to Auto to play without a dump.
    }
# Context: Launch-failure reason: chosen Game Boy boot ROM has the wrong byte count; $role names it, $expected and $found are plain numbers. Room: a paragraph.
error-gb-firmware-wrong-length = The file selected for { $role } is { $found } bytes, but { $expected } bytes are required. Choose the matching image in Settings → BIOS.
# Context: Launch-failure reason: chosen Game Boy boot ROM SHA-1 is not in the catalogue; $role names it. Room: a paragraph.
error-gb-firmware-unknown = The file selected for { $role } does not match a known SHA-1 digest. Choose a verified image in Settings → BIOS.
# Context: Launch-failure reason: chosen file belongs to another Game Boy boot ROM role; $role is expected, $found is actual. Room: a paragraph.
error-gb-firmware-wrong-role = This file is the { $found }, not the { $role }. Choose the matching image in Settings → BIOS.
# Context: Launch-failure reason: user chose Official boot ROM mode, but the selected file is the project open boot ROM; $role names it. Room: a paragraph.
error-gb-firmware-open-not-official = The file selected for { $role } is the open boot ROM, but Official boot ROM mode is enabled. Choose an official dump in Settings → BIOS, or switch Boot ROM to Auto.
# Context: Launch-failure reason: chosen Game Boy boot ROM file could not be read; $role names it, $detail is the OS error. Room: a paragraph.
error-gb-firmware-unreadable = { -product-name } could not read { $role }. Check the file in Settings → BIOS. { $detail }

## Atari Lynx boot ROM firmware. $slot is the BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: stock Atari Lynx cartridge opened without a verified 512-byte boot ROM; $slot names it. Room: a paragraph.
error-lynx-firmware-missing = { $slot } was not found. Choose the verified 512-byte image in Settings → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-lynx-firmware-wrong-length = The file selected for { $slot } is { $found } bytes, but { $expected } bytes are required. Choose the matching image in Settings → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM SHA-1 is not in the catalogue; $slot names it. Room: a paragraph.
error-lynx-firmware-unknown = The file selected for { $slot } does not match a known SHA-1 digest. Choose a verified image in Settings → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-lynx-firmware-unreadable = { -product-name } could not read { $slot }. Check the file in Settings → BIOS. { $detail }

## Famicom Disk System BIOS firmware. $slot is the BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: Famicom Disk System disk opened without a verified 8,192-byte BIOS ROM; $slot names it. Room: a paragraph.
error-fds-firmware-missing = { $slot } was not found. Choose the verified 8,192-byte image in Settings → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-fds-firmware-wrong-size = The file selected for { $slot } is { $found } bytes, but { $expected } bytes are required. Choose the matching image in Settings → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM SHA-256 is not verified; $slot names it. Room: a paragraph.
error-fds-firmware-unverified = The file selected for { $slot } does not match a verified SHA-256 digest. Choose a verified image in Settings → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-fds-firmware-unreadable = { -product-name } could not read { $slot }. Check the file in Settings → BIOS. { $detail }

## Hosted libretro cores (E3.8-2).

# Context: Error dialog when a hosted libretro core binary could not be loaded; $detail is the technical error text. Room: a paragraph.
error-libretro-load-core = { -product-name } could not load the libretro core. { $detail }
# Context: Error dialog when a hosted libretro core rejected a ROM file; $detail is the technical error text. Room: a paragraph.
error-libretro-load-game = The libretro core could not load this file. { $detail }
# Context: Error dialog when no installed libretro core supports a file's extension; $extension is without leading dot. Room: a paragraph.
error-libretro-no-core = No installed libretro core supports .{ $extension } files. Add a core in Settings → Libretro cores.
# Context: Error dialog when a hosted libretro core fails ABI or capability checks; $detail is the technical error text. Room: a paragraph.
error-libretro-core-incompatible = This libretro core is not compatible with { -product-name }. { $detail }

# Context: System name in launch messages, saved games and the library. A product name.
jaguar-console = Jaguar
# Context: System name for a Jaguar with the CD unit. A product name.
jaguar-cd-console = Jaguar CD
# Context: Name of the console's own controller in the controller settings.
jaguar-standard-pad = Jaguar Control Pad
# Context: Jaguar controller port device list: nothing is plugged in. Room: one line.
jaguar-port-empty = Nothing connected
# Context: Jaguar controller port device list: four-player adapter. Room: one line.
jaguar-team-tap = Team Tap
# Context: Jaguar controller port device list: spinner controller. Room: one line.
jaguar-rotary = Rotary controller
# Context: Jaguar controller port device list: spinner controller that games can detect. Room: one line.
jaguar-rotary-identified = Rotary controller (detectable)
# Context: Jaguar controller port device list: Atari ST computer mouse with its adapter. Room: one line.
jaguar-mouse-st = Atari ST mouse
# Context: Jaguar controller port device list: Amiga computer mouse with its adapter. Room: one line.
jaguar-mouse-amiga = Amiga mouse
# Context: Jaguar controller port device list: Amiga computer mouse plugged into an Atari ST mouse adapter. Room: one line.
jaguar-mouse-amiga-st-adapter = Amiga mouse on ST adapter
# Context: Command-line usage printed when the Jaguar options are wrong. Keep every option name as it is.
-jaguar-launch-options = topemu --jaguar --console FILE --wave FILE [--cart FILE] [--boot k|m|stub93|stub94|open|topemu] [--cd FILE] [--cd-eeprom FILE] [--memory-track atmel|amd] [--cd-boot retail|developer] [--region ntsc|pal] [--cd-speed native|1x|2x] [--clock-scale 1/1|5/4] [--idle-loop-skip off|on] [--sideload FILE --sideload-ready 0xPC]
# Context: Jaguar cartridge and CD command-line help. Keep the profile keys literal. The exact-only form is for builds without Fastest.
jaguar-launch-usage = { -jaguar-launch-options } [--execution-profile exact|fast]
    .exact-only = { -jaguar-launch-options } [--execution-profile exact]
# Context: Launch error. $role is the file's purpose, $path its location and $error the system's reason.
jaguar-launch-read = Could not read { $role } from { $path }. { $error }
# Context: Launch error when the chosen console and expansion ROMs do not belong together. All three values are names.
jaguar-firmware-pairing = { $profile } cannot use console firmware { $console } with expansion selection { $expansion }.
# Context: First sentence of the two firmware errors below. $role is the ROM's purpose, $image its name, $length its size.
jaguar-firmware-expected = { $profile } requires { $role } ({ $image }, { $length } bytes)
# Context: Launch error when a required ROM was not chosen. $expected is the sentence above.
jaguar-firmware-missing = { $expected }. The image was not supplied.
# Context: Launch error when a ROM file is not the expected one. $expected is the sentence above, $hash a SHA-1.
jaguar-firmware-mismatch = { $expected }. The supplied image has { $length } bytes and SHA-1 { $hash }.
# Context: Launch error for every other reason. $error is a technical text in English.
jaguar-start-failed = Could not start Jaguar. { $error }
# Context: Window and library label of a session running an uploaded homebrew program; $console is the console name. Room: one line.
jaguar-sideload-session = { $console } · development sideload
# Context: Launch-failure reason: RetroAchievements Hardcore mode is on. "Hardcore" is that service's mode name. Room: a paragraph.
jaguar-sideload-integrity = A development sideload cannot run in RetroAchievements Hardcore mode. Turn Hardcore off to use it.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-too-large = The executable file is too large.
# Context: Launch-failure reason. ABS, COFF and JagServer are file format names. Room: a paragraph.
jaguar-sideload-unrecognized = The file is not an ABS, COFF or JagServer executable.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-truncated = The executable file is shorter than its header says.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-layout = The executable uses a layout that is not supported.
# Context: Launch-failure reason. DRAM is the console's main memory. Room: a paragraph.
jaguar-sideload-range = The program does not fit in the console's 2 MiB of DRAM, or in the cartridge space after the boot header.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-entry = The program's start address is odd or outside the loaded program.
# Context: Launch-failure reason. stub93, stub94 and open are command-line values, never translated. Room: a paragraph.
jaguar-sideload-firmware = A development sideload needs a development boot ROM: --boot stub93, stub94 or open.
# Context: Launch-failure reason. --sideload-ready is a command-line flag, never translated. Room: a paragraph.
jaguar-sideload-ready-pc = The --sideload-ready address must be an even 24-bit address.

# Context: Launch error when the CD unit's EEPROM file has the wrong size.
jaguar-cd-eeprom-size = The Jaguar CD EEPROM image must contain exactly 128 bytes.

## PC Engine CD.

# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-japan-only = This CD setup exists only for the Japanese PC Engine. Set Console to PC Engine or Auto.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-super-japan-only = The Super CD-ROM² unit was only made for the Japanese PC Engine. For a TurboGrafx-16, choose the CD drive Duo or TurboGrafx-CD.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-lt-japan-only = The PC Engine LT is a Japanese console. Set Console to PC Engine or Auto.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-duo-supergrafx = There is no Duo with SuperGrafx hardware. Choose another CD drive or another console.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-duo-needs-super-cd = The Arcade Card Duo needs a Super CD-ROM² unit or a Duo. Change the CD drive, or use the Arcade Card Pro.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-turbografx = The Games Express cards do not work with the TurboGrafx-CD unit. Use Super CD-ROM² or a Duo.
# Context: Launch-failure reason: the needed PC Engine CD boot card has no file; $card names it. Room: a paragraph.
pce-cd-card-missing = { $card } is not among your BIOS files. Add it under Settings → BIOS.
# Context: Launch-failure reason: the chosen boot card file cannot be used; $card names the card, $reason says what is wrong. Room: a paragraph.
pce-cd-card-invalid = The file chosen for { $card } cannot be used. { $reason }
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-slot-occupied = The Arcade Card uses the card slot, which is already taken.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-start-failed = The PC Engine CD could not be started with this setup.
# Context: Launch-failure reason: a Games Express card was chosen for a disc of another publisher. Room: a paragraph.
pce-cd-gex-other-disc = This disc is not a Games Express disc. Set CD System Card to Auto.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-conflicting-disc = This disc carries both Games Express and licensed boot data, so no Games Express card can be chosen for it.
# Context: Note in the hardware summary of a started PC Engine CD when the Tennokoe 2 setting is ignored. Room: one line.
pce-cd-tennokoe-unplugged = The Tennokoe 2 is unplugged: the CD unit uses its port.
# Context: Short notice after a PC Engine save memory was written to a file.
pce-save-exported = Save memory exported
# Context: Short notice after a PC Engine save memory was replaced by a file.
pce-save-imported = Save memory imported
# Context: Error when a PC Engine save memory cannot take an imported file. Room: a paragraph.
pce-save-import-refused = The save memory was not replaced. After a state was loaded, or when another program changed the save file, start the game again first.
# Context: Error when a save memory import is refused because Hardcore or integrity mode is on.
pce-save-import-integrity = Save memory cannot be imported in Hardcore mode.
# Context: Error when a save memory is exported over the file the running game writes.
pce-save-export-live = That is the file the running game saves to. Choose another name or folder.
# Context: Error when an imported save file has the wrong length; $expected and $actual are byte counts.
pce-save-wrong-size = The file is { $actual } bytes; this save memory is { $expected } bytes.
# Context: Short notice after card strips were sent to the e-Reader; $count is the number of strips.
ereader-card-queued = { $count ->
    [one] Card strip ready. Scan it in the e-Reader.
   *[other] { $count } card strips ready. Scan them in order in the e-Reader.
    }
# Context: Error when the chosen file is not an e-Reader card image.
ereader-card-invalid = This is not a usable e-Reader card file.
# Context: Error when the running session does not accept a card.
ereader-card-refused = The card was not scanned. Cards cannot be scanned in Hardcore mode or while a movie plays.
# Context: Error when the e-Reader has no room for more card strips.
ereader-card-queue-full = The e-Reader already holds as many strips as it can. Scan some of them first.
# Context: Launch error for a fixed CD speed. Names the option CD data speed and its value Guest-controlled.
jaguar-cd-speed-unqualified = A fixed CD speed needs a Jaguar CD firmware verified for it. Set CD data speed to Guest-controlled to continue.
# Context: Message when a saved state does not fit the running game, on any system without its own message. $slot is the slot number. Room: a sentence.
state-machine-mismatch = Slot { $slot } does not fit this game as it runs now. It was saved with another game version, other machine settings or an earlier version of TopEmu.
# Context: Message when a saved state belongs to another machine setup. $slot is the slot number.
jaguar-state-machine-mismatch = Slot { $slot } requires the original Jaguar board, firmware, media and machine settings.
# Context: Message when a saved state needs other save files. EEPROM and Memory Track are save devices.
jaguar-state-save-mismatch = Slot { $slot } requires the EEPROM and Memory Track images from the start of the original session.
# Context: Message when a saved state cannot be read. $slot is the slot number.
jaguar-state-invalid = Slot { $slot } could not be loaded because the Jaguar state is invalid or damaged.
# Context: Reason why a verified run cannot start: the CD data speed option is changed.
jaguar-claim-cd-speed = Integrity claims require guest-controlled Jaguar CD data speed.
# Context: Reason why a verified run cannot start: the console clock option is changed.
jaguar-claim-clock-scale = Integrity claims require the stock Jaguar console clock.
# Context: Reason why a verified run cannot start: the idle-loop skip option is on.
jaguar-claim-idle-loop = Integrity claims require Jaguar idle-loop skipping to be off.
# Context: Reason why a verified run cannot start with this firmware and game.
jaguar-claim-unqualified = This Jaguar firmware and disc or cartridge combination has not been verified for integrity claims yet.

## Atari 7800 launch and run failures.

# Context: Launch-failure reason: an Atari 7800 game opened without the console BIOS of its TV standard; $slot names it. Room: a paragraph.
error-a7800-bios-missing = { $slot } was not found. Choose it in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for an Atari 7800 firmware slot is not that image; $slot names it. Room: a paragraph.
error-a7800-bios-wrong = The file selected for { $slot } is not the expected image. Choose a verified one in Settings → BIOS.
# Context: Launch-failure reason: several files could be an Atari 7800 BIOS; $slot names the slot. Room: a paragraph.
error-a7800-bios-ambiguous = More than one file in the BIOS folder could be { $slot }. Choose one in Settings → BIOS.
# Context: Launch-failure reason: the High Score Cartridge is plugged in and its ROM is missing; $slot names the ROM. Room: a paragraph.
error-a7800-hsc-missing = { $slot } was not found. Choose it in Settings → BIOS, or set High Score Cartridge to Off in the settings.
# Context: Launch-failure reason: the file opened as an Atari 7800 game is a BIOS or High Score Cartridge ROM. Room: a paragraph.
error-a7800-firmware-image = This file is a console BIOS or the High Score Cartridge ROM, not a game.
# Context: Launch-failure reason: an Atari 7800 cartridge header is damaged or names unknown hardware. Room: a paragraph.
error-a7800-header = The cartridge header is damaged or names hardware { -product-name } does not know.
# Context: Launch-failure reason: an Atari 7800 cartridge uses hardware that is not emulated yet. Room: a paragraph.
error-a7800-unsupported = This cartridge uses hardware { -product-name } does not support yet.
# Context: Launch-failure reason: an Atari 7800 file has a size no supported cartridge board can hold. Room: a paragraph.
error-a7800-no-layout = No cartridge board { -product-name } supports fits a file of this size.
# Context: Launch-failure reason: an Atari 7800 file's header and the cartridge database name different boards. Room: a paragraph.
error-a7800-conflict = The file's header and the cartridge database disagree about the board. Choose one in the Cartridge section of the game's settings.
# Context: Error shown when the Atari 7800's own BIOS rejects the cartridge and locks Atari 2600 mode. Room: a paragraph.
error-a7800-signature-refused = The console's BIOS refused this cartridge and switched to Atari 2600 mode, so the game cannot run. The file may be damaged or unsigned; only the NTSC BIOS checks a signature.
# Context: Error shown when a running Atari 7800 game switches the console to Atari 2600 video. Room: a paragraph.
error-a7800-2600-video = The game switched the console to Atari 2600 video, so it cannot continue as an Atari 7800 game.
# Context: Message when foreign code changed the floating-point mode and the session refused to go on. Room: a paragraph.
error-float-mode = Another program or driver changed how this app calculates, so the game was stopped before it could go wrong. Rewind or load a saved state. If it happens again, restart { -product-name }.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Launch-failure reason: an Atari 5200 game needs the console's BIOS and none was found; $slot names it. Room: a paragraph.
error-a5200-bios-missing = { $slot } was not found. Choose your copy in Settings → BIOS.
# Context: Launch-failure reason: the chosen Atari 5200 BIOS file cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-a5200-bios-unusable = { -product-name } could not use { $slot }. Check the file in Settings → BIOS. { $detail }
# Context: Launch-failure reason: an incomplete Atari 5200 .car file. Room: a paragraph.
error-a5200-cart-truncated = This file is incomplete. Get a complete copy of the game.
# Context: Launch-failure reason: the cartridge type saved for this game does not match the file. Auto is the menu choice. Room: a paragraph.
error-a5200-cart-wrong-choice = The cartridge type chosen for this game does not fit the file. In the game's settings, set Cartridge type to Auto.
# Context: Launch-failure reason: the file is not the size of any Atari 5200 cartridge; $bytes is the size in bytes as plain digits. Room: a paragraph.
error-a5200-cart-size = This file is { $bytes } bytes, which is not the size of an Atari 5200 cartridge.
# Context: Cartridge page status: the file fits two kinds of cartridge and none is chosen yet. Room: a paragraph.
error-a5200-cart-ambiguous = This file fits two kinds of cartridge. Choose its cartridge type in the game's settings.

## Game Boy Advance BIOS failures.

# Context: Launch failure: the Game Boy Advance BIOS dump was asked for but not found; $slot is the BIOS slot name. Room: two lines.
error-gba-bios-missing = { $slot } was not found. Choose your 16 KiB dump in Settings → BIOS, or switch BIOS to Auto or Open BIOS.
# Context: Launch failure: the BIOS file has the wrong size; $slot is the slot name, $found and $expected are byte counts. Room: two lines.
error-gba-bios-wrong-length = The file selected for { $slot } is { $found } bytes, but { $expected } bytes are required. Choose the matching image in Settings → BIOS.
# Context: Launch failure: the BIOS file is not a known dump; $slot is the slot name. Room: two lines.
error-gba-bios-unknown = The file selected for { $slot } does not match a known SHA-1 digest. Choose a verified image in Settings → BIOS.
# Context: Launch failure: the BIOS file could not be read; $slot is the slot name, $detail the system's error text. Room: two lines.
error-gba-bios-unreadable = { -product-name } could not read { $slot }. Check the file in Settings → BIOS. { $detail }
# Context: Under a GBA cheat in the cheats panel: how many code lines it has.
cheats-gba-lines = { $count ->
    [one] { $count } line
   *[other] { $count } lines
    }
# Context: Under a GBA cheat: a line of its code list that does nothing; $note is English text from the decoder.
cheats-gba-note = Line { $line }: { $note }
# Context: Error when a GBA cheat list cannot be installed; $reason completes the sentence.
cheats-gba-refused = The codes were not applied: { $reason }
# Context: Reason completing cheats-gba-refused.
cheats-gba-too-many = too many codes are enabled.
# Context: Reason completing cheats-gba-refused.
cheats-gba-session = the running session does not accept cheats (Hardcore mode or a movie).

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Launch-failure reason: no Jaguar boot ROM. Room: a paragraph.
jaguar-need-boot = The Jaguar boot ROM was not found. Choose it in Settings → BIOS.
# Context: Launch-failure reason: the chosen boot ROM file does not match the Boot ROM setting. Room: a paragraph.
jaguar-wrong-boot = The file chosen for the Jaguar boot ROM in Settings → BIOS does not match the Boot ROM setting. Choose a matching verified image there, or press Use folder to find one automatically.
# Context: Launch-failure reason: no Jaguar DSP wave table ROM. Room: a paragraph.
jaguar-need-wave = The Jaguar DSP wave ROM was not found. Choose it in Settings → BIOS.
# Context: Launch-failure reason: the chosen DSP wave ROM file is another image. Room: a paragraph.
jaguar-wrong-wave = The file selected for the Jaguar DSP wave ROM is not the expected image. Choose a verified one in Settings → BIOS.
# Context: Launch-failure reason: no Jaguar CD BIOS. Room: a paragraph.
jaguar-need-cd-bios = The Jaguar CD BIOS was not found. Choose it in Settings → BIOS.
# Context: Launch-failure reason: the chosen Jaguar CD BIOS file does not match the CD BIOS setting. Room: a paragraph.
jaguar-wrong-cd-bios = The file selected for the Jaguar CD BIOS does not match the CD BIOS setting. Choose a verified image in Settings → BIOS.
# Context: Launch-failure reason: a developer boot ROM was combined with the retail CD BIOS. Room: a paragraph.
jaguar-need-developer-bios = The selected boot ROM needs the developer CD BIOS. In this game's settings, set CD BIOS to Developer, or choose another Boot ROM.
# Context: Status line naming the running console: console name, TV standard, boot ROM. Room: one line.
jaguar-board-full = { $console } · { $region } · { $boot }
# Context: Launch-failure reason and settings line: the file is not a Jaguar cartridge image. Room: a paragraph.
jaguar-cartridge-invalid = This file is not a usable Jaguar cartridge image.
# Context: Game settings, cartridge line; $size is a whole number of megabytes. Room: ~32 characters.
jaguar-cartridge-size = { $size } MB cartridge
# Context: Error when a file is chosen for a Jaguar BIOS slot it does not fit; $role is the slot name. Room: a paragraph.
jaguar-bios-invalid = This file cannot be used as the { $role }.
# Context: Launch-failure reason: a firmware file could not be read; $role is the slot name. Room: a paragraph.
jaguar-bios-unreadable = { -product-name } could not read the { $role }. Check the file in Settings → BIOS.
# Context: Error: the chosen path is a folder or a device, not a file. Room: a paragraph.
jaguar-bios-not-a-file = The chosen path is not a file.
# Context: BIOS settings row, description of the console boot ROM. Room: one line.
jaguar-bios-boot-detail = Console boot ROM, 128 KiB: Series K, Model M or a Stubulator. With Boot ROM on Automatic and no file chosen or found, cartridges start from the TopEmu boot ROM, except in Hardcore mode.
# Context: BIOS settings row, description of the DSP wave table ROM. Room: one line.
jaguar-bios-wave-detail = The DSP's 4 KiB wave table ROM, needed to start any Jaguar game.
# Context: BIOS settings row, description of the retail Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-detail = Retail CD unit BIOS, 256 KiB, needed for Jaguar CD games.
# Context: BIOS settings row, description of the developer Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-developer-detail = Developer CD unit BIOS, 256 KiB, used when CD BIOS is set to Developer.
# Context: BIOS settings row, description of the Memory Track cartridge image. Room: one line.
jaguar-bios-memory-track-detail = The program on the Memory Track save cartridge. Optional, used by Jaguar CD.
# Context: BIOS settings row status: an optional file that was not chosen. Room: ~28 characters.
jaguar-bios-optional = Optional · none chosen
# Context: BIOS settings row status: a required file that was not found. Room: ~28 characters.
jaguar-bios-not-found = Not found
# Context: Launch-failure reason: the disc image lost its session layout. Room: a paragraph.
jaguar-disc-flattened = This disc image does not keep the two sessions of a Jaguar CD, so the console cannot boot it. A flattened CHD does this; use the CUE/BIN dump it was made from.
# Context: Launch-failure reason: the session layout of the disc image is ambiguous. Room: a paragraph.
jaguar-disc-ambiguous = This disc image's session layout can be read in more than one way. Use a CUE/BIN dump that marks its sessions.
# Context: Launch-failure reason: the session layout of the disc image contradicts its tracks. Room: a paragraph.
jaguar-disc-contradictory = This disc image's session layout contradicts its tracks. Use a verified dump of the disc.
# Context: Appended to the launch failure of a disc that looks like a plain audio CD. Room: a paragraph.
jaguar-disc-flattened-hint = If this is a Jaguar CD game, the image has lost its session layout (a flattened CHD); use the CUE/BIN dump instead.

## Patches and ROM overlays (ADR-0043). A ROM overlay is a pack that changes
## a cartridge image. Names between ` marks are keys of the pack's manifest.

# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not a patch of a known format. Room: one line.
error-patch-format = The patch format is not supported.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not of the format it was listed as. Room: one line.
error-patch-other-format = The patch does not match its listed format.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is cut short. Room: one line.
error-patch-incomplete = The patch is incomplete.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: damaged data; $reason is a technical detail in English. Room: two lines.
error-patch-invalid = The patch contains invalid data ({ $reason }).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: $feature is a technical feature name in English. Room: two lines.
error-patch-unsupported = The patch uses a feature that is not supported: { $feature }.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch points outside the ROM. Room: one line.
error-patch-offset = The patch refers to an invalid position.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is over the size limit. Room: one line.
error-patch-too-large = The patched ROM is too large.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: out of memory. Room: one line.
error-patch-memory = There is not enough memory to apply this patch.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the ROM has another size than the patch expects. Room: one line.
error-patch-size = The ROM size does not match the patch.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is damaged; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-patch = The patch failed its { $algorithm } check.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the player's ROM is not the one the patch was made for; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-base = Your ROM is not the one this patch needs ({ $algorithm } check).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is wrong; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-result = The patched ROM failed its { $algorithm } check.
# Context: ROM overlay failure, after the pack's name and a colon: it is a graphics pack. Room: one line.
error-overlay-graphics = This is a graphics pack. It does not change the ROM.
# Context: ROM overlay failure, after the pack's name and a colon: it changes a disc. Room: one line.
error-overlay-needs-disc = This overlay is for a disc, not for a ROM.
# Context: ROM overlay failure, after the pack's name and a colon: $found is the SHA-1 of the player's ROM, $listed the SHA-1s and titles it accepts, separated by commas. Room: a paragraph.
error-overlay-other-rom = This overlay is for another ROM. Yours is { $found }. It lists: { $listed }.
# Context: ROM overlay failure, after the pack's name and a colon: a change is past the end of the ROM. $path is a file, $line a line of pack.toml, $end and $length hexadecimal positions. Room: a paragraph.
error-overlay-past-end = { $path } (line { $line }) ends at { $end }, past the end of the ROM ({ $length }). Set `grow = true` in `[overlay]` to make the ROM longer.
# Context: ROM overlay failure, after the pack's name and a colon: one patch file of the pack failed. $path is the file, $reason one of the patch failures above. Room: a paragraph.
error-overlay-patch = { $path } cannot be applied. { $reason }
# Context: ROM overlay failure, after the pack's name and a colon: $system is a console's name. Room: two lines.
error-overlay-not-mega-drive = `md-checksum` is for Mega Drive cartridges. This ROM starts as { $system }.
# Context: ROM overlay failure, after the pack's name and a colon: the ROM file is in a format of a copier. Room: two lines.
error-overlay-not-plain = `md-checksum` needs a plain ROM image. This one is interleaved, byte-swapped or has a copier header.
# Context: ROM overlay failure, after the pack's name and a colon: $length is the size of the result in bytes. Room: two lines.
error-overlay-no-checksum = `md-checksum` needs an even length and room for the cartridge header. The result has { $length } bytes.
# Context: ROM overlay failure, after the pack's name and a colon: $expected and $found are SHA-1 checksums. Room: a paragraph.
error-overlay-other-result = The result is not the one this overlay expects. The ROM or the pack's files have changed. Expected { $expected }, got { $found }.

## Media attached to a game (ADR-0066).

# Context: Launch-failure reason: media attached to this game were not found; $media lists them, each on its own line as error-attached-medium. Buttons: error-action-choose-attached and error-action-start-without. Room: a paragraph and the list.
error-attached-missing =
    This game was set up with media that are not in the library:
    { $media }
    Choose the file, or start without it. Starting without it empties the slot.
# Context: One medium in error-attached-missing; $slot is the slot's name, $size a plain number, $digest hexadecimal, $scheme tells a SHA-256 of the whole file from a fingerprint of a disc. Room: two lines.
error-attached-medium = { $slot }, { $size } bytes, { $scheme ->
        [fingerprint] fingerprint
       *[sha256] SHA-256
    } { $digest }
# Context: Launch-failure reason: the stored setting that says what is in this slot cannot be read; $slot is the slot's name. Room: a paragraph.
error-attached-unreadable = The setting for “{ $slot }” cannot be read. Choose again what is in it on the game's page.
# Context: Launch-failure dialog button: open a file dialog for the missing medium. Room: ~20 characters.
error-action-choose-attached = Choose the file…
# Context: Launch-failure dialog button: empty the slot and start the game. Room: ~20 characters.
error-action-start-without = Start without it

## Firmware catalogue (ADR-0091). A family's machine, model, role and revision names are in its own file.

# Context: A console in the firmware messages below: $machine is a brand such as “Pippin”, $model a model such as “Atmark”, $region a place such as “Japan”. Room: ~40 characters.
error-firmware-catalogue-board = { $machine } { $model } ({ $region })
# Context: Takes the place of $revision in the firmware messages below when no revision was chosen. Room: ~30 characters.
error-firmware-catalogue-any-revision = any known revision
# Context: Launch-failure reason: a firmware file is missing; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-missing = { $board } needs { $role } for { $revision }. Add the missing file in Settings → BIOS.
# Context: Launch-failure reason: the firmware files belong to different revisions; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”, $other the revision of the file that was found. Room: a paragraph.
error-firmware-catalogue-conflict = { $board } needs { $role } for { $revision }, but the one found belongs to { $other }. Files of different revisions cannot be mixed. Add the matching file in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for a part of the firmware is another one; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-mismatch = { $board } cannot use the file chosen for { $role }: it is not the one of { $revision }. Choose the matching file in Settings → BIOS.
# Context: Launch-failure reason: a file was chosen for a part that this revision does not have; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unknown-role = { $board } has no place for { $role } with { $revision }. Clear that file in Settings → BIOS.
# Context: Launch-failure reason: the console cannot use the chosen firmware; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unsupported = { $board } cannot start with { $revision }. Choose another revision and check its files in Settings → BIOS.
# Context: Launch-failure reason: the program's own firmware list is wrong, not the player's files; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-invalid = { -product-name } has a wrong firmware entry for { $board }, { $revision }. Your files in Settings → BIOS are not the cause. Copy the details and report this problem.
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-japan = Japan
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-usa = USA
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-europe-canada = Europe and Canada
