# SPDX-License-Identifier: MPL-2.0
### Dialogs and notices: modal messages and their buttons.

# Context: Title of the About dialog. Room: one line.
dialog-about-title = About { -product-name }
# Context: Default button that dismisses a message dialog. Room: ~10 characters.
dialog-ok = OK
# Context: Button that dismisses a dialog without acting. Room: ~10 characters.
dialog-cancel = Cancel

## Launch-failure dialog for a file that is gone. Added in UX-A5.

# Context: Launch-failure dialog, primary button when the game's file is missing: opens a file picker to find where it is now. Room: ~20 characters.
dialog-locate-file = Locate file…
# Context: Launch-failure dialog, secondary button when the game's file is missing: drops the entry from the library or Recently played. Room: ~24 characters.
dialog-remove-from-library = Remove from library
# Context: Default button that closes a notice or error dialog. Room: ~10 characters.
dialog-done = Done
# Context: Error dialogs, quiet line under the reason; $detail is the error as the program reports it, never translated. Room: a paragraph.
dialog-technical-detail = Technical detail: { $detail }

## Shell dialogs. Migrated in UX-B1.

# Context: About dialog line under the version: what the product name means. "Tower of Power" is the nickname, kept in English inside the quotes. Room: a paragraph.
dialog-about-name = { -product-name } stands for Tower of Power Emulator, named after the “Tower of Power” nickname for a Mega Drive, Mega CD and 32X stacked together.
# Context: Title of the dialog shown while a companion disc is prepared before a game starts. Room: one line.
dialog-preparing-companion-disc = Preparing companion disc
# Context: Title of the dialog shown while an MD+ music pack is prepared. MD+ is a product name. Room: one line.
dialog-preparing-mdplus = Preparing MD+ music
# Context: Button of the preparing dialogs: stops the launch and keeps the current game. Room: ~16 characters.
dialog-cancel-launch = Cancel launch
# Context: Title of the dialog that links two Game Gears. Room: one line.
dialog-link-game-gears-title = Link two Game Gears
# Context: Line of the link dialog; $title is the first Game Gear's game. Room: one line.
dialog-link-game-gears-first = Game Gear A · { $title }
# Context: Line of the link dialog under the first game. Room: one line.
dialog-link-game-gears-choose = Choose a cartridge for Game Gear B.
# Context: Link dialog button: the second Game Gear plays the same cartridge. Room: ~24 characters.
dialog-link-game-gears-same = Use same cartridge
# Context: Link dialog button: opens a file picker for the second cartridge. Room: ~24 characters.
dialog-link-game-gears-other = Choose cartridge…
# Context: Title of the MD+ consent dialog; $game is the game's title. MD+ is a product name. Room: one line.
dialog-mdplus-title = Play { $game } with MD+ music?
# Context: Body of the MD+ consent dialog; $cue is the music pack's file name. MegaSD is a product name; Game settings → Cartridge names the settings page. Room: a paragraph.
dialog-mdplus-body = { $cue } is next to the game. Its tracks play through an emulated MegaSD cartridge. You can change this later in Game settings → Cartridge.
# Context: MD+ consent dialog, primary button. Room: ~24 characters.
dialog-mdplus-yes = Play with MD+ music
# Context: MD+ consent dialog, secondary button: plays the game without the pack. Room: ~16 characters.
dialog-mdplus-no = Play without
# Context: MD+ consent dialog button: opens a picker for another pack. Room: ~24 characters.
dialog-mdplus-choose = Choose a different pack…
# Context: Title of the dialog asking which console a disc belongs to; $title is the disc's title. Room: one line.
dialog-choose-system-title = Choose a system for { $title }

# Context: Title of the dialog asking which bank layout an unlisted raw Atari Lynx .lyx file uses; $title is the game's title. Room: one line.
dialog-lynx-geometry-title = Choose a cartridge geometry for { $title }
# Context: Body of the Atari Lynx raw geometry dialog; $bytes is the file size in bytes as plain digits. Room: two lines.
dialog-lynx-geometry-body = This { $bytes }-byte raw .lyx image fits more than one cartridge layout. Choose its layout to start it.

## Hosted libretro core picker dialog (E3.8-2).

