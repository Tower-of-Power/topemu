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
# Context: Living-room game page status while the game waits for a file that a cloud service downloads; $file is the file's name, never translated. Room: one line.
living-room-downloading = Downloading { $file } from the cloud…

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
# Context: Living-room button hint in the quick menu's display options and in Settings: the buttons that change the selected option or step a setting to its next value. Room: ~10 characters.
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
# Context: Living-room quick menu action: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
living-room-quick-console-panel = Console controls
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
# Context: Living-room Home menu answer that opens the living room's Settings screen. Room: ~30 characters.
living-room-menu-settings = Settings

## Settings, Controllers and Search (UX-D4): the settings tree, player
## controls and an on-screen keyboard, driven by a pad.

# Context: Living-room button hint: the D-pad steps the focused setting left or right. Room: ~10 characters.
living-room-hint-adjust = Adjust
# Context: Living-room button hint: the shoulder buttons show the next tab of settings. Room: ~10 characters.
living-room-hint-tabs = Tabs
# Context: Living-room button hint: Guide cancels the wait for a button press. Room: ~10 characters.
living-room-hint-cancel = Cancel
# Context: Living-room button hint: Guide leaves the controller test. Room: ~12 characters.
living-room-hint-stop-test = Stop test
# Context: Living-room button hint: the shoulder buttons show the next player's buttons. Room: ~10 characters.
living-room-hint-player = Next player
# Context: Living-room button hint: the shoulder buttons move between player cards. Room: ~10 characters.
living-room-hint-players = Players
# Context: Living-room button hint: the button that types the focused key of the on-screen keyboard. Room: ~10 characters.
living-room-hint-type = Type
# Context: Living-room button hint: the button that deletes the last character typed. Room: ~10 characters.
living-room-hint-delete = Delete
# Context: Living-room button hint: the button that types a space. Room: ~10 characters.
living-room-hint-space = Space
# Context: Living-room button hint: the triggers jump to the games of the next or previous letter. Room: ~12 characters.
living-room-hint-letter = Jump to letter

