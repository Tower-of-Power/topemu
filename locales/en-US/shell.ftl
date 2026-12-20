# SPDX-License-Identifier: MPL-2.0
### Shell: the menu bar, toolbar and status line around the game.
### Source catalogue (en-US). Every message carries a "# Context:" comment
### saying where it appears and how much room it has (ADR-0023).

# The product name. A term: never translated, referenced as { -product-name }.
-product-name = TopEmu

## Game menu (UX-A2): opening, the session, states and Quit.

# Context: Menu bar title of the Game menu. Room: ~10 characters.
shell-menu-game = Game
# Context: Game menu item that opens the game file picker. The toolbar button says the same without the ellipsis. Room: ~24 characters.
shell-menu-open-game = Open game…
# Context: Game menu submenu that lists the consoles that start on their BIOS alone, without a game. Also heads the library systems list's context menu. Room: ~32 characters.
shell-menu-start-console = Start console without a game
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to the USA, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-usa = Mega LD (USA)
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to Japan, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-japan = Mega LD (Japan)
# Context: Item of Start console without a game: a Neo Geo CD with no disc. Room: ~24 characters.
shell-menu-console-neo-geo-cd = Neo Geo CD
# Context: Game menu submenu, shown only with a disc drive: the tray and the discs. Room: ~16 characters.
shell-menu-disc = Disc
# Context: Game menu item that steps the game back, as the toolbar's Rewind button does. Same text as that button. Room: ~16 characters.
shell-menu-rewind = Rewind
# Context: Game menu item that turns fast-forward on or off. Same text as the toolbar button. Room: ~16 characters.
shell-menu-fast-forward = Fast-forward
# Context: Game menu item that saves the state to the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-save-state = Save state
# Context: Game menu item that loads the state of the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-load-state = Load state
# Context: Accessible description of Save state and Load state: the slot they act on. Read by screen readers only.
shell-menu-state-slot = Slot { $slot }
# Context: Game menu item that opens the state slots dialog. Room: ~24 characters.
shell-menu-state-slots = State slots…
# Context: Title of the dialog that lists the state slots, with their pictures. Room: ~24 characters.
shell-slots-title = State slots
# Context: Game menu item that saves a screenshot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-screenshot = Screenshot
# Context: Game menu item that quits the application. Room: ~24 characters.
shell-menu-quit = Quit

## Settings menu. Migrated in UX-B1.

# Context: Settings menu item that opens the global Settings window. Room: ~24 characters.
shell-menu-open-settings = Open settings…
# Context: Settings menu item that opens Settings on the Controls page. Same name as the page. Room: ~24 characters.
shell-menu-controls = Controls

## View menu (UX-A2).

# Context: View menu item that hides every part of the interface but the game, for screen capture (OBS and the like). Escape brings it back. Room: ~32 characters.
shell-menu-hide-interface = Hide interface (for capture)
# Context: View menu item and command palette entry that switches to the living room, the full-screen interface for a TV and a controller (UX-D5). Room: ~24 characters.
shell-menu-living-room = Living room

## Tools menu (UX-A2).

# Context: Tools menu item that looks up fan-made ROM hacks of the running game. Never the emulator's Accuracy workarounds. Room: ~24 characters.
shell-menu-rom-hacks = ROM hacks…

## Status line chips (UX-A2).

# Context: Status line chip shown when one emulator approximation (HACK-00xx) was used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workaround = Accuracy workaround
# Context: Status line chip shown when several emulator approximations (HACK-00xx) were used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workarounds = Accuracy workarounds

## Quiet play (UX-A3).

# Context: Status line chip of the Player view with no game running, in place of "Ready": how many games the library lists. Room: ~16 characters.
shell-chip-game-count = { $count ->
        [0] No games
        [one] { $count } game
       *[other] { $count } games
    }
# Context: Notice over the paused game after the player asked to save the state while no completed picture exists (just after loading a state). The save is written by itself as soon as the game runs again. Room: ~60 characters.
shell-notice-save-queued = Slot { $slot } is saved when the game resumes.

## Quick menu and background session (UX-A4).

