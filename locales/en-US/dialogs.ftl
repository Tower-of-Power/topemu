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