# Context: Living-room Settings screen title. Room: ~20 characters.
living-room-settings-title = Settings
# Context: Living-room Settings, the value of a setting that is on. Room: ~8 characters.
living-room-settings-on = On
# Context: Living-room Settings, the value of a setting that is off. Room: ~8 characters.
living-room-settings-off = Off
# Context: Living-room Settings, a value in percent, such as a volume or an interface scale. Room: ~8 characters.
living-room-settings-percent = { $percent }%
# Context: Living-room Settings, a duration in milliseconds, such as the audio latency. Room: ~10 characters.
living-room-settings-milliseconds = { $milliseconds } ms
# Context: Living-room Settings page: the game folders and pictures. Room: ~20 characters.
living-room-settings-page-library = Library
# Context: Living-room Settings page: volume and audio output. Room: ~20 characters.
living-room-settings-page-audio = Audio
# Context: Living-room Settings page: video output. Room: ~20 characters.
living-room-settings-page-video = Video
# Context: Living-room Settings page: interface size, TV margins, motion and language. Room: ~20 characters.
living-room-settings-page-display = Display
# Context: Living-room Settings, motion value: follow the operating system's reduce-motion setting. Room: ~20 characters.
living-room-settings-motion-os = Follow the system
# Context: Living-room Settings, motion value: all animations. Room: ~20 characters.
living-room-settings-motion-full = Full
# Context: Living-room Settings, motion value: fewer animations. Room: ~20 characters.
living-room-settings-motion-reduced = Reduced
# Context: Living-room Settings row that adds a games folder with the controller folder browser. Room: ~30 characters.
living-room-settings-add-folder = Add a games folder
# Context: Living-room Settings help line for adding a games folder. Room: ~90 characters.
living-room-settings-add-folder-help = Choose a folder of games with the controller. Its games join the library.
# Context: Living-room Settings row that scans the games folders again. Room: ~30 characters.
living-room-settings-rescan = Scan folders again
# Context: Living-room Settings, the value shown while the folders are being scanned. Room: ~16 characters.
living-room-settings-scanning = Scanning…
# Context: Living-room Settings help line for scanning the folders again. Room: ~90 characters.
living-room-settings-rescan-help = Looks for games added to or removed from your folders.
# Context: Living-room Settings row: download box art and screenshots from the internet. Room: ~30 characters.
living-room-settings-pictures = Download pictures
# Context: Living-room Settings help line for downloading pictures. Room: ~90 characters.
living-room-settings-pictures-help = Box art, screenshots and backgrounds for your games, kept on this computer.
# Context: Living-room Settings row: look games up in the online games database. Room: ~30 characters.
living-room-settings-online = Online game details
# Context: Living-room Settings help line for the online games database. Room: ~90 characters.
living-room-settings-online-help = Looks up names, years and pictures of your games online.
# Context: Living-room Settings, a folder row's value after the first press: the next press removes it. Room: ~24 characters.
living-room-settings-remove-again = Press again to remove
# Context: Living-room Settings help line for a games folder row. Room: ~90 characters.
living-room-settings-folder-help = Press twice to remove this folder from the library. Its files stay where they are.
# Context: Living-room Settings row: the volume of everything TopEmu plays. Room: ~30 characters.
living-room-settings-volume = Volume
# Context: Living-room Settings help line for the volume. Room: ~90 characters.
living-room-settings-volume-help = Left and right turn it down and up.
# Context: Living-room Settings row: silence all sound. Room: ~30 characters.
living-room-settings-mute = Mute
# Context: Living-room Settings help line for mute. Room: ~90 characters.
living-room-settings-mute-help = Silences every game and the interface.
# Context: Living-room Settings row: the speakers or headphones sound plays on. Room: ~30 characters.
living-room-settings-device = Audio output
# Context: Living-room Settings, audio output value: the operating system's default device. Room: ~24 characters.
living-room-settings-device-default = System default
# Context: Living-room Settings help line for the audio output. Room: ~90 characters.
living-room-settings-device-help = Where the sound plays. It changes at once.
# Context: Living-room Settings row: how far ahead sound is prepared. Room: ~30 characters.
living-room-settings-latency = Audio latency
# Context: Living-room Settings, audio latency value: chosen automatically. Room: ~16 characters.
living-room-settings-latency-auto = Automatic
# Context: Living-room Settings help line for the audio latency. Room: ~90 characters.
living-room-settings-latency-help = Lower is more responsive; raise it if the sound crackles.
# Context: Living-room Settings row: wait for the display before showing each frame. Room: ~30 characters.
living-room-settings-vsync = Vertical sync
# Context: Living-room Settings help line for vertical sync. Room: ~90 characters.
living-room-settings-vsync-help = Stops picture tearing. Turn it off only if games feel slow to respond.
# Context: Living-room Settings row: how large text and buttons are. Room: ~30 characters.
living-room-settings-scale = Interface size
# Context: Living-room Settings help line for the interface size. Room: ~90 characters.
living-room-settings-scale-help = Makes text and buttons larger or smaller on this screen.
# Context: Living-room Settings row: the empty margin kept around the edges of the TV. Room: ~30 characters.
living-room-settings-safe-area = TV margins
# Context: Living-room Settings help line for the TV margins. Room: ~90 characters.
living-room-settings-safe-area-help = Raise it if the edges of the screen are cut off on your TV.
# Context: Living-room Settings row: how much the interface animates. Room: ~30 characters.
living-room-settings-motion = Motion
# Context: Living-room Settings help line for motion. Room: ~90 characters.
living-room-settings-motion-help = Reduced keeps the interface still: no growing tiles or sliding shelves.
# Context: Living-room Settings row: the language of the interface. Room: ~30 characters.
living-room-settings-language = Language
# Context: Living-room Settings help line for the language. Room: ~90 characters.
living-room-settings-language-help = Changes the interface language at once.
# Context: Living-room Settings row that opens the controllers screen of a console. Room: ~30 characters.
living-room-settings-controllers = Controllers and buttons
# Context: Living-room Settings help line for the controllers row; $system is a console name. Room: ~90 characters.
living-room-settings-controllers-help = Choose who plays with which controller on { $system }, and set its buttons.
# Context: Living-room Settings help line for a setting that cannot change now; $help is the setting's own help. Room: ~90 characters.
living-room-settings-locked = Locked: { $help }
# Context: Living-room Settings, a page with nothing to set. Room: ~90 characters.
living-room-settings-empty = Nothing to set here.

