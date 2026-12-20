# SPDX-License-Identifier: MPL-2.0
### Living-room mode: the full-screen, controller-driven interface.
### Text here is read from a sofa: keep it short.

# Context: Living-room home screen, heading of the game shelf. Room: ~20 characters at a large size.
living-room-library = Library
# Context: Living-room button hint: the controller button that starts the selected game. Room: ~8 characters.
living-room-hint-play = Play
# Context: Living-room button hint: the controller button that goes back. Room: ~8 characters.
living-room-hint-back = Back

## Controller controls named by position (ADR-0024 §5.4). Screen readers and
## translated text use these, never a vendor's printed label.

# Context: Name of the bottom face button on any controller, read by screen readers and used in hints when the pad type is unknown. Room: ~16 characters.
pad-control-south = South button
# Context: Name of the right face button on any controller. Room: ~16 characters.
pad-control-east = East button
# Context: Name of the left face button on any controller. Room: ~16 characters.
pad-control-west = West button
# Context: Name of the top face button on any controller. Room: ~16 characters.
pad-control-north = North button
# Context: Name of the left shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-left-shoulder = Left shoulder
# Context: Name of the right shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-right-shoulder = Right shoulder
# Context: Name of the left analog trigger on a controller. Room: ~16 characters.
pad-control-left-trigger = Left trigger
# Context: Name of the right analog trigger on a controller. Room: ~16 characters.
pad-control-right-trigger = Right trigger
# Context: Name of the small left-centre button (Back, Select or View) on a controller. Room: ~16 characters.
pad-control-back = Back button
# Context: Name of the small right-centre button (Start, Menu or Options) on a controller. Room: ~16 characters.
pad-control-start = Start button
# Context: Name of the central system button (Guide or Home) on a controller. Room: ~16 characters.
pad-control-guide = Guide button
# Context: Name of the directional pad on a controller. Room: ~16 characters.
pad-control-dpad = D-pad
# Context: Name of the left analog stick on a controller. Room: ~16 characters.
pad-control-left-stick = Left stick
# Context: Name of the right analog stick on a controller. Room: ~16 characters.
pad-control-right-stick = Right stick

## Living-room screens (UX-D2). Read from a sofa: short words, large type.

# Context: Product name at the top-left of every living-room screen. Keep the brand as is. Room: ~12 characters.
living-room-wordmark = TopEmu
# Context: Living-room top bar, the name of the start screen. Room: ~16 characters.
living-room-home = Home
# Context: Living-room Home when the library has no games. Room: ~120 characters over three lines.
living-room-empty = No games yet. Press Start to open the menu and add a folder of games.
# Context: Living-room Home, the caption under the focused shelf naming the shelf below it. $shelf is a shelf name such as "Mega Drive". Room: ~40 characters.
living-room-next-shelf = Next: { $shelf }
# Context: Living-room Home shelf of the games played last, with their latest save states. Room: ~24 characters.
living-room-shelf-continue = Continue playing
# Context: Living-room Home shelf of the games added to the library last. Room: ~24 characters.
living-room-shelf-recent = Recently added
# Context: Living-room Home shelf of the games the player marked as favourites. Room: ~24 characters.
living-room-shelf-favourites = Favourites
# Context: Living-room badge under a game's title when the player marked it as a favourite. Room: ~16 characters.
living-room-favourite-badge = Favourite
# Context: Living-room game page status while the game starts. Room: ~16 characters.
living-room-starting = Starting…

# Context: Living-room button hint: the controller button that opens the selected game's page. Room: ~10 characters.
living-room-hint-open = Open
# Context: Living-room button hint: the controller button that activates the selected item. Room: ~10 characters.
living-room-hint-select = Select
# Context: Living-room button hint: the shoulder buttons that jump between console shelves. Room: ~10 characters.
living-room-hint-consoles = Consoles
# Context: Living-room button hint: the controller button that opens search. Room: ~10 characters.
living-room-hint-search = Search
# Context: Living-room button hint: the controller button that opens the menu. Room: ~10 characters.
living-room-hint-menu = Menu
# Context: Living-room button hint in the picture viewer: the D-pad moves to the previous or next picture. Room: ~10 characters.
living-room-hint-browse = Browse

# Context: Living-room game page button: start the game from its latest save state. Room: ~14 characters.
living-room-action-continue = Continue
# Context: Living-room game page button: start the game from the beginning. Room: ~14 characters.
living-room-action-play = Play
# Context: Living-room game page button: mark the game as a favourite. Room: ~24 characters.
living-room-action-favourite = Add to favourites
# Context: Living-room game page button: unmark the game as a favourite. Room: ~24 characters.
living-room-action-unfavourite = Remove favourite
# Context: Living-room game page button: set up the controllers for this game. Room: ~14 characters.
living-room-action-controllers = Controllers
# Context: Living-room game page section of the game's save states. Room: ~16 characters.
living-room-section-states = Save states
# Context: Living-room game page section of the game's music tracks. Room: ~16 characters.
living-room-section-soundtrack = Soundtrack
# Context: Living-room game page section of the game's box art and screenshots. Room: ~16 characters.
living-room-section-pictures = Pictures
# Context: Living-room game page section of the running game's cheats. Room: ~16 characters.
living-room-section-cheats = Cheats
# Context: Living-room save state tile. $number is the slot number, 1 to 10. Room: ~10 characters.
living-room-slot = Slot { $number }
# Context: Living-room soundtrack tile of a track with no name. $number counts from 1. Room: ~12 characters.
living-room-track = Track { $number }
# Context: Living-room soundtrack tile state of the track playing now. Room: ~10 characters.
living-room-track-playing = Playing
# Context: Living-room soundtrack tile state of the selected track while paused. Room: ~10 characters.
living-room-track-paused = Paused
# Context: Living-room cheat tile state: the cheat is on. Room: ~6 characters.
living-room-cheat-on = On
# Context: Living-room cheat tile state: the cheat is off. Room: ~6 characters.
living-room-cheat-off = Off
# Context: Living-room picture viewer, which picture of how many. Room: ~12 characters.
living-room-picture-position = { $index } of { $count }