# Context: Game menu item that keeps the running game alive and paused and shows the library in front of it. Also the quick menu's last item. Room: ~24 characters.
shell-menu-back-to-library = Back to library
# Context: Game menu item, in place of Back to library while a game waits behind the library: brings it back in front. Room: ~24 characters.
shell-menu-return-to-game = Return to game
# Context: Title of the quick menu that Escape or the controller's Guide button opens over the paused game. Room: ~24 characters.
shell-quick-menu-title = Quick menu
# Context: Quick menu item that closes the menu and lets the game run again. Room: ~24 characters.
shell-quick-menu-resume = Resume
# Context: Quick menu item that restarts the game, as the console's reset button does. Room: ~24 characters.
shell-quick-menu-reset = Reset
# Context: Quick menu item that opens the Settings window over the game. Room: ~24 characters.
shell-quick-menu-settings = Settings
# Context: Line in the quick menu while the game finishes its picture and pauses, before the items appear (a fraction of a second). Room: ~32 characters.
shell-quick-menu-pausing = Pausing the game…
# Context: Line in the quick menu after Save state was chosen when no completed picture existed: the save is written as soon as the game runs again. Room: ~40 characters.
shell-quick-menu-save-queued = Saving when the game resumes
# Context: Controller hint at the foot of the quick menu, after the D-pad's name or glyph: moving between items. Room: ~10 characters.
shell-quick-menu-hint-move = Move
# Context: Controller hint at the foot of the quick menu, after the South button's glyph: choosing the selected item. Room: ~10 characters.
shell-quick-menu-hint-select = Select
# Context: Controller hint at the foot of the quick menu, after the East button's glyph: closing the menu and playing on. Room: ~10 characters.
shell-quick-menu-hint-resume = Resume
# Context: What a screen reader says for one controller hint of the quick menu; $control is the control named by its position ("South button"), $action one of the hint words above. Read by screen readers only.
shell-quick-menu-hint = { $control }: { $action }
# Context: Label at the start of the strip on top of the library while a game waits behind it, before the game's title. Room: ~16 characters.
shell-now-playing = Now playing
# Context: Button of the Now playing strip that brings the waiting game back in front. Room: ~12 characters.
shell-now-playing-resume = Resume
# Context: Button of the Now playing strip that ends the waiting game, as Game > Stop does. Room: ~12 characters.
shell-now-playing-stop = Stop
# Context: What a screen reader says for the Now playing strip; $title is the waiting game's title. Read by screen readers only.
shell-now-playing-region = Now playing: { $title }

## Help menu. Migrated in UX-B1.

# Context: Help menu item that opens the About dialog. Room: ~24 characters.
shell-menu-about = About { -product-name }

## Audio output notices (UX-A9).

# Context: Notice when the chosen audio output device cannot be opened; $device is its name; $error is the system's reason. Room: one line.
shell-audio-device-fallback = { $device } is not available ({ $error }). Sound plays on the system default.
# Context: Notice when the chosen audio output device is unplugged while playing; $device is its name. Room: one line.
shell-audio-device-unplugged = { $device } was disconnected. Sound moved to the system default.
# Context: Notice when the chosen audio driver does not start; $driver is its name; $error is SDL's reason. Room: one line.
shell-audio-driver-failed = The { $driver } audio driver did not start ({ $error }). The automatic driver is used.
# Context: Notice when an audio output change is made while the Music editor owns the output. Room: one line.
shell-audio-change-after-music = The audio output changes when you close Music.
# Context: Notice when the audio output cannot be reopened after a change; $error is the system's reason. Room: one line.
shell-audio-reopen-failed = The audio output could not be reopened: { $error }

## Command palette (UX-A6).