# Context: Title of the modal dialog asking which libretro core to launch a ROM with; $title is the ROM title. Room: one line.
dialog-libretro-picker-title = Choose a libretro core for { $title }
# Context: Subtitle under the picker title when the file has an extension; $extension is without leading dot (e.g. "nes"). Room: one line.
dialog-libretro-picker-subtitle = Select a libretro core to open this .{ $extension } file.
# Context: Subtitle under the picker title when the file has no extension. Room: one line.
dialog-libretro-picker-subtitle-generic = Select a libretro core to open this file.
# Context: Empty state in the core picker when no installed core matches the file. Room: two lines.
dialog-libretro-picker-empty = No matching libretro cores were found. Choose Browse for core… to pick a core file.
# Context: Checkbox in the core picker to save the selected core as default for this extension; $extension is without leading dot. Room: one line.
dialog-libretro-picker-remember = Remember this core for .{ $extension } files
# Context: Secondary button in the core picker that opens a file dialog for a core binary. Room: ~20 characters.
dialog-libretro-picker-browse = Browse for core…
# Context: Primary button in the core picker that starts the ROM with the chosen core. Room: ~12 characters.
dialog-libretro-picker-launch = Launch

## NES / Famicom board ambiguity dialog (#690).

# Context: Title of the dialog asking which board wiring an ambiguous legacy iNES 1.0 cartridge uses; $title is the game's title. Room: one line.
dialog-nes-board-title = Choose a cartridge board for { $title }
# Context: Body of the NES / Famicom board ambiguity dialog; $reason explains why the header is ambiguous. Room: two lines.
dialog-nes-board-body = This legacy cartridge image matches more than one board wiring ({ $reason }). Choose its board to start it.
# Context: Title of the dialog asking which cartridge board an Atari 7800 image uses; $title is the game's title. Room: one line.
dialog-a7800-board-title = Choose a cartridge board for { $title }
# Context: Body of the Atari 7800 board dialog for a file that does not say which board it uses; $size is the file's size as a plain number. Room: two lines.
dialog-a7800-board-body = Nothing in this { $size } KiB file says which board it uses. Choose one to start the game. The choice is kept for this game.
# Context: Body of the Atari 7800 board dialog when the file's header and the cartridge database name different boards. Room: two lines.
dialog-a7800-board-conflict-body = The file's header and the cartridge database disagree about this game's board. Choose the one to use. The choice is kept for this game.
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-header = Follow the file's header
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-catalogue = Follow the cartridge database
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear = Flat ROM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-ram16 = Flat ROM with 16 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame = SuperGame banks
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram16 = SuperGame with 16 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram32 = SuperGame with 32 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-exrom = SuperGame with an extra ROM bank
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-bankset = Bankset flat ROM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-bankset = Bankset SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-activision = Activision banks
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-absolute = Absolute banks

## PC Engine card file order dialog (#542).

# Context: Title of the dialog asking which way round a PC Engine game file was copied; $title is the game's title. Room: one line.
dialog-pce-order-title = Which way round is the file for { $title }?
# Context: Body of that dialog, in plain words for a player. Room: four lines.
dialog-pce-order-body = This game file could have been copied from its card in two ways, and the file does not say which. Choose one to start the game. If you see a black screen or garbage, change Card file order in the game settings.
# Context: Primary button of that dialog, the usual file order. Room: ~28 characters.
dialog-pce-order-standard = Standard (most files)
# Context: Second button of that dialog, the flipped file order. Room: ~36 characters.
dialog-pce-order-flipped = Flipped (some US card copies)

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Title of the dialog asking which kind of Atari 5200 cartridge a file is; $title is the game's title. Room: one line.
dialog-a5200-type-title = Choose a cartridge type for { $title }
# Context: Body of the Atari 5200 cartridge type dialog. Room: three lines.
dialog-a5200-type-body = This file fits two kinds of cartridge. If the game does not start or looks wrong, change the type in its settings.
# Context: Atari 5200 cartridge type; $size is in KB. Room: ~32 characters.
dialog-a5200-type-plain = { $size } KB
# Context: Atari 5200 cartridge type: a board with one memory chip; $size is in KB. Room: ~32 characters.
dialog-a5200-type-one-chip = { $size } KB, one chip
# Context: Atari 5200 cartridge type: a board with two memory chips; $size is in KB. Room: ~32 characters.
dialog-a5200-type-two-chip = { $size } KB, two chips
# Context: Atari 5200 cartridge type made for the game Bounty Bob (a game name, not translated). Room: ~32 characters.
dialog-a5200-type-bounty-bob = Bounty Bob
# Context: The second arrangement of the Bounty Bob cartridge type. Room: ~32 characters.
dialog-a5200-type-bounty-bob-alt = Bounty Bob (other order)
# Context: Atari 5200 cartridge type for large modern cartridges; Super Cart is a product name, $size is in KB. Room: ~32 characters.
dialog-a5200-type-super-cart = Super Cart { $size } KB
