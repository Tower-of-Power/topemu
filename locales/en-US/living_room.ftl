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

## The quick menu over a running game (UX-D3, ADR-0024 §6).

# Context: Living-room button hint on Home and a game page while a game runs in the background: Guide returns to it. Room: ~16 characters.
living-room-hint-return = Back to game
# Context: Living-room button hint: the D-pad moves between items. Room: ~10 characters.
living-room-hint-move = Move
# Context: Living-room quick menu button hint: closes the menu and plays on. Room: ~10 characters.
living-room-hint-resume = Resume
# Context: Living-room save states button hint: the button that saves into the selected slot. Room: ~10 characters.
living-room-hint-save = Save
# Context: Living-room save states button hint: the button that loads the selected slot and plays. Room: ~10 characters.
living-room-hint-load = Load
# Context: Living-room display options button hint: the buttons that change the selected option. Room: ~10 characters.
living-room-hint-change = Change
# Context: Living-room game page button while the game runs in the background: bring it back in front. Room: ~14 characters.
living-room-action-resume = Resume
# Context: Living-room quick menu action: close the menu and play on. Room: ~24 characters.
living-room-quick-resume = Resume
# Context: Living-room quick menu action: save the game's state into the selected slot. Room: ~24 characters.
living-room-quick-save-state = Save state
# Context: Living-room quick menu action: load the selected slot's state and play. Room: ~24 characters.
living-room-quick-load-state = Load state
# Context: Living-room quick menu action: open every save slot with its picture. Room: ~24 characters.
living-room-quick-states = All save states
# Context: Living-room quick menu action: step the game back one moment. Room: ~24 characters.
living-room-quick-rewind = Rewind
# Context: Living-room quick menu action: restart the game, like the console's reset button. Room: ~24 characters.
living-room-quick-reset = Reset
# Context: Living-room quick menu action and panel title: which controller each player uses. Room: ~24 characters.
living-room-quick-controllers = Controllers
# Context: Living-room quick menu action and panel title: picture options that change while playing. Room: ~24 characters.
living-room-quick-display = Display
# Context: Living-room quick menu action: open the full settings over the paused game. Room: ~24 characters.
living-room-quick-settings = Settings
# Context: Living-room quick menu action: leave the game paused in the background and show Home. Room: ~24 characters.
living-room-quick-back-home = Back to Home
# Context: Living-room quick menu action and confirmation answer: end the game. Room: ~24 characters.
living-room-quick-quit = Quit game
# Context: Living-room quick menu subtitle while the game is still pausing; nothing can be chosen yet. Room: ~40 characters.
living-room-quick-pausing = Pausing…
# Context: Living-room quick menu subtitle. $facts is the console, year and region line, possibly empty. Room: ~60 characters.
living-room-quick-paused = Paused · { $facts }
# Context: Living-room quick menu subtitle when the game has no console, year or region line. Room: ~20 characters.
living-room-quick-paused-plain = Paused
# Context: Living-room quick menu, label above the running game's name. Room: ~20 characters.
living-room-quick-now-playing = Now playing
# Context: Living-room quick menu: a save waits until the game runs again to be written. $number is the slot number. Room: ~60 characters.
living-room-quick-save-queued = Slot { $number } saves when the game resumes
# Context: Living-room save state tile: its save waits until the game runs again. Room: ~24 characters.
living-room-quick-save-queued-short = Saves on resume
# Context: Living-room save state tile of a slot that holds a state with no known save time. Room: ~16 characters.
living-room-quick-slot-saved = Saved
# Context: Living-room save state tile of a slot with no state. Room: ~16 characters.
living-room-quick-slot-empty = Empty
# Context: Living-room Controllers panel when the running game has no player rows to change. Room: ~120 characters.
living-room-quick-controllers-none = This game has no controllers to set here. Use Settings for its controls.
# Context: Living-room Controllers panel button: give this player the controller that presses it. Room: ~24 characters.
living-room-quick-use-controller = Use this controller
# Context: Living-room Controllers panel button: exchange controllers with another player. $player is that player's name, such as "Player 2". Room: ~24 characters.
living-room-quick-swap = Swap with { $player }
# Context: Living-room Display panel option: scale the picture by whole multiples only. Room: ~30 characters.
living-room-quick-integer-scaling = Integer scaling
# Context: Living-room Display panel option: the picture effect, such as scanlines. Room: ~30 characters.
living-room-quick-shader = Shader
# Context: Living-room Display panel value of an option that is on. Room: ~8 characters.
living-room-quick-value-on = On
# Context: Living-room Display panel value of an option that is off, and the shader preset Off. Room: ~8 characters.
living-room-quick-value-off = Off
# Context: Living-room question before ending a game. $title is the game's name. Room: ~40 characters.
living-room-quick-quit-title = Quit { $title }?
# Context: Living-room question before ending a game, its explanation. Room: ~120 characters.
living-room-quick-quit-message = Progress since your last save will be lost.
# Context: Living-room answer that keeps the game running instead of quitting. Room: ~24 characters.
living-room-quick-keep-playing = Keep playing

## Home menu (UX-D5): Start on any living-room screen.

# Context: Living-room top bar, the name of the menu the Start button opens. Room: ~16 characters.
living-room-menu = Menu
# Context: Living-room Home menu answer that leaves the living room for the desktop interface. Room: ~30 characters.
living-room-menu-desktop = Switch to desktop
# Context: Living-room Home menu answer that brings the game running in the background back. Room: ~30 characters.
living-room-menu-return = Return to game
# Context: Living-room Home menu answer that quits the application. Keep the brand as is. Room: ~30 characters.
living-room-menu-quit = Quit TopEmu