# Context: Title of the command palette, the searchable list of commands that Ctrl+K (⌘K on macOS) opens over the window. Room: ~24 characters.
shell-palette-title = Command palette
# Context: Accessible name of the command palette's search box. Read by screen readers only.
shell-palette-search = Search commands
# Context: Placeholder text in the empty search box of the command palette. Room: ~40 characters.
shell-palette-search-hint = Type to filter commands
# Context: Line in the command palette when no command matches the search text. Room: ~32 characters.
shell-palette-empty = No commands match
# Context: Keyboard hint at the foot of the command palette. Room: one line.
shell-palette-hint = Up and Down move, Enter runs, Escape closes
# Context: Section name at the right of a command palette row, and searched with it: the Game menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-game = Game
# Context: Section name at the right of a command palette row: the Settings menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-settings = Settings
# Context: Section name at the right of a command palette row: the View menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-view = View
# Context: Section name at the right of a command palette row: the Tools menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-tools = Tools
# Context: Section name at the right of a command palette row: the Debug menu's commands (Developer view only). Same as the menu title. Room: ~10 characters.
shell-palette-section-debug = Debug
# Context: Section name at the right of a command palette row: the Help menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-help = Help
# Context: Command palette row that chooses a cassette recording for the Atari 2600 Supercharger. Same as the Game menu item. Room: ~32 characters.
shell-palette-open-tape = Open tape…
# Context: Command palette row that opens the Neo Geo memory card and cabinet manager. Same as the Game menu item. Room: ~32 characters.
shell-palette-neo-geo-manager = Memory card & cabinet…
# Context: Command palette row that opens the RetroAchievements drawer. Same as the Game menu item. Room: ~32 characters.
shell-palette-achievements = Achievements
# Context: Command palette row that ends the running game, as Game > Stop does. Room: ~32 characters.
shell-palette-stop = Stop
# Context: Command palette row that opens Settings on the BIOS page. Same as the Settings menu item. Room: ~32 characters.
shell-palette-bios = BIOS…
# Context: Command palette row that opens the settings of the running or selected game. Same as the Settings menu item. Room: ~32 characters.
shell-palette-game-settings = Game settings…
# Context: Command palette row that scans the library folders again. Same as the View menu item. Room: ~32 characters.
shell-palette-refresh-library = Refresh library
# Context: Command palette row that shows or hides the toolbar, as the View menu's Toolbar check box does. Room: ~32 characters.
shell-palette-toolbar = Show or hide the toolbar
# Context: Command palette row that shows or hides the cheats panel, as the View menu's Cheats check box does. Room: ~32 characters.
shell-palette-cheats = Show or hide cheats
# Context: Command palette row, Developer view only, that shows or hides the performance panel, as the View menu's Performance check box does. Room: ~40 characters.
shell-palette-performance-panel = Show or hide the performance panel
# Context: Command palette row that enters or leaves fullscreen. Same as the View menu item. Room: ~32 characters.
shell-palette-fullscreen = Fullscreen
# Context: Command palette row that turns integer scaling of the picture on or off. Same as the View menu item. Room: ~32 characters.
shell-palette-integer-scaling = Integer scaling
# Context: Command palette row, shown only while the shader is off after a failure, that tries the chosen shader again. Room: ~32 characters.
shell-palette-retry-shader = Turn the shader back on
# Context: Command palette row, Developer view only, that opens the Music editor. Same as the Tools menu item. Room: ~32 characters.
shell-palette-music = Music
# Context: Command palette row, Developer view only, that chooses a second game to run beside the current one. Same as the Tools menu item. Room: ~40 characters.
shell-palette-compare = Compare with another game…
# Context: Command palette row, shown while two games are compared, that ends the comparison. Same as the Tools menu item. Room: ~32 characters.
shell-palette-leave-compare = Leave compare
# Context: Command palette row, Developer view only, that records 120 seconds of performance data. Same as the Debug menu item. Room: ~40 characters.
shell-palette-record-performance = Record performance (120 s)
# Context: Command palette row, Developer view only, shown while a performance recording runs: it stops the recording. Room: ~40 characters.
shell-palette-stop-recording = Stop performance recording
# Context: Command palette row, Developer view only, that opens the debugger workspace beside the game. Same as the Debug menu item. Room: ~32 characters.
shell-palette-open-debugger = Open debugger
# Context: Command palette row, Developer view only, shown while the debugger workspace is open: it closes it. Room: ~32 characters.
shell-palette-close-debugger = Close debugger
# Context: Command palette row, Developer view only, that opens the debugger with one layout preset; $preset is the preset's name (Debug, Graphics or Audio, below). Room: ~40 characters.
shell-palette-debugger-preset = Debugger layout: { $preset }
# Context: Command palette row, Developer view only, that opens a memory window. Same as the Debug menu item. Room: ~32 characters.
shell-palette-memory = Memory
# Context: Command palette row, Developer view only, that opens the event viewer. Same as the Debug menu item. Room: ~32 characters.
shell-palette-event-viewer = Event viewer
# Context: Command palette row, Developer view only, shown while the event viewer is open: it closes it. Room: ~32 characters.
shell-palette-close-event-viewer = Close event viewer
# Context: Command palette row, Developer view only, that turns integrity mode on (no debugger, no state edits). Same as the Debug menu item. Room: ~32 characters.
shell-palette-integrity-on = Enable integrity mode
# Context: Command palette row, Developer view only, shown while integrity mode is on: it turns it off. Room: ~32 characters.
shell-palette-integrity-off = Disable integrity mode
# Context: Command palette row in the Player view that switches to the Developer view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-on = Show developer tools
# Context: Command palette row in the Developer view that switches back to the Player view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-off = Hide developer tools

## Debugger layout presets (UX-A6).

# Context: Label before the three layout preset buttons at the top of the debugger workspace, and the accessible name of the group. Room: ~12 characters.
shell-debugger-layout = Layout
# Context: Debugger layout preset button: the CPU workspace (registers, memory, listing, breakpoints). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-debug = Debug
# Context: Debugger layout preset button: the graphics viewers (raster, sprite chip, video hardware). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-graphics = Graphics
# Context: Debugger layout preset button: the sound chip viewers. Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-audio = Audio
# Context: Tooltip of the Debug layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-debug-description = Registers, memory, the listing and breakpoints, following the program counter
# Context: Tooltip of the Graphics layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-graphics-description = The video chip's viewer for this system: raster, sprites or tiles
# Context: Tooltip of the Audio layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-audio-description = The sound chip's viewer for this system