# Context: Living-room list answer that leaves the screen without choosing. Room: ~24 characters.
living-room-back = Back
# Context: Living-room first run, title of the language screen. Room: ~30 characters.
living-room-first-run-language-title = Choose your language
# Context: Living-room first run, the language screen's explanation. Room: ~120 characters.
living-room-first-run-language-message = You can change it later in Settings.
# Context: Living-room first run, title of the screen that asks for the games folder. Room: ~30 characters.
living-room-first-run-folders-title = Where are your games?
# Context: Living-room first run, the folders screen's explanation. Room: ~160 characters.
living-room-first-run-folders-message = Choose the folder that holds your game files. TopEmu lists every game it finds there and never changes the files.
# Context: Living-room first run answer that opens the folder browser. Room: ~30 characters.
living-room-first-run-choose-folder = Choose a folder
# Context: Living-room first run answer that skips choosing a folder. Room: ~30 characters.
living-room-first-run-skip = Skip for now
# Context: Living-room first run, title of the controllers screen. Room: ~30 characters.
living-room-first-run-pads-title = Your controller is ready
# Context: Living-room first run, the controllers screen's explanation. Room: ~160 characters.
living-room-first-run-pads-message = Use it to move through the library. You can change its buttons later from any game's Controllers button.
# Context: Living-room first run answer that ends the first run and shows Home. Room: ~30 characters.
living-room-first-run-done = Start playing
# Context: Living-room title when a game needs a BIOS file that is missing. Room: ~40 characters.
living-room-bios-title = A BIOS file is missing
# Context: Living-room missing BIOS explanation. $system is a console name; $detail is a sentence that names the BIOS file and its SHA-1 hash. Room: ~240 characters.
living-room-bios-message = { $system } needs a BIOS file. { $detail } Choose the folder that holds it.
# Context: Living-room missing BIOS answer that opens the folder browser. Room: ~30 characters.
living-room-bios-choose = Choose the BIOS folder
# Context: Living-room title when the player must choose which disc or file to start. Room: ~40 characters.
living-room-media-title = Choose what to start
# Context: Living-room title when a game could not start. Room: ~40 characters.
living-room-launch-error-title = The game could not start
# Context: Living-room answer that tries to start the game again. Room: ~30 characters.
living-room-retry = Try again
# Context: Living-room answer that opens the folder browser to pick a different game file. Room: ~30 characters.
living-room-choose-file = Choose another file
# Context: Living-room title when Continue started the game but could not load its save state. Room: ~40 characters.
living-room-continue-failed-title = Your save could not be loaded
# Context: Living-room answer that starts the game from the beginning instead. Room: ~30 characters.
living-room-play-from-start = Play from the start

# Context: Living-room folder browser title when choosing a folder of games. Room: ~30 characters.
living-room-folders-title-library = Choose a games folder
# Context: Living-room folder browser title when choosing the BIOS folder. Room: ~30 characters.
living-room-folders-title-bios = Choose the BIOS folder
# Context: Living-room folder browser title when choosing one game file. Room: ~30 characters.
living-room-folders-title-file = Choose a game file
# Context: Living-room folder browser, the message at the starting places (home folder, drives). Room: ~80 characters.
living-room-folders-places = Start from one of these places.
# Context: Living-room folder browser when there is no place to start from. Room: ~80 characters.
living-room-folders-none = No folders are available.
# Context: Living-room folder browser when the folder shown holds nothing to choose. Room: ~80 characters.
living-room-folders-empty = This folder has nothing to choose.
# Context: Living-room folder browser row that chooses the folder shown. Room: ~30 characters.
living-room-folders-use = Use this folder
# Context: Living-room folder browser row that shows the parent folder. Room: ~30 characters.
living-room-folders-up = Up one level
# Context: Living-room folder browser, what a screen reader adds to a folder row. Room: ~12 characters.
living-room-folders-folder = Folder
# Context: Living-room folder browser, what a screen reader adds to a file row. Room: ~12 characters.
living-room-folders-file = File

## Home menu (UX-D5): Start on any living-room screen.

# Context: Living-room top bar, the name of the menu the Start button opens. Room: ~16 characters.
living-room-menu = Menu
# Context: Living-room Home menu answer that leaves the living room for the desktop interface. Room: ~30 characters.
living-room-menu-desktop = Switch to desktop
# Context: Living-room Home menu answer that brings the game running in the background back. Room: ~30 characters.
living-room-menu-return = Return to game
# Context: Living-room Home menu answer that quits the application. Keep the brand as is. Room: ~30 characters.
living-room-menu-quit = Quit TopEmu