# Context: Living-room Controllers screen title; $system is a console name. Room: ~40 characters.
living-room-controllers-title = Controllers · { $system }
# Context: Living-room Controllers row: give this player the controller of the next button pressed. Room: ~30 characters.
living-room-controllers-assign = Assign by pressing
# Context: Living-room Controllers help for assigning by press; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-assign-help = Press a button on the controller { $player } should use.
# Context: Living-room Controllers, full-screen prompt while waiting to assign a controller; $player is "Player 1" and so on. Room: ~60 characters.
living-room-controllers-assign-prompt = Press any button on the controller for { $player }
# Context: Living-room Controllers row: exchange controllers with another player; $player is "Player 2" and so on. Room: ~30 characters.
living-room-controllers-swap = Swap with { $player }
# Context: Living-room Controllers help for swapping players; $player is "Player 2" and so on. Room: ~90 characters.
living-room-controllers-swap-help = This player and { $player } exchange controllers.
# Context: Living-room Controllers row: set every button one by one. Room: ~30 characters.
living-room-controllers-guided = Set up all buttons
# Context: Living-room Controllers help for setting up all buttons. Room: ~90 characters.
living-room-controllers-guided-help = Press each button when asked. Guide stops; buttons already set stay set.
# Context: Living-room Controllers, under the prompt during "Set up all buttons": which button of how many. Room: ~60 characters.
living-room-controllers-guided-progress = Button { $step } of { $steps }. Guide stops; buttons already set stay set.
# Context: Living-room Controllers row: light up the buttons each press drives. Room: ~30 characters.
living-room-controllers-test = Test buttons
# Context: Living-room Controllers help for testing buttons. Room: ~90 characters.
living-room-controllers-test-help = Press buttons to see what they do. Guide ends the test.
# Context: Living-room Controllers row: return a player's buttons to the defaults. Room: ~30 characters.
living-room-controllers-reset = Reset to defaults
# Context: Living-room Controllers help for the reset; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-reset-help = { $player } gets the default buttons back.
# Context: Living-room Controllers help for a button row. Room: ~90 characters.
living-room-controllers-binding-help = Select it, then press the button you want for it.
# Context: Living-room Controllers, full-screen prompt while waiting for a button; $action is the console's button, such as "Start"; $player is "Player 1". Room: ~60 characters.
living-room-controllers-press = Press the button for { $action } on { $player }
# Context: Living-room Controllers, under the prompt: how to cancel. Room: ~60 characters.
living-room-controllers-cancel-help = Press Guide to cancel.
# Context: Living-room Controllers, the note after a wait was cancelled. Room: ~60 characters.
living-room-controllers-cancelled = Cancelled. Nothing changed.
# Context: Living-room Controllers, a button row's value while it waits for a press. Room: ~20 characters.
living-room-controllers-waiting = Waiting…
# Context: Living-room Controllers, conflict answer: the other button takes this one's old control. Room: ~30 characters.
living-room-controllers-conflict-swap = Swap the two buttons
# Context: Living-room Controllers, conflict answer: one control presses both buttons. Room: ~30 characters.
living-room-controllers-conflict-keep = Keep both
# Context: Living-room Controllers when the console has no player ports. Room: ~90 characters.
living-room-controllers-empty = This console has no controllers to set.

# Context: Living-room Search screen title. Room: ~20 characters.
living-room-search-title = Search
# Context: Living-room Search, the query box before anything is typed. Room: ~30 characters.
living-room-search-placeholder = Type a game's name
# Context: Living-room Search, on-screen keyboard key that types a space. Room: ~10 characters.
living-room-search-space = Space
# Context: Living-room Search, on-screen keyboard key that deletes the last character. Room: ~8 characters.
living-room-search-delete = Delete
# Context: Living-room Search, on-screen keyboard key that empties the query. Room: ~8 characters.
living-room-search-clear = Clear
# Context: Living-room Search, on-screen keyboard key that moves to the results. Room: ~8 characters.
living-room-search-done = Done
# Context: Living-room Search, how many games match. Room: ~24 characters.
living-room-search-count =
    { $count ->
        [0] No games
        [one] 1 game
       *[other] { $count } games
    }
# Context: Living-room Search, what a screen reader adds to each key: the query so far and how many games match. Room: ~90 characters.
living-room-search-key-help = Search: { $query }. { $count }.
# Context: Living-room Search when no game matches. Room: ~90 characters.
living-room-search-empty = No game's name holds what you typed. Delete a letter or try another word.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Living-room quick menu action, Atari 5200 only: shows the on-screen keypad. Room: ~24 characters.
living-room-quick-keypad = Keypad
