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
# Context: Tools menu item and item of a library game's context menu. Asks for an IPS, BPS, UPS or xdelta file and starts the game with it applied. Room: ~28 characters.
shell-menu-apply-patch-file = Apply patch file…
# Context: Tools menu item, shown while a patched game runs. Asks where to write a copy of the patched ROM. Room: ~28 characters.
shell-menu-export-patched-rom = Export patched ROM…
# Context: Tools menu item. Starts recording the player's input, with the present state of the game, to a movie file. Room: ~28 characters.
shell-menu-record-movie = Record movie from here
# Context: Tooltip of the menu item shell-menu-record-movie. "Saved state" is the same thing as a save state slot. Room: two lines.
shell-menu-record-movie-help = The movie file contains a saved state of the game. A recording from power-on does not.
# Context: Tools menu item. Starts the running game again and records the player's input from that power-on to a movie file. Room: ~28 characters.
shell-menu-record-movie-start = Record movie from power-on
# Context: Tooltip of the menu item shell-menu-record-movie-start. "From here" is the other command, shell-menu-record-movie. Room: two lines.
shell-menu-record-movie-start-help = The movie file contains no saved state of the game. A recording from here does.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: this machine has no recording. Room: two lines.
shell-movie-no-system = Movies of this game cannot be recorded yet.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. $part is the name of an accessory or a chip, such as "XBAND" or "Super Game Boy", and is not translated. Room: two lines.
shell-movie-no-part = Movies cannot be recorded with { $part } yet.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. "Accurate" is the execution profile (execution-exact). Room: two lines.
shell-movie-no-lighter = Movies require Accurate. Choose Accurate in Game settings and reopen the game.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the game uses a modem. Room: two lines.
shell-movie-no-line = A movie cannot hold what comes over the modem line.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: several consoles run together over a link cable. Room: two lines.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: cheats are on. Room: two lines.
shell-movie-no-cheats = Cheats have changed this game. Record from power-on instead.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the user changed the game's memory in the debugger, or used a cheat that is off now. Room: two lines.
shell-movie-no-modified = The debugger or a cheat changed this game. Record from power-on instead.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list, for "Record movie from power-on": the game runs from a patch or another source that is not a file alone. Room: two lines.
shell-movie-no-restart = This game cannot be started again from its file. Record from here instead.
# Context: Tools menu item while a movie records. Ends the recording and writes the file. Room: ~28 characters.
shell-menu-stop-movie = Stop and save movie
# Context: Tools menu item while a movie plays. Ends the playback; the game goes on live. Room: ~28 characters.
shell-menu-stop-playback = Stop movie playback
# Context: Tools menu item. Asks for a movie file and plays it on the running game. Room: ~28 characters.
shell-menu-play-movie = Play movie…

## Input roll

# Context: Tools menu and title of the movie input editor.
shell-roll-title = Input roll
# Context: Short label in the movie input editor.
shell-roll-current = Current turn { $turn }
# Context: The edit invalidated the displayed machine state.
shell-roll-stale = Seek to refresh the preview
# Context: Movie end turn and number of timeline edits.
shell-roll-counts = End { $end } · Rerecords { $count }
# Context: Writes the entire edited movie and ends the paused preview.
shell-roll-finish = Save movie and close
# Context: Short label in the movie input editor.
shell-roll-turn = Turn
# Context: Short label in the movie input editor.
shell-roll-show = Show row
# Context: Short label in the movie input editor.
shell-roll-seek = Seek
# Context: Short label in the movie input editor.
shell-roll-markers = Markers
# Context: Short label in the movie input editor.
shell-roll-hold = Keep buttons held
# Context: Short label in the movie input editor.
shell-roll-insert = Insert rows
# Context: Short label in the movie input editor.
shell-roll-delete = Delete rows
# Context: Short label in the movie input editor.
shell-roll-marker = Marker
# Context: Short label in the movie input editor.
shell-roll-set = Set marker
# Context: Short label in the movie input editor.
shell-roll-remove = Remove marker
# Context: The input roll is waiting for a movie command to finish.
shell-roll-busy = Updating the movie…
# Context: Help above the editable grid. Keep the two symbols.
shell-roll-hint = Select a turn to edit. Click or drag a button to change it. → Current turn   ◆ Keyframe
# Context: Column counting records other than gamepad samples.
shell-roll-others = Other events
# Context: Heading above one group of gamepad buttons. Both numbers start at one.
shell-roll-pad = Seat { $seat } · Port { $port }
# Context: Short label in the movie input editor.
shell-roll-end = End
# Context: Short label in the movie input editor.
shell-roll-apply = Apply sample
# Context: Short label in the movie input editor.
shell-roll-mouse = Mouse
# Context: Short label in the movie input editor.
shell-roll-gun = Light gun
# Context: Short label in the movie input editor.
shell-roll-paddle = Paddle
# Context: Short label in the movie input editor.
shell-roll-device = Controller
# Context: Short label in the movie input editor.
shell-roll-keyboard = Keyboard
# Context: Short label in the movie input editor.
shell-roll-buttons = Buttons
# Context: Short label in the movie input editor.
shell-roll-offscreen = Off screen
# Context: Short label in the movie input editor.
shell-roll-fire = Fire
# Context: Short label in the movie input editor.
shell-roll-held = Pressed
# Context: Short label in the movie input editor.
shell-roll-reset = Reset
# Context: Short label in the movie input editor.
shell-roll-seat = Seat { $seat }
# Context: Short label in the movie input editor.
shell-roll-field = Field
# Context: Help in the read-only field view of linked machines.
shell-roll-live = Live input by field, newest first. Run or step the machines to see their input.

## Status line chips (UX-A2).

# Context: Status line chip shown when one emulator approximation (HACK-00xx) was used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workaround = Accuracy workaround
# Context: Compact status line label for one emulator approximation when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workaround-short = Workaround
# Context: Status line chip shown when several emulator approximations (HACK-00xx) were used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workarounds = Accuracy workarounds
# Context: Compact status line label for several emulator approximations when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workarounds-short = Workarounds

## Quiet play (UX-A3).

# Context: Status line chip of the Player view with no game running, in place of "Ready": how many games the library lists. Room: ~16 characters.
shell-chip-game-count = { $count ->
        [0] No games
        [one] { $count } game
       *[other] { $count } games
    }
# Context: Notice over the paused game after the player asked to save the state while no completed picture exists (just after loading a state). The save is written by itself as soon as the game runs again. Room: ~60 characters.
shell-notice-save-queued = Slot { $slot } is saved when the game resumes.
# Context: Short-lived notice after the player locked time in the compare view. Room: one or two lines.
shell-notice-lock-on = Time is locked. Both games run, pause, rewind and save together.
# Context: Short-lived notice after time was unlocked in the compare view. Room: one line.
shell-notice-lock-off = Time is unlocked. Each game runs on its own.
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-saved = Both screens: saved slot { $slot }
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-loaded = Both screens: loaded slot { $slot }
# Context: Notice when Apply patch file failed; $error is one sentence saying why, sometimes technical and in English. Room: one or two lines.
shell-notice-patch-failed = The patch was not applied. { $error }
# Context: The reason in shell-notice-patch-failed when the game is a disc, a PC-FX program or a Neo Geo set. Room: one or two lines.
shell-notice-patch-not-one-rom = This works on games in one ROM file, not on discs or Neo Geo sets.
# Context: The reason in shell-notice-patch-failed when the patched ROM equals the original. "It" is the patch. Room: one line.
shell-notice-patch-no-change = It does not change this game.
# Context: Notice after a game started with a patch that holds no checksum, such as IPS. Room: two lines.
shell-notice-patch-unchecked = This patch cannot tell if this is the right ROM. If the game misbehaves, try another version of it.
# Context: Short-lived notice after Export patched ROM wrote the file; $file is its name. Room: one line.
shell-notice-patched-rom-exported = Exported { $file }
# Context: Notice when the file chosen for Export patched ROM is the unpatched game itself, which is never overwritten. Room: one or two lines.
shell-notice-patched-rom-original = Choose another file. This is the original game.
# Context: Notice when Export patched ROM ended without a result. Room: one or two lines.
shell-notice-patched-rom-stopped = The patched ROM was not written. The export stopped.
# Context: Notice after a movie recording ended; $file is the file name. Room: one or two lines.
shell-notice-movie-saved = Movie saved: { $file }
# Context: Error when a movie recording could not be written; $error is the reason. Room: one or two lines.
shell-notice-movie-not-saved = The movie was not saved: { $error }
# Context: Error when the game refuses to record or play a movie, or refuses a command during one; $reason is an English phrase. Room: one or two lines.
shell-notice-movie-refused = Movie: { $reason }
# Context: Title of the dialog when a movie stops before its end. Room: ~40 characters.
shell-notice-movie-stopped = The movie stopped
# Context: Notice at the end of a movie that matched everywhere. Room: one line.
shell-notice-movie-reproduced = The movie ended. The game matched it.
# Context: Notice at the end of a movie; $turn is the field of the first difference. Room: one line.
shell-notice-movie-ended-diverged = The movie ended. The game first differed at field { $turn }.
# Context: Notice at the end of a movie that could not be confirmed. Room: one line.
shell-notice-movie-ended-unchecked = The movie ended. The result is not confirmed.
# Context: Follows the notice at the end of a movie. The game runs without the save file. Room: two lines.
shell-notice-movie-go-on = Resume to go on playing. Your save file is not used until you start the game again.
# Context: Dialog line when the game went another way than the movie, seen at field $turn. Room: one line.
shell-notice-movie-diverged = At field { $turn } the game is not where the movie was.
# Context: Dialog line; $turn is the last field where game and movie agreed. Room: one line.
shell-notice-movie-last-match = They last matched at field { $turn }.
# Context: Dialog line when game and movie never agreed. Room: one line.
shell-notice-movie-never-matched = They never matched.
# Context: Dialog line after the one that says when game and movie last matched. $profile is the name of an execution profile, such as execution-exact. Room: one line.
shell-notice-movie-profile = The movie was recorded in the { $profile } profile.
# Context: Last dialog line: what resuming does. Room: one line.
shell-notice-movie-diverged-go-on = Resume to play the rest without comparing.
# Context: Dialog line when the game refused an input of the movie at field $turn; $error is technical. Room: two lines.
shell-notice-movie-event-refused = The game refused an input of the movie at field { $turn }: { $error }
# Context: Reason why a movie cannot play on the running game. Room: one line.
shell-notice-movie-not-here = this game cannot play movies
# Context: Reason why a movie does not play on the running Magnavox Odyssey game: another game card was in the console. Room: one line.
shell-notice-movie-other-card = the movie was made with another card
# Context: Reason why a file does not open as a movie; $error is technical. Room: one line.
shell-notice-movie-unreadable = the file is not a readable movie ({ $error })
# Context: Notice after something failed while time was locked; $error is the technical reason in English. Room: one or two lines.
shell-notice-both-failed = Both screens: that did not work. { $error }
# Context: Title of a dialog: locking or unlocking time was not possible. Room: one line.
shell-notice-lock-refused-title = The Lock time switch was not changed
# Context: Dialog text: why time cannot be locked. Hardcore is the achievements mode without save states. Room: one or two lines.
shell-notice-lock-hardcore = Turn off Hardcore first. Two games on one timeline do not count for achievements.
# Context: Dialog text: why time cannot be locked; $title is a game's name. Room: one or two lines.
shell-notice-lock-media = “{ $title }” runs with media or a core that this mode cannot restart.
# Context: Dialog text: why time cannot be locked or unlocked now; $title is a game's name. Room: one or two lines.
shell-notice-lock-no-state = The place in “{ $title }” could not be kept. Let it run for a moment and try again.
# Context: Short-lived notice when an Atari 5200 game starts on the built-in open BIOS because the original one is not available. Room: one or two lines.
shell-notice-a5200-open-bios = Stock BIOS unavailable. Using the built-in Atari 5200 open BIOS.
# Context: Short-lived notice when the player opens an archive that holds several games and the first one starts; $title is that game's name. Room: two lines.
shell-notice-archive-first = “{ $title }” started, the first of several games in this archive. Add its folder to the library to choose another.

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
# Context: View menu item and command palette row: opens the window for the player's own image over the picture of the game, like the plastic sheets once put on a television. Room: ~32 characters.
shell-menu-screen-overlay = Screen overlay…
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
# Context: Debugger button that steps a Jaguar GPU branch and its delay slot.
shell-debugger-step-delay-slot = Step branch and delay slot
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

## Menu bar titles and the remaining menu items (UX-B1).

# Context: Menu bar title of the Settings menu. Room: ~10 characters.
shell-menu-settings = Settings
# Context: Menu bar title of the View menu. Room: ~10 characters.
shell-menu-view = View
# Context: Menu bar title of the Tools menu. Room: ~10 characters.
shell-menu-tools = Tools
# Context: Menu bar title of the Debug menu, Developer view only. Room: ~10 characters.
shell-menu-debug = Debug
# Context: Menu bar title of the Help menu. Room: ~10 characters.
shell-menu-help = Help
# Context: Menu bar title of the Console menu, shown while an Atari 2600 or 7800 runs: its console switches. Room: ~10 characters.
shell-menu-console = Console
# Context: Game menu item and toolbar button that pauses the running game. Same text in both. Room: ~12 characters.
shell-menu-pause = Pause
# Context: Game menu item and toolbar button that lets the paused game run again. Same text in both. Room: ~12 characters.
shell-menu-resume = Resume
# Context: Game menu item and toolbar button, in place of Reset while an Atari 2600 or 7800 runs: turns the console off and on. Also the first button of the console switches bar. Room: ~12 characters.
shell-menu-power = Power
# Context: Game menu submenu, shown for a 32X cartridge or a game paired with a Mega CD disc: the disc that plays with it. Room: ~24 characters.
shell-menu-mega-cd-pairing = Mega CD pairing
# Context: Game menu submenu for a cartridge that can play with a companion disc. Room: ~24 characters.
shell-menu-companion-disc = Companion disc
# Context: Game menu item, Mega CD and PC Engine: reads the console's backup RAM from a file. Room: ~24 characters.
shell-menu-import-backup-ram = Import backup RAM…
# Context: Game menu item, Mega CD and PC Engine: writes the console's backup RAM to a file. Room: ~24 characters.
shell-menu-export-backup-ram = Export backup RAM…
# Context: Game menu item, PC Engine: reads the Tennokoe Bank save card from a file. Room: ~32 characters.
shell-menu-import-tennokoe-bank = Import Tennokoe Bank…
# Context: Game menu item, PC Engine: writes the Tennokoe Bank save card to a file. Room: ~32 characters.
shell-menu-export-tennokoe-bank = Export Tennokoe Bank…
# Context: Game menu item, PC Engine: reads the Memory Base 128 from a file. Room: ~32 characters.
shell-menu-import-memory-base = Import Memory Base 128…
# Context: Game menu item, PC Engine: writes the Memory Base 128 to a file. Room: ~32 characters.
shell-menu-export-memory-base = Export Memory Base 128…
# Context: Game menu item, GBA e-Reader only: reads a card file and swipes it; e-Reader is the product name. Room: ~24 characters.
shell-menu-scan-ereader-card = Scan e-Reader Card…
# Context: Game menu and command palette item: shows which memory card is in each slot of the console. Room: ~24 characters.
shell-menu-memory-cards = Memory cards…
# Context: Heading of the memory cards of a game, in the Saves tab and as a window title. Room: ~24 characters.
memory-cards-title = Memory cards
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the card that all games of the console share in this slot. Room: ~28 characters.
memory-cards-shared = Shared card
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the shared card of another slot; $slot is its name, such as "Memory card slot 2". Room: ~40 characters.
memory-cards-shared-of = Shared card · { $slot }
# Context: Memory cards of a game (Saves tab and the window over the game): choice, nothing in the slot. Room: ~28 characters.
memory-cards-none = No card
# Context: Memory cards of a game (Saves tab and the window over the game): choice, makes an empty card and puts it in. Room: ~28 characters.
memory-cards-new = New card for this game
# Context: Memory cards of a game (Saves tab and the window over the game): shown in place of a title when the chosen card is not known. Room: ~28 characters.
memory-cards-missing = Unknown card
# Context: Memory cards of a game (Saves tab and the window over the game): a card without a title; $number is an 8-digit hexadecimal identifier. Room: ~28 characters.
memory-cards-numbered = Card { $number }
# Context: Memory cards of a game (Saves tab and the window over the game): button, reads a card from a file and puts it in. Room: ~14 characters.
memory-cards-import = Import…
# Context: Memory cards of a game (Saves tab and the window over the game): button, writes a copy of the card to a file. Room: ~14 characters.
memory-cards-export = Export…
# Context: Memory cards of a game (Saves tab and the window over the game): below a new card, which the game or the console formats. Room: one line.
memory-cards-unformatted = New card. Nothing is saved on it yet.
# Context: Memory cards of a game (Saves tab and the window over the game): how full the card is; $used and $free are counts of blocks, the unit of the console. Room: one line.
memory-cards-blocks = Blocks: { $used } used, { $free } free
# Context: Memory cards of a game (Saves tab and the window over the game): one save on the card; $title is the name that its game gave it, $blocks its size in blocks. Room: one line, cut at the end.
memory-cards-file = { $title } · { $blocks }
# Context: Memory cards of a game (Saves tab): button, deletes the chosen save from the card after a question. Room: ~14 characters.
memory-cards-delete = Delete…
# Context: Memory cards of a game (Saves tab): button, copies the chosen save to the card named above it. Room: ~14 characters.
memory-cards-copy = Copy
# Context: Memory cards of a game (Saves tab): button, moves the chosen save to the card named above it after a question. Room: ~14 characters.
memory-cards-move = Move…
# Context: Memory cards of a game (Saves tab): label of the list of cards that the chosen save can be copied or moved to. Room: ~28 characters.
memory-cards-other-card = Copy or move to
# Context: Memory cards of a game (Saves tab): asked before a save is deleted; $title is the name of the save. Room: a paragraph.
memory-cards-delete-question = Delete “{ $title }” from this card? A copy of the whole card goes to the backups first.
# Context: Memory cards of a game (Saves tab): button that deletes the save, below memory-cards-delete-question. Room: ~14 characters.
memory-cards-delete-confirm = Delete
# Context: Memory cards of a game (Saves tab): asked before a save is moved; $title is the name of the save, $card the title of the other card. Room: a paragraph.
memory-cards-move-question = Move “{ $title }” to “{ $card }”? It is then no longer on this card. Copies of both cards go to the backups first.
# Context: Memory cards of a game (Saves tab): button that moves the save, below memory-cards-move-question. Room: ~14 characters.
memory-cards-move-confirm = Move
# Context: Memory cards of a game (Saves tab): message after a save was deleted. Room: one line.
memory-cards-file-deleted = Deleted the save
# Context: Memory cards of a game (Saves tab): message after a save was copied. Room: one line.
memory-cards-file-copied = Copied the save
# Context: Memory cards of a game (Saves tab): message after a save was moved. Room: one line.
memory-cards-file-moved = Moved the save
# Context: Memory cards of a game (Saves tab): message, the card is in the console of a game that runs, so it does not change. Room: a paragraph.
memory-cards-busy = A running game has this card. Close the game, then try again.
# Context: Memory cards of a game (Saves tab): message, the card changed since its saves were listed. Room: a paragraph.
memory-cards-file-gone = This save is no longer on the card. Look at the list again.
# Context: Memory cards of a game (Saves tab): message, the other card has a save with the same name. Room: a paragraph.
memory-cards-file-there = The other card already has this save. Delete it there first.
# Context: Memory cards of a game (Saves tab): message, a card is new, and a game or the console formats it at the first save. Room: a paragraph.
memory-cards-file-new-card = The other card is new. Save on it from a game first, so that it is formatted.
# Context: Memory cards of a game (Saves tab): message, the save does not fit; $needed and $free are counts of blocks, the unit of the console. Room: a paragraph.
memory-cards-file-full = The other card is too full. The save needs { $needed } blocks, and { $free } are free.
# Context: Memory cards of a game (Saves tab): message, the card or the save on it is damaged, so nothing was changed. Room: a paragraph.
memory-cards-file-damaged = The card or this save is damaged, so nothing was changed.
# Context: Memory cards of a game (Saves tab and the window over the game): the card's own file does not have the size of a card. Room: a paragraph.
memory-cards-damaged = This card cannot be used. Its file has the wrong size.
# Context: Memory cards of a game (Saves tab and the window over the game): the stored choice for the slot cannot be read. Room: a paragraph.
memory-cards-setting = The card chosen for this slot is not known. Choose another.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the chosen card is already in another slot; $slot is that slot's name. Room: a paragraph.
memory-cards-in-use = This card is already in: { $slot }. A card can be in one slot only.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the running console did not take the card; $slot is the slot's name. Room: a paragraph.
memory-cards-refused = The card could not be changed in: { $slot }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has another size than a card; $found and $expected are counts of bytes. Room: a paragraph.
memory-cards-import-size = This file is not a memory card for this console. It has { $found } bytes, and a card has { $expected }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has the size of a card and other contents. Room: a paragraph.
memory-cards-import-other = This file is not a memory card for this console. It has the right size but no card inside.
# Context: Memory cards of a game (Saves tab and the window over the game): message after a copy of the card was written. Room: one line.
memory-cards-exported = Exported the memory card
# Context: Memory cards of a game (Saves tab and the window over the game): message, the copy cannot go into the folder of the program's own saves. Room: a paragraph.
memory-cards-export-live = Choose a folder other than Saves. TopEmu keeps the cards in use there.
# Context: Memory cards of a game (Saves tab and the window over the game): message, a copy was asked for a slot without a card, or with a card that has no file yet. Room: a paragraph.
memory-cards-export-empty = There is no card to export in this slot, or nothing is saved on it yet.
# Context: Message: a state was saved with other memory cards in the console; $number is the state's slot. Room: a paragraph.
memory-cards-state = Slot { $number } was saved with other memory cards in the console.
# Context: Message: a state was saved while a memory card slot was empty; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-empty = Slot { $number } was saved without a card in: { $slot }. Take the card out, then load it again.
# Context: Message: a state was saved with another memory card; $number is the state's slot, $card the title of the card, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-other = Slot { $number } was saved with the card “{ $card }” in: { $slot }. Put that card in, then load it again.
# Context: Message: a state was saved with a memory card that is no longer there; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-missing = Slot { $number } was saved with a card that is no longer here, in: { $slot }.
# Context: Button below memory-cards-state-other: puts that memory card in and loads the state. Room: ~24 characters.
memory-cards-state-put-in = Put it in and load
# Context: Button below memory-cards-state-empty: takes the memory card out and loads the state. Room: ~24 characters.
memory-cards-state-take-out = Take it out and load
# Context: Game menu and command palette item: shows the clock that the console or the cartridge keeps. Room: ~24 characters.
shell-menu-clock = Clock…
# Context: Title of the Clock window over a game: the clock that the console or the cartridge keeps. Room: ~24 characters.
clock-title = Clock
# Context: Clock window over a game: in place of the date, when the clock holds no real date. Room: ~32 characters.
clock-no-date = No valid date
# Context: Clock window over a game: a length of time, or a clock that counts days instead of a date. $days is a count, $time hours, minutes and seconds such as 04:05:06. Room: ~32 characters.
clock-span =
    { $days ->
        [one] { $days } day, { $time }
       *[other] { $days } days, { $time }
    }
# Context: Clock window over a game: where the date came from when the game started. $source is host (the time of this computer), fixed (the fixed date of the settings) or entered (a date typed by the player). Room: one line.
clock-source =
    { $source ->
        [host] Started from this computer's time
        [fixed] Started from the fixed date
       *[entered] Started from a date you entered
    }
# Context: Clock window over a game: how long the game was closed, which its saved clock caught up at the start; $span is clock-span. Room: one line.
clock-away = Moved ahead at the start by: { $span }
# Context: Clock window over a game: button, sets the clock to the time of this computer. Room: ~32 characters.
clock-set-now = Set to now
# Context: Clock window over a game: label of the field where the player types a date and a time. Room: ~32 characters.
clock-set-label = Date and time
# Context: Clock window over a game: button beside that field, sets the clock to the typed date. Room: ~14 characters.
clock-set = Set
# Context: Clock window over a game: below the field when it does not hold a date; $example is a date in the form that the field takes. Room: one line.
clock-set-form = Type a date like { $example }
# Context: Clock window over a game: label of the number and the unit of time to advance the clock by. Room: ~32 characters.
clock-advance-label = Move ahead by
# Context: Clock window over a game: button, moves the clock ahead by that time. Room: ~14 characters.
clock-advance = Advance
# Context: Clock window over a game: choice of the unit beside the number to advance by. $unit is minutes, hours or days. Room: ~12 characters.
clock-unit =
    { $unit ->
        [minutes] minutes
        [hours] hours
       *[days] days
    }
# Context: Clock window over a game: message, the running game did not take the change: a movie plays, or the session allows no changes. Room: a paragraph.
clock-refused = The clock could not be changed. A movie or the rules of this session do not allow it.
# Context: Message after a start: the clock of this computer is earlier than at the last save, so the clock of the game did not move. Room: a paragraph.
clock-notice-went-back = This computer's clock is earlier than at the last save. The game's clock goes on from where it was.
# Context: Message after a start: the save has a clock but does not say when it was written. "Clock" is the title of the window. Room: a paragraph.
clock-notice-no-stamp = This save does not say when it was written, so the game's clock goes on from its own date. Game → Clock can set it to now.
# Context: Game menu and command palette item, only while the saves of the game no longer reach their file: writes the present ones to it. save-detached-loaded and save-detached-replaced quote it. Room: ~28 characters.
shell-menu-keep-saves = Keep these saves
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: nothing is in it yet. Room: one line.
console-memory-new = As new. Nothing is saved in it yet.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: what it is. Room: two lines.
console-memory-shared = The console keeps this memory. All its games share it.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, asks before it erases. Room: ~20 characters.
console-memory-reset = Factory reset…
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: the question before the reset, above console-memory-confirm and console-memory-cancel. Room: a paragraph.
console-memory-question = Erase what this console keeps for all its games? A copy goes to the backups. Saves in cartridges, on cards and in states stay.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, erases it. Room: ~14 characters.
console-memory-confirm = Erase
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, leaves it as it is. Room: ~14 characters.
console-memory-cancel = Cancel
# Context: Message after the memory of a console was erased. Room: one line.
console-memory-done = The console's memory is as new
# Context: Message: the memory of a console cannot be erased while a game runs on it. Room: a paragraph.
console-memory-in-use = A running game uses this memory. Close the game, then try again.
# Context: Help menu check item that switches between the Player and the Developer view. Room: ~24 characters.
shell-menu-developer-tools = Developer tools
# Context: What a screen reader says about the Developer tools check item. Read by screen readers only.
shell-menu-developer-tools-description = Show the debugger, frame stepping, the viewers and the developer tools.
# Context: Shortcut column of the View menu's Hide interface item: Escape brings the interface back. Room: ~12 characters.
shell-menu-hide-interface-shortcut = Esc to exit
# Context: What a screen reader says about the Hide interface item. Read by screen readers only.
shell-menu-hide-interface-description = Hide the interface for capture. Press Escape to restore it.
# Context: View menu check item that shows or hides the toolbar. Room: ~16 characters.
shell-menu-toolbar = Toolbar
# Context: View menu, why the Toolbar check item is ticked and cannot be changed in fullscreen: tooltip and accessible description. Room: one line.
shell-menu-toolbar-fullscreen = Fullscreen always shows the toolbar with the menu bar.
# Context: View menu check item that shows or hides the cheats panel. Room: ~16 characters.
shell-menu-cheats = Cheats
# Context: View menu check item, Developer view only, that shows or hides the performance panel. Room: ~16 characters.
shell-menu-performance = Performance
# Context: Game menu submenu for local link cable sessions.
shell-menu-link-consoles = Link consoles
# Context: Command palette action. $console is the console name. Room: ~30 characters.
shell-palette-link-console = Link { $console }
# Context: Game menu item that links two Game Gears by their link cable, each with a cartridge. Room: ~24 characters.
shell-menu-link-game-gears = Link two Game Gears
# Context: Game menu submenu while two Game Gears are linked: which one's sound plays. Room: ~16 characters.
shell-menu-audio-focus = Audio focus
# Context: Radio item of Audio focus: the sound of the left Game Gear. Room: ~24 characters.
shell-menu-game-gear-a-left = Game Gear A (left)
# Context: Radio item of Audio focus: the sound of the right Game Gear. Room: ~24 characters.
shell-menu-game-gear-b-right = Game Gear B (right)
# Context: View menu submenu while two Game Gears are linked: which screens are shown. Room: ~24 characters.
shell-menu-game-gear-screens = Game Gear screens
# Context: Radio item of Game Gear screens: both screens next to each other. Room: ~24 characters.
shell-menu-side-by-side = Side by side
# Context: Radio item of Game Gear screens: the left Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-a-only = Game Gear A only
# Context: Radio item of Game Gear screens: the right Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-b-only = Game Gear B only
# Context: View menu submenu, enabled while a 32X game runs: which pictures the window shows. Room: ~24 characters.
shell-menu-mars-view = 32X video view
# Context: Radio item of 32X video view: the mixed picture, as a TV shows it. Room: ~24 characters.
shell-mars-view-composite = Composite
# Context: Radio item of 32X video view: the Mega Drive's own layer alone. Room: ~24 characters.
shell-mars-view-mega-drive = Mega Drive only
# Context: Radio item of 32X video view: the 32X's own layer alone. Room: ~24 characters.
shell-mars-view-mars = 32X only
# Context: Radio item of 32X video view: the Mega Drive and 32X layers next to each other. Room: ~24 characters.
shell-mars-view-side-by-side = Side by side
# Context: Check item of 32X video view, shown with the side-by-side view: adds the mixed picture as a third pane. Room: ~32 characters.
shell-mars-view-composite-pane = Side by side + composite
# Context: Caption painted over the third pane of the 32X side-by-side view: the mixed picture. The other panes say Mega Drive and 32X, never translated. Room: ~12 characters.
shell-mars-pane-composite = Composite
# Context: Line in the middle of the game area until the game draws its first picture. Room: one line.
shell-waiting-first-frame = Waiting for the first frame…
# Context: Line under Record performance in the Debug menu and in the performance panel while recording; $seconds is the time recorded so far, of 120. Room: ~16 characters.
shell-recording-progress = ● { $seconds } s / 120 s

## Mouse and keyboard capture (UX-B1).

# Context: Menu bar title while the emulated mouse holds the pointer. Room: ~16 characters.
shell-menu-mouse-captured = Mouse captured
# Context: Menu bar title of the mouse menu while a game with a mouse runs and the pointer is free. Room: ~16 characters.
shell-menu-mouse-input = Mouse Input
# Context: Help line in the mouse menu while the pointer is captured. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-release-help = Ctrl+Shift+M releases the mouse.
# Context: Help line in the mouse menu while the pointer is free. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-capture-help = Ctrl+Shift+M captures the mouse in this window.
# Context: Help line in the mouse menu: how the emulated mouse's buttons map. Mega Mouse is a product name. Room: a short paragraph.
shell-mouse-buttons-help = Left and right click are the mouse buttons. Mega Mouse also uses middle click. Enter presses Start when no pad uses that key.
# Context: Mouse menu item that gives the pointer back to the desktop. Room: ~24 characters.
shell-menu-release-mouse = Release mouse
# Context: Mouse menu item that gives the pointer to the emulated mouse. Room: ~24 characters.
shell-menu-capture-mouse = Capture mouse
# Context: Menu bar title while the emulated Mega Drive keyboard holds the keyboard. Room: ~20 characters.
shell-menu-keyboard-captured = Keyboard captured
# Context: Menu bar title of the keyboard menu while a game with an emulated keyboard runs and the keyboard is free. Room: ~20 characters.
shell-menu-keyboard-input = Keyboard Input
# Context: Menu bar title of the SC-3000 keyboard menu. SC-3000 is a computer's name, never translated. Room: ~20 characters.
shell-menu-sc3000-input = SC-3000 Input
# Context: Keyboard menu item that gives the keyboard back to the interface, Mega Drive keyboard; the key names stay as they are. Room: ~32 characters.
shell-menu-release-keyboard-md = Release keyboard (Ctrl+Alt+Esc)
# Context: Keyboard menu item that gives the keyboard back to the interface, SC-3000; the key name stays as it is. Room: ~32 characters.
shell-menu-release-keyboard = Release keyboard (Esc)
# Context: Keyboard menu item that gives the keyboard to the emulated computer. Room: ~24 characters.
shell-menu-capture-keyboard = Capture keyboard
# Context: Chip over the bottom of the picture while the emulated mouse holds the pointer. Room: ~16 characters.
shell-capture-mouse-captured = Mouse captured
# Context: Chip over the bottom of the picture for a few seconds after a game with a mouse starts. Room: ~16 characters.
shell-capture-mouse-available = Mouse available
# Context: Hint above the Mouse captured chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-release-hint = Ctrl+Shift+M releases the mouse
# Context: Hint above the Mouse available chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-capture-hint = Ctrl+Shift+M captures the mouse
# Context: Chip over the bottom of the picture while the emulated keyboard holds the keyboard. Room: ~20 characters.
shell-capture-keyboard-captured = Keyboard captured
# Context: Hint above the Keyboard captured chip. Ctrl+Alt+Esc is a key name and stays as it is. Room: one line.
shell-capture-keyboard-release-hint = Ctrl+Alt+Esc releases the keyboard
# Context: Hotkey name on the Hotkeys page and command palette for toggling typing mode. Room: ~24 characters.
shell-hotkey-type-in-game = Type in the game
# Context: Menu bar, quick menu, palette and panel button to start typing on a guest keyboard. Room: ~24 characters.
shell-menu-type-in-game = Type in the game
# Context: Menu, quick menu and palette item to start typing on one of two guest keyboards. Room: ~40 characters.
shell-menu-type-in-game-device = Type in the game — { $device }
# Context: Menu bar item to leave typing mode; $keys is the release shortcut. Room: ~40 characters.
shell-menu-stop-typing = Stop typing ({ $keys })
# Context: Palette, quick menu and panel button to leave typing mode. Room: ~28 characters.
shell-menu-stop-typing-plain = Stop typing in the game
# Context: Palette and quick menu item to stop typing on one of two keyboards. Room: ~40 characters.
shell-menu-stop-typing-device = Stop typing — { $device }
# Context: Menu bar item to stop typing on one of two keyboards; $keys is the release shortcut. Room: ~48 characters.
shell-menu-stop-typing-device-keys = Stop typing — { $device } ({ $keys })
# Context: Status chip over the game while typing mode is active; $device names the guest keyboard. Room: ~32 characters.
shell-typing-active = Typing: { $device }
# Context: Help line under the typing-mode chip; $keys names the release chord or Esc. Room: ~56 characters.
shell-typing-release-hint = { $keys } or Keyboard menu leaves typing mode
# Context: Combined release keys when plain Esc also leaves typing mode; $chord is Ctrl+Alt+Esc or Control+Option+Esc. Room: ~32 characters.
shell-typing-keys-escape = Esc or { $chord }

## Disc menu and Achievements item (UX-B1).

# Context: Disc submenu item that opens the console's disc tray. Room: ~16 characters.
shell-menu-open-tray = Open tray
# Context: Disc submenu item that closes the console's disc tray. Room: ~16 characters.
shell-menu-close-tray = Close tray
# Context: Game menu submenu for Famicom Disk System disk-side controls. Room: ~12 characters.
shell-menu-disk = Disk
# Context: FDS Disk submenu item that ejects the disk. Room: ~16 characters.
shell-menu-eject-disk = Eject disk
# Context: FDS Disk submenu item that inserts the selected disk side. Room: ~16 characters.
shell-menu-insert-disk = Insert disk
# Context: FDS Disk submenu item fallback for a disk side without a custom label; $number counts from 1. Room: ~16 characters.
shell-menu-disk-side = Side { $number }
# Context: Tooltip of a disabled FDS disk side while a disk is still inserted. Room: one line.
shell-menu-fds-side-closed = Eject the disk to change sides.
# Context: Disc submenu, Mega LD only: the LaserDisc sides to turn to. Room: ~16 characters.
shell-menu-flip-side = Flip side
# Context: Tooltip of the disabled Flip side submenu while the tray is closed. Room: one line.
shell-menu-flip-side-closed = Open the tray to change sides.
# Context: Disc submenu item for the disc or side now in the tray; $title is its name from the disc set. Room: ~32 characters.
shell-menu-disc-selected = { $title } ✓
# Context: Disc submenu item, and status line chip, for an empty tray. Room: ~16 characters.
shell-menu-no-disc = No disc
# Context: Disabled Disc submenu item while no disc set is open. Room: ~16 characters.
shell-menu-disc-placeholder = Disc…
# Context: Tooltip of the disabled Disc… item on a Mega LD. MMI is a file type, never translated. Room: one line.
shell-menu-disc-mega-ld-hint = Open an MMI file to play a LaserDisc.
# Context: Tooltip of the disabled Disc… item on a Mega CD. M3U is a file type, never translated. Room: one line.
shell-menu-disc-mega-cd-hint = Open a disc image or M3U playlist to start a new Mega CD session with that disc set.
# Context: Disc submenu item and status line chip for a disc of a set without its own name; $number counts from 1. Room: ~16 characters.
shell-menu-disc-number = Disc { $number }
# Context: Disabled Game menu item when RetroAchievements cannot run in this session. Room: ~32 characters.
shell-menu-achievements-unavailable = Achievements (Unavailable)
# Context: Tooltip and screen reader description of Achievements (Unavailable). Room: one line.
shell-menu-achievements-unavailable-reason = RetroAchievements is not available in this session.
# Context: Game menu item while signed out of RetroAchievements. Room: ~32 characters.
shell-menu-achievements-signed-out = Achievements (Signed out)
# Context: Tooltip and screen reader description of Achievements (Signed out). Room: one line.
shell-menu-achievements-signed-out-reason = Sign in under Settings → RetroAchievements.

## Debug menu (UX-B1).

# Context: Quiet line in the Debug menu while a Mega CD game runs: what that session cannot do. Room: one line.
shell-debugger-notice-mega-cd = Rewind, run-ahead and debugger unavailable.
# Context: Quiet line in the Debug menu while a 32X CD game runs with the Accurate profile. Room: one line.
shell-debugger-notice-32x-cd = Rewind and run-ahead unavailable.
# Context: Quiet line in the Debug menu while a 32X CD game runs without the Accurate profile. Accurate is the name of an accuracy setting. Room: one line.
shell-debugger-notice-32x-cd-exact = The 32X CD debugger requires Accurate.
# Context: Quiet line in the Debug menu while a Mega LD game runs. Room: one line.
shell-debugger-notice-mega-ld = Mega LD debugger unavailable.
# Context: Debug menu item and command palette row that opens the video chip's colour palette viewer. VDP is a chip name, never translated. Room: ~32 characters.
shell-viewer-palette = VDP palette
# Context: Debug menu item and command palette row: the Mega Drive VDP's tile viewer. VDP and VRAM are chip names. Room: ~32 characters.
shell-viewer-tiles = VDP VRAM tiles
# Context: Debug menu item and command palette row: the Mega Drive VDP's background plane viewer. Room: ~32 characters.
shell-viewer-planes = VDP planes
# Context: Debug menu item and command palette row: the VDP's sprite viewer. Room: ~32 characters.
shell-viewer-sprites = VDP sprites
# Context: Debug menu item and command palette row: the Mega Drive VDP's register viewer. VSRAM is a memory's name. Room: ~32 characters.
shell-viewer-registers = VDP registers and VSRAM
# Context: Debug menu item and command palette row: the Master System VDP's pattern viewer. Room: ~32 characters.
shell-viewer-sms-tiles = VDP VRAM patterns
# Context: Debug menu item and command palette row: the Master System VDP's name table viewer. Room: ~32 characters.
shell-viewer-sms-planes = VDP name table
# Context: Debug menu item and command palette row: the Master System VDP's register viewer. Room: ~32 characters.
shell-viewer-sms-registers = VDP registers

## Hotkey actions: menu items, the command palette and the Hotkeys page (UX-B1).

# Context: Hotkey action and menu item that restarts the game, as the console's reset button does. Room: ~32 characters.
shell-hotkey-reset = Reset
# Context: Hotkey action that pauses or resumes the game. Room: ~32 characters.
shell-hotkey-toggle-pause = Pause / Resume
# Context: Hotkey action and Debug menu item that runs the paused game for one frame. Room: ~32 characters.
shell-hotkey-advance-frame = Advance frame
# Context: Hotkey action and Debug menu item that steps the game back by one field (half a frame). Room: ~32 characters.
shell-hotkey-rewind-field = Rewind one field
# Context: Hotkey action that loads the selected state slot. Room: ~32 characters.
shell-hotkey-load-slot = Load selected slot
# Context: Hotkey action that saves to the selected state slot. Room: ~32 characters.
shell-hotkey-save-slot = Save selected slot
# Context: Hotkey action that selects the previous state slot. Room: ~32 characters.
shell-hotkey-previous-slot = Previous slot
# Context: Hotkey action that selects the next state slot. Room: ~32 characters.
shell-hotkey-next-slot = Next slot
# Context: Hotkey action and Debug menu item that lets the game run on from a debugger stop. Room: ~32 characters.
shell-hotkey-continue = Continue
# Context: Hotkey action and Debug menu item that runs one CPU instruction. Room: ~32 characters.
shell-hotkey-step-instruction = Step instruction
# Context: Hotkey action that saves a screenshot. Room: ~32 characters.
shell-hotkey-screenshot = Take screenshot
# Context: Hotkey action: rewinds while the key is held. Room: ~32 characters.
shell-hotkey-rewind-hold = Rewind (hold)
# Context: Hotkey action: fast-forwards while the key is held. Room: ~32 characters.
shell-hotkey-fast-forward-hold = Fast-forward (hold)
# Context: Hotkey action: turns fast-forward on or off. Room: ~32 characters.
shell-hotkey-fast-forward-toggle = Fast-forward (toggle)
# Context: Hotkey action: reloads the Justifier light gun. Justifier is a product name. Room: ~32 characters.
shell-hotkey-justifier-reload = Justifier reload
# Context: Hotkey action that raises the volume. Room: ~32 characters.
shell-hotkey-volume-up = Volume up
# Context: Hotkey action that lowers the volume. Room: ~32 characters.
shell-hotkey-volume-down = Volume down
# Context: Hotkey action that steps through the 32X video views. Room: ~32 characters.
shell-hotkey-cycle-32x-view = Cycle 32X video view
# Context: Hotkey action and Console menu item: the Atari 2600's Game Reset switch, the 7800's Reset switch. Room: ~40 characters.
shell-hotkey-console-game-reset = Atari Game Reset
# Context: Hotkey action and Console menu item: the Select switch of the Atari 2600 and 7800. Room: ~40 characters.
shell-hotkey-console-select = Atari Select
# Context: Hotkey action: flips the Atari 2600's TV type switch between Color and black and white. Room: ~40 characters.
shell-hotkey-console-tv-type = Atari 2600 TV type (Color / B&W)
# Context: Hotkey action: flips the left difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-left-difficulty = Atari left difficulty (A / B)
# Context: Hotkey action: flips the right difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-right-difficulty = Atari right difficulty (A / B)
# Context: Hotkey action and Console menu item: the Atari 7800's Pause button, which the game reads. It does not pause the emulator. Room: ~40 characters.
shell-hotkey-console-pause = Atari 7800 Pause
# Context: Hotkey action and Game menu item: the Neo Geo Pocket's Power switch, which ends the game. Room: ~32 characters.
shell-hotkey-pocket-power = Neo Geo Pocket Power
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's first coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin1 = Neo Geo Coin 1
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's second coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin2 = Neo Geo Coin 2
# Context: Hotkey action and Game menu item: the Neo Geo arcade board's Test switch. Room: ~32 characters.
shell-hotkey-neogeo-test = Neo Geo Test switch
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's Service button. Room: ~32 characters.
shell-hotkey-neogeo-service = Neo Geo Service button
# Context: Hotkey action: makes screen 1 of the compare view wait while the other plays, or lets it play again. Room: ~32 characters.
shell-hotkey-compare-hold-one = Compare: screen 1 waits
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-hold-two = Compare: screen 2 waits
# Context: Hotkey action: runs one frame of screen 1 of the compare view while paused. Room: ~32 characters.
shell-hotkey-compare-advance-one = Compare: advance screen 1
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-advance-two = Compare: advance screen 2
# Context: Hotkey action: enters or leaves fullscreen. Room: ~32 characters.
shell-hotkey-fullscreen = Fullscreen

## Toolbar (UX-B1).

# Context: What a screen reader says for the toolbar. Read by screen readers only.
shell-toolbar-region = Emulator commands
# Context: Toolbar button that opens the game file picker. The Game menu item says the same with an ellipsis. Room: ~12 characters under the icon.
shell-toolbar-open-game = Open game
# Context: Toolbar button that opens the settings of the running or selected game. Room: ~14 characters under the icon.
shell-toolbar-game-settings = Game settings
# Context: Toolbar button that opens the global Settings window. Room: ~12 characters under the icon.
shell-toolbar-settings = Settings
# Context: What a screen reader says for the toolbar's Settings button. Read by screen readers only.
shell-toolbar-open-settings-name = Open settings
# Context: What a screen reader says for the toolbar's Game settings button. Read by screen readers only.
shell-toolbar-open-game-settings-name = Open game settings
# Context: Tooltip of the disabled Game settings button with no game running and none selected. Room: one line.
shell-toolbar-game-settings-needs-game = Start a game or select one in the library to change its settings.
# Context: Tooltip of the disabled Game settings button while a disc player runs with no disc. Room: one line.
shell-toolbar-game-settings-no-disc = A player without a disc has no game settings.
# Context: Tooltip of the disabled Rewind button while a companion disc plays. Room: one line.
shell-toolbar-rewind-unavailable = Rewind is unavailable with a companion disc.
# Context: Tooltip of a toolbar button held down to act; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-hold = { $title } (hold { $key })
# Context: Tooltip of a toolbar button; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-key = { $title } ({ $key })
# Context: What a screen reader says about the Rewind buttons of the toolbar and the compare view. Read by screen readers only.
shell-rewind-hold-description = Hold to rewind. Activate with Enter to go back one field.
# Context: Tooltip and screen reader description of the disabled Save state command while the game is stopped inside a frame in the debugger. Advance frame names the Debug menu item. Room: one line.
shell-save-needs-picture = Save needs a completed picture. Choose Advance frame first.
# Context: The same reason inside the State slots dialog, under its buttons. Room: two lines.
shell-save-needs-picture-in-picker = Save needs a completed picture. Close this dialog and choose Advance frame.

## Status line chips (UX-B1). A chip is a few words; its description is the tooltip and what a screen reader says.

# Context: Status line chip while a game loads; $title is the game's title. Room: ~40 characters with the title.
shell-chip-loading = Loading { $title }…
# Context: Status line chip while a game takes more than a second to load; $title is the game's title, $seconds whole seconds. Room: ~40 characters with the title.
shell-chip-loading-seconds = Loading { $title }… { $seconds } s
# Context: Description of the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-loading-description = { -product-name } is preparing { $title }. It starts as soon as it is ready, or a dialog says why it could not.
# Context: Status line chip while a game waits for a file that a cloud service (iCloud, OneDrive) downloads; $title is the game's title, $seconds whole seconds, $file the file's name, never translated. Room: ~60 characters with the names.
shell-chip-loading-cloud = Loading { $title }… { $seconds } s, downloading { $file } from the cloud
# Context: Description of the same chip; $file is the file's name, $title the game's title. Room: a sentence or two.
shell-chip-loading-cloud-description = { $file } is only in the cloud, not on this computer. { $title } starts when it is downloaded.
# Context: Description of the Cancel launch button beside the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-cancel-launch-description = Stop waiting for { $title }. The game that runs goes on.
# Context: Status line chip after writes of the game's save memory failed; $count is how many. Room: ~32 characters.
shell-chip-save-failures = { $count ->
        [one] Save RAM: 1 failed write
       *[other] Save RAM: { $count } failed writes
    }
# Context: Description of the Save RAM chip; $count is how many writes failed. Room: a sentence or two.
shell-chip-save-failures-description = { $count ->
        [one] The last write of save RAM failed. It will be retried.
       *[other] The last { $count } writes of save RAM failed. They will be retried.
    }
# Context: Status line chip when the chosen shader was turned off after a failure. Room: ~16 characters.
shell-chip-shader-off = Shader off
# Context: Description of the Shader off chip; $reason is a sentence saying why, View and Turn the shader back on name the menu and its item. Room: a sentence or two.
shell-chip-shader-off-description = { $reason } View, Turn the shader back on, tries it again.
# Context: Status line chip while a different sound mix or a muted sound source is chosen. Room: ~16 characters.
shell-chip-audio-mix = Audio mix
# Context: Description of the Audio mix chip. Room: one sentence.
shell-chip-audio-mix-description = An alternate mix profile or source mute is active.
# Context: Status line chip while integrity mode is on (no debugger, no state edits). Room: ~16 characters.
shell-chip-integrity = Integrity mode
# Context: Description of the Integrity mode chip. Room: one sentence.
shell-chip-integrity-description = Loads, rewind and hack changes are refused.
# Context: Status line chip, Developer view: the selected state slot; $slot is its number. Also the notice when the slot changes. Room: ~10 characters.
shell-chip-slot = Slot { $slot }
# Context: Description of the Slot chip. Room: one sentence.
shell-chip-slot-description = The selected save slot.
# Context: Status line chip when the preferred video backend failed and another draws; $backend is its name (Vulkan, Metal…), never translated. Room: ~24 characters.
shell-chip-video-fallback = Video { $backend } (fallback)
# Context: Description of the video fallback chip; $backend is the backend's name. Room: a sentence or two.
shell-chip-video-fallback-description = The preferred video backend failed. Drawing with { $backend }.
# Context: Status line chip, Developer view: the video backend; $backend is its name, never translated. Room: ~20 characters.
shell-chip-video = Video { $backend }
# Context: Description of the video chip; $backend is the backend's name. Room: one sentence.
shell-chip-video-description = Drawing with { $backend }.
# Context: Status line chip for a cartridge's bank-switching scheme (Atari 2600); $short is the scheme's name, never translated, $source where it came from (below). Room: ~32 characters.
shell-chip-scheme = Scheme { $short } · { $source }
# Context: Status line chip for a cartridge's board; $short names its chips (SRAM, EEPROM), never translated, $source where the reading came from (below). Room: ~32 characters.
shell-chip-board = Board { $short } · { $source }
# Context: Description of the board chip; $board names the whole board, $source says how it was identified (below, lowercase). Room: a sentence.
shell-chip-board-description = Cartridge board: { $board }, { $source }.
# Context: Status line chip after external debug edits changed the running session. Room: ~16 characters.
shell-chip-debug-modified = Debug-modified
# Context: Description of the Debug-modified chip. Room: one sentence.
shell-chip-debug-modified-description = External debug edits have changed this session.
# Context: Status line chip, a short abbreviation for "debugger", while the debugger can stop the game. Room: ~4 characters.
shell-chip-debugger-armed = DBG
# Context: Description of the DBG chip. Room: one sentence.
shell-chip-debugger-armed-description = The debugger is armed: a breakpoint or a step can stop the game.
# Context: Status line chip while a movie records; $turn counts the recorded fields. Room: ~12 characters.
shell-chip-movie = REC { $turn }
# Context: Description of the movie chip; $turn is the number of recorded fields and $rerecords how often the player went back and recorded again. Room: two lines.
shell-chip-movie-description = Recording a movie: { $turn } fields, { $rerecords } rerecords. Select to stop and save it.
# Context: Added to the description of the movie chip after a debugger write. Room: one sentence.
shell-chip-movie-tainted = The debugger changed the game during this recording.
# Context: Status line chip while a movie plays; $turn counts the fields played. Room: ~12 characters.
shell-chip-movie-playing = PLAY { $turn }
# Context: Description of the chip while a movie plays; $turn of $end fields, $rerecords how often it was recorded again. Room: two lines.
shell-chip-movie-playing-description = Playing a movie: field { $turn } of { $end }, { $rerecords } rerecords. Select to stop.
# Context: Status line chip while the game is paused at the end of a movie. Room: ~12 characters.
shell-chip-movie-ended = MOVIE END
# Context: Description of that chip; $end is the number of fields. Room: one sentence.
shell-chip-movie-ended-description = The movie ended after { $end } fields. Resume to go on playing.
# Context: Added to the description of the movie chip after the game went another way than the movie. Room: one sentence.
shell-chip-movie-diverged = The game went another way than the movie.
# Context: Added to the description of the movie chip when the game is not compared with the movie. Room: one sentence.
shell-chip-movie-unchecked = The game is not compared with the movie.
# Context: Status line chip: how much rewind history is kept; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewind = Rewind { $seconds } s
# Context: Status line chip while rewinding: the history left; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewinding = Rewinding { $seconds } s
# Context: Status line chip when the rewind memory budget shortened the history; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewind-limited = Rewind { $seconds } s · RAM limit
# Context: Status line chip while rewinding a history the memory budget shortened; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewinding-limited = Rewinding { $seconds } s · RAM limit
# Context: Description of the rewind chip. Room: one sentence.
shell-chip-rewind-description = Rewind time remaining.
# Context: Description of the rewind chip when the memory budget shortened the history. Room: one sentence.
shell-chip-rewind-limited-description = The rewind RAM budget has shortened the available history.
# Context: Status line chip while fast-forward runs with no speed cap and no measurement yet. FF abbreviates fast-forward. Room: ~16 characters.
shell-chip-fast-forward-unlimited = FF Unlimited
# Context: Status line chip while fast-forward runs; $speed is the speed multiple (2.5). FF abbreviates fast-forward. Room: ~10 characters.
shell-chip-fast-forward = FF ×{ $speed }
# Context: Description of the fast-forward chip. Room: one sentence.
shell-chip-fast-forward-description = Fast-forward is on.
# Context: Description of the Accuracy workaround chips; $names lists the workarounds by id and title, never translated. Room: a paragraph.
shell-chip-accuracy-workarounds-description = The emulator used approximations for behavior that still needs to be measured on real hardware. { $names }.
# Context: Description of the idle chips (Ready, the game count). Room: one sentence.
shell-chip-idle-description = No game is running.
# Context: Status line chip, Developer view, with no game running. Room: ~10 characters.
shell-chip-ready = Ready
# Context: Status line chip on a console whose games start with buttons on its own case. It must be true at any moment, so it does not say that the console waits. $buttons lists them with the key that presses each, as in "Time (1): A · Start (4): Enter". Choosing the chip opens the Console controls window. Room: ~50 characters besides the list.
shell-chip-start-buttons = Console buttons: { $buttons }
# Context: The same chip in a narrow window. Room: ~24 characters.
shell-chip-start-buttons-short = Console buttons
# Context: Description of that chip. "Console controls" is the window of console-panel-title. Room: two sentences.
shell-chip-start-buttons-description = The console starts its games with the buttons on its case. Select to open Console controls, which lists every key for them and presses them with the mouse.
# Context: Status chip for a keyboard or keypad. $keys names the bound host keys, $panel the panel that opens on click. Room: ~50 characters.
shell-chip-start-keys = Start keys · { $keys } · { $panel }
# Context: Same chip in a narrow window or with no host binding. $panel is the clickable panel's name. Room: ~30 characters.
shell-chip-start-keys-short = Start keys · { $panel }
# Context: Tooltip and screen reader description of the start keys chip. Room: two sentences.
shell-chip-start-keys-description = Select to press a key with the mouse. See all bindings in Settings → Controls.
# Context: Status line chip while the game is paused. Room: ~10 characters.
shell-chip-paused = Paused
# Context: Description of the Paused chip. Room: one sentence.
shell-chip-paused-description = The game is paused.
# Context: Description of the status line chip Waiting (shell-compare-waiting) under one of two machines that run side by side. Room: one sentence.
shell-chip-waiting-description = This screen waits while the other one plays.
# Context: Last status line chip of a narrow bar; $count is how many more chips had no room. Its tooltip lists them. Room: ~4 characters.
shell-chip-more = +{ $count }
# Context: Status line chip: the emulation speed; $percent is a whole percentage with its sign ("98 %"). Room: ~12 characters.
shell-chip-speed = Speed { $percent }
# Context: Description of the speed chip at full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-full-description = Running at { $percent }, full speed.
# Context: Description of the speed chip below full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-slow-description = Running at { $percent }, below full speed.
# Context: Status line chip, Developer view, while the speed is not measured yet. Room: ~10 characters.
shell-chip-speed-measuring = Speed …
# Context: Description of the Speed … chip. Room: one sentence.
shell-chip-speed-measuring-description = Measuring the speed.
# Context: Status line chip while no sound plays. Room: ~16 characters.
shell-chip-audio-muted = Audio muted
# Context: Description of Audio muted when sound playback is off. Room: one sentence.
shell-chip-audio-off-description = Audio playback is off.
# Context: Description of Audio muted under one of two machines that run side by side, while only the other one is heard. Room: one sentence.
shell-chip-audio-other-screen-description = Silent: the other screen has the sound.
# Context: Description of Audio muted while rewinding. Room: one sentence.
shell-chip-audio-rewind-description = Audio is silent during rewind.
# Context: Description of Audio muted while paused or starting. Room: one sentence.
shell-chip-audio-paused-description = Audio is silent while paused or starting.
# Context: Status line chip while the sound is slowed to follow a slow game. Room: ~16 characters.
shell-chip-audio-slowed = Audio slowed
# Context: Description of Audio slowed. Room: one sentence.
shell-chip-audio-slowed-description = Audio is slowed to match, so it sounds lower.
# Context: Status line chip while the sound settles after the game is back to speed. Room: ~16 characters.
shell-chip-audio-recovering = Audio recovering
# Context: Description of Audio recovering. Room: one sentence.
shell-chip-audio-recovering-description = Game speed is back in range. Audio is settling.
# Context: Status line chip while the sound runs faster with a fast game. Room: ~16 characters.
shell-chip-audio-sped-up = Audio sped up
# Context: Description of Audio sped up. Room: one sentence.
shell-chip-audio-sped-up-description = Audio runs faster with the game, so it sounds higher.
# Context: Status line chip, Developer view, while sound plays normally. Room: ~16 characters.
shell-chip-audio-on = Audio on
# Context: Description of Audio on. Room: one sentence.
shell-chip-audio-on-description = Audio is playing.
# Context: Status line chip while the disc tray is open. Room: ~12 characters.
shell-chip-tray-open = Tray open
# Context: Status line chip while the Famicom Disk System disk is ejected. Room: ~16 characters.
shell-chip-disk-ejected = Disk ejected
# Context: Status line chip when the LaserDisc picture cannot be decoded. Room: ~32 characters.
shell-chip-laserdisc-video = LaserDisc video unavailable
# Context: Description of the LaserDisc video chip. Room: one sentence.
shell-chip-laserdisc-video-description = The requested LaserDisc picture could not be decoded.

## Where a cartridge board reading came from: the board chip's $source (UX-B1).

# Context: $source of the board chip: read from the cartridge's configuration files. Room: ~20 characters.
shell-board-source-cartridge-files = Cartridge files
# Context: $source of the board chip: a board with no mapper. Room: ~20 characters.
shell-board-source-linear = Plain linear
# Context: $source of the board chip: guessed from the cartridge's header. Room: ~20 characters.
shell-board-source-header = Inferred from header
# Context: $source of the board chip: an unverified board. Room: ~20 characters.
shell-board-source-unverified = Unverified
# Context: $source of the board chip: the save hardware is unknown, so saves are off. Room: ~20 characters.
shell-board-source-save-disabled = Saves disabled
# Context: $source of the board chip: a known exception in the catalogue. Room: ~20 characters.
shell-board-source-exception = Known exception
# Context: $source of the board chip: a verified board revision. Room: ~20 characters.
shell-board-source-revision = Verified revision
# Context: $source of the board chip: chosen by the player in the game's settings. Room: ~20 characters.
shell-board-source-explicit = Explicit
# Context: $source of the scheme chip: named by the cartridge catalogue. Room: ~20 characters.
shell-board-source-catalogue = Catalogue
# Context: $source of the scheme chip: named by the file's name. Room: ~20 characters.
shell-board-source-file-name = File name
# Context: $source of the scheme chip: read from the cartridge image. Room: ~20 characters.
shell-board-source-detected = Detected
# Context: $source of the board chip's description, lowercase, after "Cartridge board: <board>,". Room: one clause.
shell-board-source-cartridge-files-description = identified from cartridge configuration files
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-linear-description = plain linear board
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-header-description = inferred from the cartridge's header
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-unverified-description = unverified board, using the ordinary header rules
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-save-disabled-description = save hardware unknown — saves disabled
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-exception-description = matched a known board exception
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-revision-description = matched a verified board revision
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-explicit-description = chosen in this game's settings
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-catalogue-description = named by the cartridge catalogue
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-file-name-description = named by the file name
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-detected-description = read from the game image

## RetroAchievements status line pill (UX-B1). RA abbreviates RetroAchievements, a service's name.

# Context: Status line pill while signed out of RetroAchievements. Room: ~20 characters.
shell-ra-pill-signed-out = RA: Signed out
# Context: Status line pill while connecting to RetroAchievements. Room: ~20 characters.
shell-ra-pill-connecting = RA: Connecting
# Context: Status line pill in Softcore mode (achievements with save states allowed). Room: ~20 characters.
shell-ra-pill-softcore = RA: Softcore
# Context: Status line pill in Hardcore mode (no save states or rewind). Room: ~20 characters.
shell-ra-pill-hardcore = RA: Hardcore
# Context: Status line pill when this session cannot earn Hardcore achievements. Room: ~20 characters.
shell-ra-pill-ineligible = RA: Ineligible
# Context: Status line pill while RetroAchievements cannot be reached. Room: ~20 characters.
shell-ra-pill-offline = RA: Offline
# Context: Status line pill with the game's Rich Presence line; $pill is one of the pills above, $presence the game's own text, never translated. Room: ~60 characters.
shell-ra-pill-presence = { $pill } · { $presence }
# Context: Tooltip of the RA: Signed out pill. Room: one line.
shell-ra-signed-out-description = Signed out of RetroAchievements. Click to open Achievements.
# Context: Tooltip of the RA: Connecting pill. Room: one line.
shell-ra-connecting-description = Connecting to RetroAchievements. Click to open Achievements.
# Context: Tooltip of the RA: Softcore pill. Room: one line.
shell-ra-softcore-description = RetroAchievements Softcore mode is active. Click to open Achievements.
# Context: Tooltip of the RA: Hardcore pill. Room: one line.
shell-ra-hardcore-description = RetroAchievements Hardcore mode is active. Click to open Achievements.
# Context: Tooltip of the RA: Ineligible pill. Room: one line.
shell-ra-ineligible-description = This session is ineligible for RetroAchievements Hardcore mode. Click to open Achievements.
# Context: Tooltip of the RA: Offline pill. Room: one line.
shell-ra-offline-description = RetroAchievements is offline. Click to open Achievements.
# Context: Line of the RetroAchievements pill's tooltip; $presence is the game's own Rich Presence text, never translated. Room: one line.
shell-ra-rich-presence = Rich Presence: { $presence }

## Notices over the picture and the guest diagnostic toast (UX-B1).

# Context: Button of the notice after a screenshot: opens its folder. Room: ~16 characters.
shell-notice-show-in-folder = Show in folder
# Context: Button of the notice after a movie was saved: puts the path of the file on the clipboard. Room: ~16 characters.
shell-notice-copy-path = Copy path
# Context: Line of the Developer view's guest diagnostic toast, before Copy prompt. The prompt itself stays in English on purpose. Room: one line.
shell-guest-prompt-offer = { -product-name } can write a prompt that asks your AI assistant to fix it.
# Context: Button of the guest diagnostic toast: copies an English prompt for an AI assistant. Room: ~16 characters.
shell-guest-copy-prompt = Copy prompt
# Context: Button of the guest diagnostic toast that hides it; the note stays in the game's Details. Room: ~10 characters.
shell-guest-close = Close
# Context: Chip of the guest diagnostic toast for two seconds after Copy prompt. Room: ~10 characters.
shell-guest-copied = Copied

## State slots dialog (UX-B1).

# Context: State slots dialog line when no slot holds a save. Room: one line.
shell-slots-empty = No saved states yet.
# Context: State slots dialog, quiet line under "No saved states yet.". Room: one line.
shell-slots-empty-help = Choose a slot and save the current state.
# Context: Row of the state slot list for a slot with a save; $slot is its number. Room: ~18 characters.
shell-slots-row-saved = Slot { $slot } · Saved
# Context: Row of the state slot list for an empty slot; $slot is its number. Room: ~18 characters.
shell-slots-row-empty = Slot { $slot } · Empty
# Context: State slots dialog button that loads the selected slot. Room: ~10 characters.
shell-slots-load = Load
# Context: State slots dialog button that saves to the selected slot. Room: ~10 characters.
shell-slots-save = Save
# Context: State slots dialog button that closes it. Room: ~10 characters.
shell-slots-close = Close
# Context: State slots dialog question before replacing a save; $slot is the slot's number. Room: one line.
shell-slots-replace-question = Slot { $slot } already holds a save. Replace it?
# Context: State slots dialog button that replaces the save after the question. Room: ~10 characters.
shell-slots-replace = Replace
# Context: What a screen reader says for the picture of a saved state. Read by screen readers only.
shell-slots-thumbnail = Saved game thumbnail
# Context: Placeholder in the picture frame of the State slots dialog for a slot without a picture. Room: ~16 characters.
shell-slots-no-preview = No preview
# Context: State slots dialog: when the selected slot was saved; $saved is a date or "2 hours ago", already formatted. Room: one line.
shell-slots-saved-at = Saved { $saved }
# Context: State slots dialog, quiet line: the frame the save was made at; $field is a count of fields (half frames). Room: one line.
shell-slots-field = Field { $field }

## Compare view (UX-B1). Screen 1 is the running game, screen 2 the second game beside it.

# Context: What a screen reader says for the status bar under one of the two pictures; $screen is 1 or 2. Read by screen readers only.
shell-compare-status = Status of screen { $screen }
# Context: What a screen reader says for the compare view's middle column. Read by screen readers only.
shell-compare-region = Compare commands
# Context: Name and tooltip of the screen button of the screen that has the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate-active = Screen { $screen }: takes the controllers and audio
# Context: Name and tooltip of the screen button that gives that screen the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate = Screen { $screen }: give it the controllers and audio
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-load = Screen { $screen }: Load state from slot { $slot }
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-save = Screen { $screen }: Save state to slot { $slot }
# Context: Name and tooltip of a compare button held to rewind; $screen is 1 or 2. Room: one line.
shell-compare-rewind = Screen { $screen }: Rewind (hold)
# Context: Name and tooltip of a compare button that runs one frame; $screen is 1 or 2. Room: one line.
shell-compare-step = Screen { $screen }: Step ahead one frame
# Context: Name and tooltip of a compare button that lets a paused screen run; $screen is 1 or 2. Room: one line.
shell-compare-resume = Screen { $screen }: Resume
# Context: Name and tooltip of a compare button that pauses a screen; $screen is 1 or 2. Room: one line.
shell-compare-pause = Screen { $screen }: Pause
# Context: Name and tooltip of the Sync controllers button while it is on. Room: one line.
shell-compare-sync-on = Sync controllers: both screens take the controllers
# Context: Name and tooltip of the Sync controllers button while it is off. Room: one line.
shell-compare-sync-off = Sync controllers: only the selected screen takes the controllers
# Context: Name and tooltip of the compare button that chooses another second game. Room: one line.
shell-compare-change-game = Choose another game for screen 2…
# Context: Name and tooltip of the compare button that ends the comparison. Room: one line.
shell-compare-leave = Leave compare: close screen 2
# Context: Tooltip of a disabled compare Rewind button. Room: one line.
shell-compare-no-rewind = This session has no rewind history yet.
# Context: Name and tooltip of the Lock time button while it is on. While locked, both games run on one shared timeline and pause, rewind and save together. Room: one line.
shell-compare-lock-on = Lock time: both games share one timeline
# Context: Name and tooltip of the Lock time button while it is off. Room: one line.
shell-compare-lock-off = Lock time: each game runs on its own
# Context: Name and tooltip of the screen button of the screen that has the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-takes-pads = Screen { $screen }: takes the controllers
# Context: Name and tooltip of the screen button that gives that screen the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-give-pads = Screen { $screen }: give it the controllers
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is on. Room: one line.
shell-compare-each-on = One controller each: player 1 on screen 1, player 2 on screen 2
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is off. Room: one line.
shell-compare-each-off = One controller each: give player 2 screen 2
# Context: Name and tooltip of the button that makes one screen wait while the other plays, to line both games up; $screen is 1 or 2. Room: one line.
shell-compare-hold = Screen { $screen }: wait while the other one plays
# Context: Name and tooltip of the same button while that screen waits; $screen is 1 or 2. Room: one line.
shell-compare-release = Screen { $screen }: waiting, let it play again
# Context: Name and tooltip of the button that runs one frame of one screen while the other stands still; $screen is 1 or 2. Room: one line.
shell-compare-advance = Screen { $screen }: Advance only this one by a frame
# Context: Tooltip of a disabled button that only works while both games are paused. Room: one line.
shell-compare-needs-pause = Pause first.
# Context: Tooltip of a disabled button, and a short notice, in the moment after time is locked while both games return to where they were. Room: one line.
shell-compare-rejoining = Both games are still going back to where they were.
# Context: Name and tooltip of the Same clock button while it is on. Both games have a clock of their own, as in a cartridge. Room: one line.
shell-compare-clock-on = Same clock: a change of one game's clock goes to both
# Context: Name and tooltip of the Same clock button while it is off. Turning it on sets both clocks. Room: one line.
shell-compare-clock-off = Same clock: set both games' clocks to the time of this computer
# Context: Tooltip of the disabled Same clock button, and a short notice when a clock could not be changed, while one screen waits. Room: one line.
shell-compare-clock-waits = A screen is waiting. Let it play again first, so that both clocks can change.
# Context: Message while two games run beside each other with the Same clock button on: one game took a change of the clock and the other did not, so the button went off; $screen is 1 or 2. Room: a paragraph.
shell-compare-clock-apart = The clock of screen { $screen } did not take the change, so the two games no longer share one clock.
# Context: Name and tooltip of the pause button for both games while time is locked. Room: one line.
shell-compare-both-pause = Both screens: Pause
# Context: Name and tooltip of the pause button for both games while they are paused. Room: one line.
shell-compare-both-resume = Both screens: Resume
# Context: Name and tooltip of a button held to rewind both games together. Room: one line.
shell-compare-both-rewind = Both screens: Rewind (hold)
# Context: Name and tooltip of the button that loads both games from one slot; $slot is its number. Room: one line.
shell-compare-both-load = Both screens: Load state from slot { $slot }
# Context: Name and tooltip of the button that saves both games to one slot; $slot is its number. Room: one line.
shell-compare-both-save = Both screens: Save state to slot { $slot }
# Context: Tooltip of the disabled load button: the two games have no save together in that slot. Room: one line.
shell-compare-slot-empty = These two games have no save together in this slot.
# Context: Label over the picture of a screen that waits while the other one plays. Room: ~12 characters.
shell-compare-waiting = Waiting
# Context: Label and accessible name of the slider that fades between the sound of the two screens. Room: ~20 characters.
shell-compare-balance = Sound balance
# Context: Label at the slider end where only screen 1 is heard. Room: ~12 characters.
shell-compare-balance-one = Screen 1
# Context: Label at the slider end where only screen 2 is heard. Room: ~12 characters.
shell-compare-balance-two = Screen 2
# Context: Button that puts the sound slider back in the middle: screen 1 in the left speaker, screen 2 in the right one. Room: ~12 characters.
shell-compare-balance-split = Split

## Performance panel, Developer view (UX-B1). Numbers arrive formatted.

# Context: Heading of the performance panel. Room: ~20 characters.
shell-performance-title = Performance
# Context: Performance panel: the emulation speed; $percent is a whole number. Room: ~16 characters.
shell-performance-speed = { $percent }% speed
# Context: Performance panel: the time one field may take; $ms has two decimals. Room: ~20 characters.
shell-performance-budget = { $ms } ms budget
# Context: Performance panel: audio buffer use; $queued and $capacity are sample counts, $underruns a count. Room: one line.
shell-performance-audio = Audio   { $queued } / { $capacity } samples · { $underruns } underruns
# Context: Performance panel, quiet line: CPU instructions per field from the Linux performance counters; $thousands is in thousands. Linux PMU is a technical name. Room: one line.
shell-performance-host-instructions = Linux PMU · { $thousands }k instr / plain field
# Context: Performance panel, quiet line: timings are measured by the host's clock. Room: one line.
shell-performance-wall-time = Host wall time
# Context: Performance panel, Mega LD: core time per field. Room: ~16 characters.
shell-performance-mld-core = Core / field
# Context: Performance panel, Mega LD: the 95th percentile of the compositor's time. Room: ~16 characters.
shell-performance-mld-compositor = Compositor p95
# Context: Performance panel, Mega LD: video frames not decoded in time; $count is a count. Room: one line.
shell-performance-mld-decode-misses = Decode misses   { $count }
# Context: Performance panel, Mega LD: video frames ready ahead of time; $count is a count. Room: one line.
shell-performance-mld-prefetch-hits = Prefetch hits   { $count }
# Context: Performance panel section heading: time per emulated chip. Room: one line.
shell-performance-components = Frame budget by component
# Context: Performance panel line before the first measured field. Room: one line.
shell-performance-waiting = Waiting for a field…
# Context: Performance panel, quiet line; $fields is how many fields were sampled. Room: one line.
shell-performance-mean = Mean of { $fields } sampled fields · core thread
# Context: Performance panel, quiet line: what the percentages are of. Room: one line.
shell-performance-percent-note = Percent of measured field + core wait
# Context: Performance panel, one chip's time; $ms has two decimals, $percent is padded to three places. Room: ~16 characters, monospaced.
shell-performance-row = { $ms } ms  { $percent }%
# Context: Performance panel, collapsible section: work counts per field. Room: one line.
shell-performance-work = Work per sampled field
# Context: Performance panel section heading: the presenter thread's timings. Room: one line.
shell-performance-presenter = Presenter thread (overlaps core wait)
# Context: Performance panel button that records 120 seconds of performance data. Room: ~16 characters.
shell-performance-record = Record
# Context: Performance panel button that stops the recording. Room: ~16 characters.
shell-performance-stop-recording = Stop recording
# Context: Performance panel, quiet line: the latest frame interval; $ms has one decimal. Room: one line.
shell-performance-frame-interval = Frame interval   { $ms } ms
# Context: Performance panel reading; $name is a measurement's name, $ms has two decimals. Room: one line.
shell-performance-reading = { $name }   { $ms } ms
# Context: Performance panel reading without a measurement; $name is the measurement's name. n/a means not available. Room: one line.
shell-performance-reading-na = { $name }   n/a

## Cheats panel (UX-B1).

# Context: Heading of the cheats panel. Room: ~20 characters.
shell-cheats-title = Cheats
# Context: Cheats panel line for a system without a cheat engine. Room: two lines.
shell-cheats-unsupported = Cheats are not available for this system yet.
# Context: Cheats panel line for a session without a cartridge. ROM and RAM codes are the two kinds of codes. Room: two lines.
shell-cheats-no-rom = ROM codes are not available for this session (no cartridge). RAM codes still apply.
# Context: Cheats panel heading of the form that adds a code. Room: ~20 characters.
shell-cheats-add-title = Add code
# Context: Placeholder of the cheat name field. "Infinite rings" is an example cheat name. Room: ~36 characters.
shell-cheats-name-hint = Name, for example Infinite rings
# Context: Placeholder of the cheat code field. $code is an example code. Room: ~36 characters.
shell-cheats-code-hint = Code, for example { $code }
# Context: Cheat code format: Game Genie, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-game-genie = Game Genie
# Context: Cheat code format: Pro Action Replay, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-par = Pro Action Replay
# Context: Cheat code format: a code that writes the console's RAM. Room: ~20 characters.
shell-cheats-kind-ram = RAM code
# Context: Cheats panel code format for Game Boy Advance: the device is detected from the code. Room: ~32 characters.
shell-cheats-kind-gba-auto = GameShark / CodeBreaker (auto)
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-code-breaker = CodeBreaker
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1 = Action Replay v1/v2
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3 = Action Replay v3
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1-raw = Action Replay v1/v2 raw
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3-raw = Action Replay v3 raw
# Context: Cheats panel code format: a raw cartridge patch. Room: ~24 characters.
shell-cheats-kind-rom = ROM patch
# Context: Placeholder of the multi-line code box for Game Boy Advance. Room: ~32 characters.
shell-cheats-list-hint = One code per line
# Context: Cheats panel button that adds the code typed above. Room: ~16 characters.
shell-cheats-add = Add code
# Context: Cheats panel, quiet line at the bottom. SHA-1 is a checksum's name. Room: two lines.
shell-cheats-footer = Enabled cheats apply from the next field. Your codes are saved with this game, by its ROM SHA-1.
# Context: Cheats panel line when no cheat is listed. Room: one line.
shell-cheats-empty = No cheats are known for this game yet.
# Context: Cheats panel, quiet line under "No cheats are known for this game yet.". Room: two lines.
shell-cheats-empty-help = Codes from the game database appear here. You can also add your own below.
# Context: Button beside a code the player added: deletes it. Room: ~10 characters.
shell-cheats-remove = Remove
# Context: Tooltip of Remove. Room: one line.
shell-cheats-remove-hint = Delete this code for this game
# Context: Error under the add form when the name is empty. Room: one line.
shell-cheats-error-no-name = Give the code a name.
# Context: Error under the add form for a ROM code in a session without a cartridge. Room: one line.
shell-cheats-error-no-rom = ROM codes are not available for this session.
# Context: Error under the add form for a RAM code in a session that cannot apply one. Room: one line.
shell-cheats-error-no-ram = RAM codes are not available for this session.

## Supercharger cassette deck (Atari 2600) (UX-B1).

# Context: What a screen reader says for the tape deck bar under the picture. Read by screen readers only.
shell-tape-region = Tape deck
# Context: Label at the start of the tape deck bar. Room: ~8 characters.
shell-tape-label = Tape
# Context: Tape deck button and Tape menu item: starts reading the tape. Room: ~10 characters.
shell-tape-play = Play
# Context: Tape deck button and Tape menu item: stops the tape. Room: ~10 characters.
shell-tape-stop = Stop
# Context: Tape deck button and Tape menu item: goes back to the tape's start. Room: ~10 characters.
shell-tape-rewind = Rewind
# Context: What a screen reader says for the tape deck's Play button, told apart from the toolbar's. Read by screen readers only.
shell-tape-play-name = Play tape
# Context: What a screen reader says for the tape deck's Stop button. Read by screen readers only.
shell-tape-stop-name = Stop tape
# Context: What a screen reader says for the tape deck's Rewind button. Read by screen readers only.
shell-tape-rewind-name = Rewind tape
# Context: Tooltip of the tape deck's Play button. Room: one line.
shell-tape-play-hint = Start reading the tape.
# Context: Tooltip of the tape deck's Stop button. Room: one line.
shell-tape-stop-hint = Stop the tape where it is.
# Context: Tooltip of the tape deck's Rewind button. Room: one line.
shell-tape-rewind-hint = Stop and go back to the start of the tape.
# Context: Label before the numbered load buttons of a tape that holds several loads. Room: ~8 characters.
shell-tape-load-label = Load
# Context: What a screen reader says for a numbered load button; $load is its number, $loads how many there are. Read by screen readers only.
shell-tape-load-name = Load { $load } of { $loads }
# Context: Tooltip of a numbered load button; $load is its number, $loads how many there are. Room: one line.
shell-tape-load-hint = Load { $load } of { $loads }. Go to the start of this load.
# Context: Tape deck: the head's position; $position and $length are minutes:seconds. Room: ~16 characters.
shell-tape-progress = { $position } of { $length }
# Context: Tape deck line while the game waits for any load. Room: one line.
shell-tape-waiting = The game is waiting for a load. Choose one, then press Play.
# Context: Tape deck line while the game waits for one load; $id is the load's number on the tape. Room: one line.
shell-tape-waiting-id = The game asked for the load with ID { $id }. Choose it, then press Play.
# Context: Console menu submenu with the tape deck's controls. Room: ~10 characters.
shell-menu-tape = Tape
# Context: Radio item of the Tape submenu; $load is the load's number. Room: ~10 characters.
shell-menu-tape-load = Load { $load }

## Atari 2600 and 7800 console switches (UX-B1). Game Reset, Reset, Select and Pause are printed on the console; keep them as the console's own words where a translation exists.

# Context: What a screen reader says for the console switches bar under the picture. Read by screen readers only.
shell-console-region = Console switches
# Context: Label at the start of the console switches bar. Room: ~10 characters.
shell-console-label = Console
# Context: Tooltip of the console bar's Power button. Room: one line.
shell-console-power-hint = Turn the console off and on again.
# Context: Tooltip of the momentary Game Reset and Select buttons. Room: one line.
shell-console-press-hint = Press and release.
# Context: Tooltip of a switch the SECAM console does not wire. Room: one line.
shell-console-secam = A SECAM console ignores this switch.
# Context: Console switch name: the momentary Game Reset switch. Room: ~12 characters.
shell-console-game-reset = Game Reset
# Context: Console switch name: the Atari 7800's momentary Reset button. Room: ~12 characters.
shell-console-reset = Reset
# Context: Console switch name: the Atari 7800's momentary Pause button, read by the game. Room: ~12 characters.
shell-console-pause = Pause
# Context: Tooltip of the Atari 7800's Pause button. Room: one line.
shell-console-pause-hint = Press and release. The game decides what this button does.
# Context: Console switch name: the momentary Select switch. Room: ~12 characters.
shell-console-select = Select
# Context: Console switch name: TV type, Color or black and white. Room: ~16 characters.
shell-console-tv-type = TV type
# Context: Console switch name: the left player's difficulty. Room: ~16 characters.
shell-console-left-difficulty = Left difficulty
# Context: Console switch name: the right player's difficulty. Room: ~16 characters.
shell-console-right-difficulty = Right difficulty
# Context: Position of the TV type switch: colour picture. Room: ~6 characters on a button.
shell-console-color = Color
# Context: Position of the TV type switch: black and white picture. Room: ~6 characters on a button.
shell-console-bw = B&W
# Context: Position A of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-a = A
# Context: Position B of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-b = B
# Context: Position A of a difficulty switch in a tooltip or menu: the harder setting. Room: ~16 characters.
shell-console-a-pro = A (Pro)
# Context: Position B of a difficulty switch in a tooltip or menu: the easier setting. Room: ~16 characters.
shell-console-b-amateur = B (Amateur)
# Context: What a screen reader says for one position button; $switch is the switch's name, $position the position. Read by screen readers only.
shell-console-switch-position = { $switch } { $position }
# Context: Tooltip of a position button; $switch is the switch's name, $position the position's name. Room: one line.
shell-console-flip-hint = { $switch } { $position }. Flip the switch.
# Context: A console tooltip followed by its key; $what is the tooltip's sentence, $key the key, never translated. Room: one line.
shell-console-shortcut-hint = { $what } Shortcut: { $key }.

## Who the interface is for (UX-B1).

# Context: Name of the Player view in the view selectors. Room: ~12 characters.
shell-audience-player = Player
# Context: Name of the Developer view in the view selectors. Room: ~12 characters.
shell-audience-developer = Developer
# Context: First-run answer to "How will you use TopEmu?": the Player view. Room: ~24 characters.
shell-audience-play-games = Play games
# Context: First-run answer to "How will you use TopEmu?": the Developer view. Room: ~24 characters.
shell-audience-make-games = Make or debug games

## Hosted libretro cores: menu, command palette and status bar (E3.8-2).

# Context: Game menu item and command palette row: pick a ROM and open it with a hosted libretro core. Room: ~32 characters.
shell-menu-open-with-libretro = Open with libretro core…
# Context: Settings menu item and command palette row: open Settings on the Libretro cores page. Room: ~24 characters.
shell-menu-libretro-cores = Libretro cores…
# Context: Status line chip while a hosted libretro core is running without a version string; $name is the core's name. Room: ~28 characters.
shell-chip-hosted-core = Core: { $name }
# Context: Status line chip while a hosted libretro core is running; $name is the core's name, $version its version. Room: ~36 characters.
shell-chip-hosted-core-version = Core: { $name } { $version }
# Context: Tooltip and screen reader description of the hosted core chip without a version; $name is the core's name. Room: one sentence.
shell-chip-hosted-core-description = Running via hosted libretro core { $name }.
# Context: Tooltip and screen reader description of the hosted core chip; $name is the core's name, $version its version. Room: one sentence.
shell-chip-hosted-core-version-description = Running via hosted libretro core { $name } { $version }.
# Context: Hosted core chip tooltip appending a serialization note; $base is the description sentence above, $note is the host note. Room: two sentences.
shell-chip-hosted-core-serialization = { $base } { $note }

## PC-FX audio and CD debugger
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX sound chip. A hardware name. Room: ~16 characters.
shell-pcfx-audio = SoundBox
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX disc drive and its KING controller. Room: ~16 characters.
shell-pcfx-cd = KING CD
# Context: KING CD debugger panel, value of the phase row: the SCSI data-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-data-out = Data out
# Context: KING CD debugger panel, value of the phase row: the SCSI message-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-message-out = Message out
# Context: KING CD debugger panel, value of the CD-DA row: audio playback is in fast scan. Also used by the PC Engine CD panel. Room: ~16 characters.
shell-pcfx-scanning = Scanning
# Context: SoundBox debugger panel, row label for two numbers: clocks to the next ADPCM nibble and the next tick of the base rate, both in half clocks. Room: ~48 characters.
shell-pcfx-adpcm-timing = Nibble countdown / next base tick (half clocks)
# Context: SoundBox debugger panel, row label for a running count of the ADPCM words read from memory. Room: ~28 characters.
shell-pcfx-adpcm-words = ADPCM words fetched
# Context: SoundBox debugger panel, row label of one ADPCM channel: the word being decoded and which 4-bit part of it comes next. Room: ~32 characters.
shell-pcfx-adpcm-word-nibble = Buffered word / next nibble
# Context: SoundBox debugger panel, row label of one ADPCM channel: the change still to be applied to the output and the base ticks left to apply it. Room: ~36 characters.
shell-pcfx-adpcm-step = Pending increment / base ticks left
# Context: KING CD debugger panel, row label: the next audio sector to play, as a block number and as minutes, seconds and frames. Keep LBA and MSF. Room: ~36 characters.
shell-pcfx-next-audio = Next audio sector (LBA / MSF)
# Context: KING CD debugger panel, row label: the next data sector to read, as a block number, as a disc time, and the clocks until it arrives. Keep LBA and MSF. Room: ~48 characters.
shell-pcfx-next-read = Next data sector (LBA / MSF / clocks left)
# Context: KING CD debugger panel, row label: the position of the current sample inside its audio sector. Room: ~28 characters.
shell-pcfx-cd-sample = CD-DA sample index
# Context: KING CD debugger panel, heading above the bytes and name of the last SCSI command. Room: ~32 characters.
shell-pcfx-cdb = SCSI command bytes
# Context: KING CD debugger panel, title of a collapsible section listing the SCSI registers of the KING chip. Room: ~32 characters.
shell-pcfx-king-registers = KING SCSI registers
# Context: SoundBox debugger panel, row label for two running counts: stereo CD audio samples received, and those that were not silence. Also in the KING CD panel. Room: ~36 characters.
shell-pcfx-cdda-pairs = CD-DA pairs / nonzero pairs
# Context: KING CD debugger panel, row label for the drive's status byte and its sense (error) bytes. Room: ~28 characters.
shell-pcfx-scsi-status = SCSI status / sense

# Context: Debugger tab: PC Engine sound generator and ADPCM state. Chip names stay as they are. Room: ~20 characters.
shell-pce-audio = PSG / ADPCM
# Context: Debugger tab: PC Engine CD drive state. Product name. Room: ~20 characters.
shell-pce-cd = CD-ROM²
# Context: Note beside the channel mute boxes: muting changes what is heard, not the emulation. Room: one line.
shell-pce-listening = Mute affects playback only.
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-channel = Channel { $n }
# Context: Checkbox: silence one sound channel. Room: ~12 characters.
shell-pce-mute = Mute
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-off = Off
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-dda = Direct DAC
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-noise = Noise
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave = Wave
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-psg-counter = Counter { $counter } · Period { $period }
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave-position = Wave RAM [{ $position }] · { $wave }
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-playing = Playing
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-stopped = Stopped
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-paused = Paused
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-inactive = Inactive
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-pointers = Address / read / write
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-length = Length
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-decoder = Predictor / step index
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-nibble = Nibble
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-low = Low
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-high = High
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-buffers = Read / write buffer
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-timing = Read / write / DMA / phase tick
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-phase = Decoder phase
# Context: Checkbox that starts recording CD bus phases and data sectors. Room: ~44 characters.
shell-pce-cd-trace = Record CD phases and data sectors
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-toc = Table of contents
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-commands = Recent commands
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-unknown-command = Unknown command
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-phases = Phase history
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sectors = Data sector history
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-columns = Reference tick · LBA · MSF · Result
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-read = Read
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-unreadable = Unreadable
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-port = Port
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-base = Base
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-offset = Offset
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-increment = Increment
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-address = Address
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-tick = Reference tick
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-phase = Bus phase
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-position = Position (LBA / MSF)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-cd-sample = CD-DA sample / subcode symbol
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-disc = Disc
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-tray-open = Tray open
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-no-disc = No disc
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-bram = BRAM
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-locked = Locked
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-unlocked = Unlocked
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-next-sector = Next data sector (LBA / MSF / tick)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-queue = Sectors remaining / FIFO bytes
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-fader = Fader register / ticks remaining
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-track = Track
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-kind = Type
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-data = Data
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-audio-track = Audio
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-lead-out = Lead-out
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-bus-free = Bus free
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-command = Command
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-busy = Busy
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-data-in = Data in
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-status = Status
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-message-in = Message in
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade = Arcade Card
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ram = Arcade Card RAM
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ports = Arcade Card ports

## Atari chip debugger pages (GTIA and POKEY).

# Context: GTIA page when the registers cannot be read. Room: one line.
shell-gtia-unavailable = The GTIA viewers are unavailable at this cut.
# Context: GTIA page heading over the colour register swatches. Room: ~24 characters.
shell-gtia-colours = Colour registers
# Context: GTIA page heading over the player and missile table. Room: ~30 characters.
shell-gtia-objects = Players and missiles
# Context: Column heading: the player or missile. Room: ~10 characters.
shell-gtia-object = Object
# Context: Column heading: horizontal position. Room: ~10 characters.
shell-gtia-position = Position
# Context: Column heading: size multiplier. Room: ~10 characters.
shell-gtia-width = Width
# Context: Column heading: graphics bits. Room: ~10 characters.
shell-gtia-graphics = Graphics
# Context: Shown when the four missiles act as a fifth player. Room: one line.
shell-gtia-fifth = The missiles form a fifth player.
# Context: Shown when overlapping players mix their colours. Room: one line.
shell-gtia-multicolour = Overlapping players mix their colours.
# Context: GTIA page heading over the collision matrix. Room: ~24 characters.
shell-gtia-collisions = Collisions
# Context: GTIA page heading of the debug render. Room: ~24 characters.
shell-gtia-render = Debug render
# Context: Checkbox that turns the debug render on. Room: ~40 characters.
shell-gtia-render-show = Show the debug render
# Context: Note under the debug render checkbox. Room: a paragraph.
shell-gtia-render-note = A parallel picture in fixed colours per object. It never changes the game's picture or the emulation.
# Context: Debug render view choice: visible area only. Room: ~20 characters.
shell-gtia-render-window = Picture window
# Context: Debug render view choice: whole raster. Room: ~24 characters.
shell-gtia-render-raw = Every colour clock
# Context: Shown before the first frame exists. Room: one line.
shell-gtia-render-waiting = Run a field to see the frame.
# Context: Debug render layer toggle. Room: ~20 characters.
shell-gtia-layer-background = Background
# Context: Debug render layer toggle for data of GTIA modes 9 and 11. Room: ~24 characters.
shell-gtia-layer-mode-data = GTIA mode data
# Context: Legend of the debug render: blanked area. Room: ~20 characters.
shell-gtia-render-blank = Blank
# Context: Legend of the debug render: priority conflict drawn black by the chip. Room: ~24 characters.
shell-gtia-render-conflict = Priority conflict
# Context: POKEY page when the chip cannot be read. Room: one line.
shell-pokey-unavailable = The POKEY viewers are unavailable at this cut.
# Context: Heading of one sound channel; $number is 1 to 4. Room: ~16 characters.
shell-pokey-channel = Channel { $number }
# Context: Checkbox that silences a channel. Room: ~10 characters.
shell-pokey-mute = Mute
# Context: Checkbox that plays only the chosen channels. Room: ~10 characters.
shell-pokey-solo = Solo
# Context: Note above the channels. Room: one line.
shell-pokey-mix-note = Mute and solo affect playback only. Solo overrides mute.
# Context: Button that clears mute and solo. Room: ~30 characters.
shell-pokey-reset = Reset mute and solo
# Context: Channel waveform: a plain square wave. Room: ~24 characters.
shell-pokey-tone-pure = Pure tone
# Context: Channel waveform: a square wave with gaps. Room: ~24 characters.
shell-pokey-tone-gated = Gated tone
# Context: Channel waveform: noise from the 9 or 17 bit generator. Room: ~30 characters.
shell-pokey-noise-long = Long-polynomial noise
# Context: Channel waveform: noise from the 4 bit generator. Room: ~24 characters.
shell-pokey-noise-poly4 = 4-bit noise
# Context: Channel holds its level without a waveform. Room: ~24 characters.
shell-pokey-volume-only = Volume only
# Context: Channel volume and current output level, both 0 to 15. Room: one line.
shell-pokey-volume = Volume { $volume } · Output { $level }
# Context: Channel divider clock and current count. Room: one line.
shell-pokey-clock = Clock { $clock } · Counter { $counter }
# Context: Value of the divider clock: the chip's own clock. Room: ~20 characters.
shell-pokey-clock-input = chip input
# Context: Value of the divider clock: the paired channel. Room: ~20 characters.
shell-pokey-clock-linked = paired channel
# Context: Channel is the low byte of a 16-bit pair. Room: one line.
shell-pokey-low-of-pair = Low half of a linked pair
# Context: Input clocks between two pulses of a channel. Room: one line.
shell-pokey-period = Period { $clocks } clocks
# Context: POKEY page heading over the interrupt table. Room: ~24 characters.
shell-pokey-irq = Interrupts
# Context: Column heading: interrupt enabled. Room: ~12 characters.
shell-pokey-enabled = Enabled
# Context: Column heading: interrupt waiting. Room: ~12 characters.
shell-pokey-pending = Pending
# Context: POKEY page heading over the paddle inputs. Room: ~24 characters.
shell-pokey-pots = Pot inputs
# Context: A pot input is still being measured. Room: ~14 characters.
shell-pokey-pot-tracking = counting
# Context: A pot input has crossed its threshold. Room: ~20 characters.
shell-pokey-pot-above = above threshold
# Context: POKEY page heading over keyboard and serial status. Room: ~40 characters.
shell-pokey-keyboard = Keyboard and serial status
# Context: Status flag set. Room: one line.
shell-pokey-framing-error = Serial framing error
# Context: Status flag set. Room: one line.
shell-pokey-key-overrun = Keyboard overrun
# Context: Status flag set. Room: one line.
shell-pokey-serial-overrun = Serial overrun
# Context: The serial input pin reads high. Room: one line.
shell-pokey-serial-high = Serial input is high
# Context: Status flag set. Room: one line.
shell-pokey-shift-down = Shift is down
# Context: Status flag set. Room: one line.
shell-pokey-key-down = A key is down
# Context: Status flag set. Room: one line.
shell-pokey-serial-busy = Serial input is busy


## PC Engine debugger symbols and guest output

# Context: Button: run to the next source line. Room: ~20 characters.
shell-debugger-pce-step-source = Step source
# Context: Tooltip of the button that runs to the next source line. Room: one line.
shell-debugger-pce-step-source-help = Run to the next source line, entering calls
# Context: Window title: text printed by the running PC Engine program. Room: ~40 characters.
shell-debugger-pce-console = PC Engine debug console
# Context: Placeholder of the breakpoint field; the words show the accepted forms. Room: ~40 characters.
shell-debugger-pce-break-hint = file:line, label or bank:offset
# Context: Window title: names from the program's symbol file. Room: ~20 characters.
shell-debugger-pce-symbols = Symbols
# Context: Placeholder of the symbol search field. Room: ~30 characters.
shell-debugger-pce-symbol-search = Name, address, or file
# Context: Symbol list: the search found nothing. Room: one line.
shell-debugger-pce-symbol-empty = No matching symbols.
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-listing = Jump to listing
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-break = Set breakpoint
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-memory = Open in memory
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-copy = Copy all
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-clear = Clear
# Context: Debug console: how many old lines were removed. Room: ~40 characters.
shell-debugger-pce-dropped = { $count } lines dropped
# Context: Debug console: shown while nothing was printed. Room: one line.
shell-debugger-pce-waiting = Waiting for PC Engine debug output.
# Context: Debug console field: CPU address whose writes are printed. Room: ~24 characters.
shell-debugger-pce-print-address = Write address
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-enable = Enable print rule
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-disable = Disable
# Context: Debug console: which address is printed; $address is hexadecimal. Room: one line.
shell-debugger-pce-print-active = Printing writes to { $address }
# Context: Debug console: the typed address was not understood. Room: one line.
shell-debugger-pce-print-invalid = Enter a hexadecimal CPU address or bank:offset.
# Context: One line of the debug console; $edge is a time and $text comes from the program. Room: one line.
shell-debugger-pce-console-line = [{ $edge } PCE ticks] { $text }
## PC Engine bus and IRQ timing.

# Context: PC Engine debugger timing panel label.
shell-pce-timing = Bus / IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-record = Record timing
# Context: PC Engine debugger timing panel label.
shell-pce-timing-clear = Clear history
# Context: PC Engine debugger timing panel label.
shell-pce-timing-counts = Gaps { $gaps } · Evicted rows { $waits } waits, { $instructions } instructions, { $irqs } IRQs
# Context: PC Engine debugger timing panel label.
shell-pce-timing-unit = Times in master clocks. Newest rows first.
# Context: PC Engine debugger timing panel label.
shell-pce-timing-waits = Video waits
# Context: PC Engine debugger timing panel label.
shell-pce-timing-instructions = Speed changes and block transfers
# Context: PC Engine debugger timing panel label.
shell-pce-timing-irqs = IRQ latency
# Context: PC Engine debugger timing panel label.
shell-pce-timing-access = Access
# Context: PC Engine debugger timing panel label.
shell-pce-timing-request = Request
# Context: PC Engine debugger timing panel label.
shell-pce-timing-strobe = Strobe
# Context: PC Engine debugger timing panel label.
shell-pce-timing-end = End
# Context: PC Engine debugger timing panel label.
shell-pce-timing-fixed = Fixed
# Context: PC Engine debugger timing panel label.
shell-pce-timing-contention = Contention
# Context: PC Engine debugger timing panel label.
shell-pce-timing-read = Read
# Context: PC Engine debugger timing panel label.
shell-pce-timing-write = Write
# Context: PC Engine debugger timing panel label.
shell-pce-timing-start = Start
# Context: PC Engine debugger timing panel label.
shell-pce-timing-duration = Duration
# Context: PC Engine debugger timing panel label.
shell-pce-timing-cycle = Initial cycle
# Context: PC Engine debugger timing panel label.
shell-pce-timing-block-bytes = Read / written bytes
# Context: PC Engine debugger timing panel label.
shell-pce-timing-source = Source
# Context: PC Engine debugger timing panel label.
shell-pce-timing-asserted = Asserted
# Context: PC Engine debugger timing panel label.
shell-pce-timing-eligible = Eligible
# Context: PC Engine debugger timing panel label.
shell-pce-timing-accepted = Accepted
# Context: PC Engine debugger timing panel label.
shell-pce-timing-handler = Handler
# Context: PC Engine debugger timing panel label.
shell-pce-timing-timer = Timer

## PC Engine debugger diagnostics and coverage export.

# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-faults = Guest faults
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-faults-record = Run detectors
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-faults-empty = No findings yet.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-faults-pad = Pad read { $clocks } master clocks after selection. Software typically waits about 27 clocks. Occurrences { $count }.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-faults-palette = Palette write during active display. This can cause visible artifacts on hardware. Occurrences { $count }.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-faults-block = { $irq } was sampled and then withdrawn during a block transfer. Observed for { $clocks } master clocks. Occurrences { $count }.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copy = Copy ca65 source
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copied = Copied the banked coverage as ca65 source.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-export-error = Could not export the coverage.

## PC-FX debugger

# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX video chips. Room: ~16 characters.
debug-fx-video = Video
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX chip event history. Room: ~16 characters.
debug-fx-events = Events
# Context: PC-FX video debugger panel, VDC pages, page button that shows the background tiles in video memory. Room: ~10 characters.
debug-fx-tiles = Tiles
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks which group of 256 tiles to show. Room: ~14 characters.
debug-fx-tile-page = Tile page
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the palette used to draw the tiles. Room: ~12 characters.
debug-fx-palette = Palette
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the sprite to show. Room: ~12 characters.
debug-fx-sprite = Sprite
# Context: PC-FX video debugger panel, position of the raster beam; $line is the raster line, $clock the clock inside that line. Room: ~28 characters.
debug-fx-beam = Line { $line } · Clock { $clock }
# Context: PC-FX video debugger panel, title of the collapsible register list. Also a page button in the PC-FXGA Aurora panel. Room: ~14 characters.
debug-fx-registers = Registers
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the register names. Room: ~12 characters.
debug-fx-register = Register
# Context: PC-FX video debugger panel, button under a preview that saves it as a picture file; it opens a file picker. Room: ~16 characters.
debug-fx-save-png = Save PNG…
# Context: PC-FX video debugger panel, warning shown under a preview when its picture file could not be made. Room: one line.
debug-fx-png-error = Could not encode the PNG.
# Context: PC-FX debugger panels, placeholder while the panel waits for its first data from the running console. Room: ~28 characters.
debug-fx-reading = Reading session…
# Context: PC-FX video debugger panel, KING page, row label: the color mode number of the background layer. Room: ~16 characters.
debug-fx-mode = Mode
# Context: PC-FX video debugger panel, KING and HuC6261 pages, label of a layer's drawing priority number. Room: ~14 characters.
debug-fx-priority = Priority
# Context: PC-FX video debugger panel, KING page, row label for the horizontal and vertical scroll of the layer. Room: ~18 characters.
debug-fx-scroll = Scroll X / Y
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's main tile map. Room: ~18 characters.
debug-fx-main = Main map
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's second tile map. Room: ~18 characters.
debug-fx-sub = Sub-map
# Context: PC-FX video debugger panel, KING page, row label, answered On or Off: whether the layer repeats past its edges. Room: ~22 characters.
debug-fx-wrap = Wrap coordinates
# Context: PC-FX video debugger panel, KING page, row label of the rotation and scaling matrix; 8.8 is the fixed-point format, keep it. Room: ~24 characters.
debug-fx-matrix = Affine matrix (8.8)
# Context: PC-FX video debugger panel, KING page, row label: the point the layer rotates and scales around. Room: ~20 characters.
debug-fx-center = Affine center
# Context: PC-FX video debugger panel, KING page, title of the collapsible list of memory-fetch instructions. Also a filter checkbox in the PC-FX events panel. Room: ~22 characters.
debug-fx-program = KING microprogram
# Context: PC-FX video debugger panel, KING page, hint above the layer preview: the picture uses present memory and scroll values, not those of each past line. Room: one line.
debug-fx-king-preview = Preview uses the current KRAM and line latches for every row.
# Context: PC-FX video debugger panel, KRAM page, label of the address field; addresses count 16-bit words. Room: ~18 characters.
debug-fx-word-address = Word address
# Context: PC-FX video debugger panel, KRAM page, tooltip of the left arrow button. Room: ~20 characters.
debug-fx-previous = Previous page
# Context: PC-FX video debugger panel, KRAM page, tooltip of the right arrow button. Room: ~20 characters.
debug-fx-next = Next page
# Context: PC-FX video debugger panel, KRAM page, line above the memory table; $page is a number, $bank is A or B. Room: ~28 characters.
debug-fx-kram-location = Page { $page } · Bank { $bank }
# Context: PC-FX debugger panels, value of a yes/no row: the feature is on. Room: ~8 characters.
debug-fx-on = On
# Context: PC-FX debugger panels, value of a yes/no row: the feature is off. Also the Rainbow decoder's state when it is disabled. Room: ~8 characters.
debug-fx-off = Off
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is waiting for work. Room: ~24 characters.
debug-fx-idle = Idle
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is looking for the byte that starts a block. Room: ~24 characters.
debug-fx-search-marker = Seeking marker
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the byte that tells the block's type. Also the row label for that byte. Room: ~24 characters.
debug-fx-marker = Block marker
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the block's length. Room: ~24 characters.
debug-fx-block-size = Reading block size
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the quantization tables. Room: ~24 characters.
debug-fx-tables = Reading tables
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder finished the block. Room: ~24 characters.
debug-fx-complete = Complete
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the block's data is invalid. Room: ~24 characters.
debug-fx-malformed = Malformed block
# Context: PC-FX video debugger panel, Rainbow page, decoder state: no valid block start was found. Also a row label answered On or Off. Room: ~24 characters.
debug-fx-no-header = No header
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the data did not arrive in time. Room: ~24 characters.
debug-fx-underrun = Underrun
# Context: PC-FX video debugger panel, Rainbow page, row label: what the picture decoder is doing. Room: ~20 characters.
debug-fx-phase = Decoder phase
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: lines left in the display window and the row being shown. Room: ~36 characters.
debug-fx-window-row = Window remaining / Output row
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: bytes left in the block and bytes searched for its start. Room: ~32 characters.
debug-fx-bytes = Bytes remaining / Scanned
# Context: PC-FX video debugger panel, Rainbow page, row label: pixels decoded from run-length data. Keep RLE. Room: ~20 characters.
debug-fx-rle-pixels = RLE pixels
# Context: PC-FX video debugger panel, Rainbow page, row label for three numbers: the JPEG decoder's column, block and bit position. Room: ~32 characters.
debug-fx-jpeg-position = JPEG column / Block / Bits
# Context: PC-FX video debugger panel, Rainbow page, row label answered On or Off: the decoder started again at a marker. Room: ~22 characters.
debug-fx-marker-restart = Marker restart
# Context: PC-FX video debugger panel, Rainbow page, shown instead of the preview before any picture strip was decoded. Room: ~40 characters.
debug-fx-no-strips = No decoded strips yet.
# Context: PC-FX video debugger panel, HuC6261 page, hint above the layer table: the rows follow the order in use, from the back layer to the front one. Room: one line.
debug-fx-mixer-order = Latched priority order, back to front.
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the layer names. Room: ~12 characters.
debug-fx-plane = Plane
# Context: PC-FX video debugger panel, HuC6261 page, column heading answered On or Off: whether the layer is shown. Room: ~12 characters.
debug-fx-enabled = Enabled
# Context: PC-FX video debugger panel, HuC6261 page, column heading: which pair of blending factors the layer uses. Room: ~14 characters.
debug-fx-blend-pair = Blend pair
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the first palette entry of the layer. Room: ~18 characters.
debug-fx-palette-offset = Palette offset
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the background of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-bg = VDC background
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the sprites of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-sprites = VDC sprites
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value as last written. Room: ~12 characters.
debug-fx-live = Live
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value the chip is using now. Room: ~12 characters.
debug-fx-latched = Latched
# Context: PC-FX events debugger panel, button that starts recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-start = Start capture
# Context: PC-FX events debugger panel, button that stops recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-stop = Stop capture
# Context: PC-FX events debugger panel, button that discards the recorded events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-clear = Clear history
# Context: PC-FX events debugger panel, hint shown while recording is off. "Start capture" is the button above it. Room: one line.
debug-fx-capture-hint = Start capture, then run or step to collect events.
# Context: PC-FX events debugger panel, shown while recording is on but nothing was recorded. Room: one line.
debug-fx-no-events = No events captured yet.
# Context: PC-FX events debugger panel, first choice of the Field list: always follow the newest field. Room: ~18 characters.
debug-fx-latest = Latest field
# Context: PC-FX events debugger panel, label of the list that picks the recorded video field (half of a frame). Room: ~10 characters.
debug-fx-field-picker = Field
# Context: PC-FX events debugger panel, entry of the Field list; $field is its number, $tick the machine time it started at. Room: ~36 characters.
debug-fx-field = Field { $field } · Tick { $tick }
# Context: PC-FX events debugger panel, warning when a field had more events than fit; $count is how many were lost. Room: ~32 characters.
debug-fx-dropped = Events dropped: { $count }
# Context: PC-FX events debugger panel, filter checkbox: writes to chip registers. Room: ~16 characters.
debug-fx-writes = Chip writes
# Context: PC-FX events debugger panel, filter checkbox: disc sectors read. Room: ~16 characters.
debug-fx-sectors = CD sectors
# Context: PC-FX events debugger panel, filter checkbox: picture blocks of the Rainbow chip. Room: ~18 characters.
debug-fx-rainbow-blocks = Rainbow blocks
# Context: PC-FX events debugger panel, filter checkbox and event text: the console was reset. A noun. Room: ~12 characters.
debug-fx-reset = Reset
# Context: PC-FX events debugger panel, name of the picture that places the events of a field by line and dot. Room: ~18 characters.
debug-fx-map = Field map
# Context: PC-FX events debugger panel, note under the field map telling what its axes are. Keep the arrows. Room: ~48 characters.
debug-fx-axes = Line ↓ · Dot from raster edge →
# Context: PC-FX events debugger panel, line above the event list; $count is the number of events left by the filters. Room: ~28 characters.
debug-fx-event-count = Events shown: { $count }
# Context: PC-FX events debugger panel, event detail, who made the write when it was not the console's processor: the emulator or debugger. Fills $actor of the next message. Room: ~12 characters.
debug-fx-host = Host
# Context: PC-FX events debugger panel, event detail of a write; $address is the hexadecimal address, $actor is "Host" or a V810 program address. Room: one line.
debug-fx-writer = Bus address { $address } · Initiated by { $actor }
# Context: PC-FX events debugger panel, event detail of a KING memory fetch; $word is the memory word address or a dash, $accepted is On or Off. Room: one line.
debug-fx-fetch-detail = KRAM word { $word } · Bank match { $accepted }
# Context: PC-FX events debugger panel, event detail, button that shows the instruction in the disassembly. Room: ~22 characters.
debug-fx-listing = Show in listing
# Context: PC-FX events debugger panel, added after a field's name: recording started in the middle of it. Room: ~10 characters.
debug-fx-partial = Partial
# Context: PC-FX events debugger panel, added after a field's name: the field has not ended yet. An adjective. Room: ~10 characters.
debug-fx-open = Open
# Context: PC-FX events debugger panel, event text: a register write; $chip is a chip name, $port and $value are hexadecimal. Room: ~48 characters.
debug-fx-write = { $chip } write { $port } ← { $value }
# Context: PC-FX events debugger panel, event text: the interrupt lines changed; $lines is hexadecimal, $level a number or a dash. Room: ~48 characters.
debug-fx-irq = IRQ lines { $lines } · V810 level { $level }
# Context: PC-FX events debugger panel, event text: the processor took an interrupt; $code is its hexadecimal exception code. Room: ~32 characters.
debug-fx-irq-accept = V810 accepted IRQ { $code }
# Context: PC-FX events debugger panel, event text: a DMA byte was acknowledged; $initiator is a chip name, $lane the byte's number, $address and $value are hexadecimal. Room: ~48 characters.
debug-fx-ack = { $initiator } ACK byte { $lane } · { $address } ← { $value }
# Context: PC-FX events debugger panel, event text: added after a DMA event: no memory exists at the address written. Room: ~28 characters.
debug-fx-unmapped = Unpopulated destination
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: a data sector. Room: ~10 characters.
debug-fx-data = Data
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: only the sector's header was read. Room: ~10 characters.
debug-fx-header = Header
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: an audio sector. Room: ~10 characters.
debug-fx-audio = Audio
# Context: PC-FX events debugger panel, event text: a disc sector was read; $lba is its block number, $kind is Data, Header or Audio. Room: ~32 characters.
debug-fx-sector = CD sector { $lba } · { $kind }
# Context: PC-FX events debugger panel, event text: the KING chip ran a fetch instruction; $slot is its number, $instruction is hexadecimal, $dot the position on the line. Room: ~52 characters.
debug-fx-slot = KING slot { $slot } · { $instruction } · Fetch dot { $dot }
# Context: PC-FX events debugger panel, event text: the Rainbow chip changed state on a picture block; $marker is hexadecimal, $state is a decoder state such as "Complete". Room: ~48 characters.
debug-fx-block = Rainbow block { $marker } · { $state }
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the gamepad ports. Room: ~20 characters.
debug-fx-input = Controller ports
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the system control registers. Room: ~20 characters.
debug-fx-system = System control
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the timer. Room: ~12 characters.
debug-fx-timer = Timer

## Atari 5200 video debugger

# Context: Atari 5200 debugger, Display list and ANTIC DMA panels before any video frame was captured. Room: one line.
debug-a5200-wait = Run or step the Atari 5200 to capture video activity.
# Context: Atari 5200 display list debugger: collapsible heading over the bytes the selected line reads. LMS is the ANTIC "load memory scan" instruction flag. Room: ~30 characters.
debug-a5200-screen-memory = LMS screen memory
# Context: Atari 5200 display list debugger: collapsible heading over the pictures of the character sets. Room: ~24 characters.
debug-a5200-charset = Character set
# Context: Atari 5200 debugger: heading over the player/missile graphics, and the ANTIC DMA map legend entry for their fetches. Room: ~24 characters.
debug-a5200-player-missile = Player/missile
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per scanline. Room: ~30 characters.
debug-a5200-single-line = Single-line resolution
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per two scanlines. Room: ~30 characters.
debug-a5200-double-line = Double-line resolution
# Context: Atari 5200 display list debugger: caption over the missile graphics column. Room: ~12 characters.
debug-a5200-missiles = Missiles
# Context: Atari 5200 display list debugger: caption over one player graphics column; $number is 0 to 3. Room: ~12 characters.
debug-a5200-player = Player { $number }
# Context: Row of the Atari 5200 display list: a blank-line instruction; $count is the number of blank scanlines, 1 to 8. Room: ~16 characters.
debug-a5200-blank = Blank × { $count }
# Context: Row of the Atari 5200 display list: an ANTIC graphics or text mode; $mode is one hex digit. Room: ~12 characters.
debug-a5200-mode = Mode { $mode }
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU had this cycle. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-cpu = CPU
# Context: Atari 5200 ANTIC DMA map, legend and cell details: memory refresh had this cycle. Room: ~28 characters.
debug-a5200-refresh = Refresh
# Context: Atari 5200 ANTIC DMA map, legend and cell details: display list fetch. Also the name of the display list debugger tab. Room: ~28 characters.
debug-a5200-dl = Display list
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the address operand of a display list instruction. Room: ~28 characters.
debug-a5200-lms = LMS
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of a character code (which character to draw). Room: ~28 characters.
debug-a5200-name = Character code
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the pixel data of a character. Room: ~28 characters.
debug-a5200-data = Character data
# Context: Atari 5200 ANTIC DMA map, legend and cell details: one fetch serving as both character code and character data. Room: ~28 characters.
debug-a5200-name-data = Character code and data
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of bitmap screen data. Room: ~28 characters.
debug-a5200-playfield = Playfield
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU was stopped by the WSYNC register. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-wsync = WSYNC
# Context: Atari 5200 ANTIC DMA map, legend and cell details: nobody used the cycle. Room: ~28 characters.
debug-a5200-idle = Idle
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the capture has no information about this cycle. Room: ~28 characters.
debug-a5200-unobserved = Unobserved
# Context: Atari 5200 ANTIC DMA debugger: legend and event list entry for a CPU write to a hardware register. Room: ~24 characters.
debug-a5200-register-write = Register write
# Context: Atari 5200 ANTIC DMA debugger: the non-maskable interrupt, in the legend and event list. A hardware signal name. Room: ~12 characters.
debug-a5200-nmi = NMI
# Context: Atari 5200 ANTIC DMA debugger: an interrupt request from the POKEY chip, in the legend and event list. Room: ~16 characters.
debug-a5200-irq = POKEY IRQ
# Context: Atari 5200 ANTIC DMA debugger: selector for the page with the cycle-by-scanline map. Room: ~14 characters.
debug-a5200-grid = DMA map
# Context: Name of the Atari 5200 debugger tab about the cycles ANTIC takes from the CPU. Room: ~14 characters.
debug-a5200-dma = ANTIC DMA
# Context: Atari 5200 ANTIC DMA debugger: selector for the page listing register writes and interrupts. Room: ~14 characters.
debug-a5200-events = Events
# Context: Atari 5200 ANTIC DMA debugger: selector for the page counting CPU cycles per scanline. Also used by the Atari 7800 DMA budget. Room: ~14 characters.
debug-a5200-budget = Cycle budget
# Context: Button in the Atari 5200 and 7800 DMA debuggers: jump to the selected instruction in the disassembly. Room: ~24 characters.
debug-a5200-listing = Show in listing
# Context: Atari 5200 ANTIC DMA debugger: the display list interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-dli = DLI
# Context: Atari 5200 ANTIC DMA debugger: the vertical blank interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-vbi = VBI
# Context: Atari 5200 ANTIC DMA debugger, event list: the moment the NMI line signals, followed by the interrupt name. Room: ~16 characters.
debug-a5200-edge = NMI edge
# Context: Atari 5200 ANTIC DMA debugger, event list: the CPU started an interrupt handler, followed by its name and address. Room: ~22 characters.
debug-a5200-entry = Interrupt entry
# Context: Atari 5200 ANTIC DMA cycle budget: label before the count for the whole screen. Room: ~12 characters.
debug-a5200-screen = Screen
# Context: Atari 5200 ANTIC DMA cycle budget: explains the "CPU/observed" number pairs below. Room: two lines.
debug-a5200-budget-description = CPU cycles / observed cycles. DLI lines are also counted in the screen budget.
# Context: Atari 5200 ANTIC DMA debugger: empty state of the event list. Room: one line.
debug-a5200-no-events = No register writes or interrupts captured.

# Context: Title and menu item of the debugger panel that measures where the processors spend time.
shell-debugger-profiler = Profiler
# Context: Debugger panels, button that starts recording. Room: ~20 characters.
shell-debugger-capture-start = Start capture
# Context: Debugger panels, button that stops recording. Room: ~20 characters.
shell-debugger-capture-stop = Stop capture
# Context: Debugger panels, button that empties the record. Room: ~20 characters.
shell-debugger-capture-clear = Clear history
# Context: Profiler summary line. Both values are counts.
shell-debugger-jag-profile-totals = { $instructions } instructions · { $ticks } reference ticks
# Context: Profiler note that explains how a processor's time is counted.
shell-debugger-jag-profile-time = Counts time from instruction start to retirement. Instruction times can overlap.
# Context: Profiler warning when the record has gaps. All values are counts.
shell-debugger-jag-profile-loss = Partial profile · { $omitted } omitted executions · { $unpaired } unpaired retirements · { $abandoned } abandoned starts
# Context: Profiler table header with three columns. Keep the spacing between them.
shell-debugger-jag-profile-columns = Address   Executions        Ticks
# Context: Title of the panel that shows how much each chip uses the main bus.
shell-debugger-jag-load = Bus load
# Context: Bus load panel, the measured period. $ticks is its length.
shell-debugger-jag-load-field = Last complete video field · { $ticks } reference ticks
# Context: Bus load table header: the chip that uses the bus. Room: ~16 characters.
shell-debugger-jag-load-master = Master
# Context: Bus load table header: percentage of time on the bus. Room: ~16 characters.
shell-debugger-jag-load-busy = Bus share
# Context: Bus load table header: how often the chip got the bus. Room: ~16 characters.
shell-debugger-jag-load-grants = Grants
# Context: Bus load table header: time spent waiting for the bus. Room: ~16 characters.
shell-debugger-jag-load-wait = Wait ticks
# Context: Bus load panel before the first measurement.
shell-debugger-jag-load-waiting = Run through a complete video field to see bus load.
# Context: Bus load table row: the chip that builds the picture. A hardware name.
shell-debugger-jag-object-processor = Object Processor
# Context: Bus load table row: the chip that copies and fills memory. A hardware name.
shell-debugger-jag-blitter = Blitter

## PC-FXGA debugger

# Context: PC-FXGA Aurora debugger panel, page button for one of the two picture buffers; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-buffer = Display buffer { $buffer }
# Context: PC-FXGA Aurora debugger panel, page button for the depth buffer of the 3D chip. Room: ~12 characters.
debug-fxga-depth = Z buffer
# Context: PC-FXGA Aurora debugger panel, page button for the texture memory. Room: ~14 characters.
debug-fxga-texture = Texture RAM
# Context: PC-FXGA Aurora debugger panel, label of the number field that picks the part of texture memory to show. Room: ~16 characters.
debug-fxga-bank = Texture bank
# Context: PC-FXGA Aurora debugger panel, position of the Aurora chip's raster beam; $line is the line, $dot the dot. Room: ~28 characters.
debug-fxga-beam = Aurora line { $line } · Dot { $dot }
# Context: PC-FXGA Aurora debugger panel, which picture buffer is on screen; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-front = Front buffer: { $buffer }
# Context: PC-FXGA Aurora debugger panel, hint above the depth buffer preview: brightness stands for the upper 8 bits of the depth. Room: one line.
debug-fxga-depth-preview = Grayscale shows the high byte of each Z value.
# Context: PC-FXGA Aurora debugger panel, hint above the texture preview: brightness stands for the stored value; $bits is the size of one texel in bits. Room: one line.
debug-fxga-texture-preview = Grayscale shows the raw { $bits }-bit texels.
# Context: PC-FXGA Aurora debugger panel, title of the collapsible list with the results of the last 3D vertex transform. Room: ~24 characters.
debug-fxga-results = Transform results
# Context: PC-FXGA Aurora debugger panel, FIFO page, how full the command queue is; $used is a number of words out of 32. Keep FIFO. Room: ~24 characters.
debug-fxga-fifo = FIFO: { $used } / 32 words
# Context: PC-FXGA Aurora debugger panel, FIFO page, the command being received; $header is hexadecimal, $received and $target count its words. Room: ~48 characters.
debug-fxga-packet = Packet { $header } · Body words { $received } / { $target }
# Context: PC-FXGA Aurora debugger panel, FIFO page, heading above the list of the last commands. Room: ~20 characters.
debug-fxga-recent = Recent commands
# Context: PC-FXGA Aurora debugger panel, FIFO page, shown while recording is on but no command has completed. Room: one line.
debug-fxga-no-commands = No commands have retired during capture.
# Context: PC-FXGA Aurora debugger panel, FIFO page, hint shown while recording is off. Room: one line.
debug-fxga-capture-commands = Start event capture to record completed commands.
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip changed the buffer on screen or its interrupts; $buffer is 0 or 1, $causes is hexadecimal. Room: ~40 characters.
debug-fxga-state = Aurora buffer { $buffer } · IRQ causes { $causes }
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip completed a command; $code is its hexadecimal number, $words the count of words after its header. Also in the Aurora panel. Room: ~36 characters.
debug-fxga-command = Aurora command { $code } · { $words } body words

## Atari 5200 guest diagnostics

# Context: Debugger tab that opens the panel listing likely bugs in the running game (the guest), not faults of the emulator. Room: ~24 characters.
debug-guest-faults = Guest faults
# Context: Guest faults debugger panel: button that empties the list and lets every rule report again. Room: ~24 characters.
debug-guest-fault-again = Report again
# Context: Guest faults debugger panel: note above the findings, on systems where the detectors have no start button. Room: one or two lines.
debug-guest-fault-open = The detectors run while this page is open. Each rule reports once.
# Context: Guest faults debugger panel: note when reads of memory the game never wrote cannot be detected. Room: one or two lines.
debug-guest-fault-no-ram = Checks for uninitialised memory are off. They need the detectors to run from power-on.
# Context: Guest faults debugger panel: empty state while the detectors run. Room: one line.
debug-guest-fault-empty = Nothing found yet.
# Context: Button in the Atari 5200 code and data coverage panel: copy the disassembly as source for the MADS assembler (a program name). Room: ~24 characters.
shell-a5200-cdl-copy-mads = Copy MADS source
# Context: Note in the Atari 5200 code and data coverage panel after the assembler source was copied. Room: one line.
shell-a5200-cdl-copied = Copied the cartridge source to the clipboard.

# Context: Atari 5200 Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-a5200-fault-start = Start detectors
# Context: Atari 5200 Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-a5200-fault-stop = Stop detectors
# Context: Atari 5200 Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-a5200-fault-clear = Clear findings
# Context: Atari 5200 Guest faults panel: hint shown when the detectors were started too late to check for reads of unwritten RAM. Room: one or two lines.
debug-a5200-fault-cold = Start at power-on to check for RAM reads before the first write.
# Context: Atari 5200 Guest faults panel: empty state while the detectors run. Room: one line.
debug-a5200-fault-empty = Nothing found yet.
# Context: Atari 5200 Guest faults panel: title of a finding that may be intentional behaviour. Room: ~32 characters.
debug-a5200-observation = Observation
# Context: Atari 5200 Guest faults panel: title of a finding that is likely a bug in the game. Room: ~32 characters.
debug-a5200-fault = Possible guest fault
# Context: Atari 5200 Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a5200-copy-prompt = Copy prompt
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the display list wrapped within its 1 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-list = ANTIC reached the end of a 1 KiB display list page and read the next byte from the start of the same page. This can be deliberate.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): screen data wrapped within its 4 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-screen = ANTIC reached the end of a 4 KiB screen data page and read the next byte from the start of the same page. This can be deliberate.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a graphics base address has bits the hardware ignores. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-base = The value written to PMBASE or CHBASE sets bits that ANTIC ignores at this alignment.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a display list interrupt nested inside another. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-dli = A display list interrupt arrived while an earlier one was still running. Check that the handler returns before the next interrupt.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the vertical blank handler overran. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vbi = The vertical blank handler was still running at the next vertical blank. Check how much work it does before returning.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an interrupt vector was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vector = The interrupt handler read a byte of its RAM vector before anything had written it. Set both bytes before enabling the interrupt.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a POKEY interrupt was never acknowledged. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-irq = The same POKEY interrupt source stayed pending across three entries. Check where the handler acknowledges that source.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an analog controller position was read too early. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-pot = The game read a POT register while its scan was still running. Wait for that channel’s bit in ALLPOT to clear if you need the final value.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): RAM was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-ram = The CPU read RAM before anything had written that byte. Check where the program initializes it.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the stack overflowed. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-stack = More than 256 stack bytes were still in use, so a push overwrote a live byte. Check for unbalanced pushes or calls that never return.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the CPU stopped on a JAM instruction. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-jam = SALLY fetched a JAM instruction and stopped executing. Check the instruction and how control reached it.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a cartridge bank switch that looks accidental. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-hotspot = A write reached a cartridge bank selector during an indexed store from outside the selector range or a dummy write. Check the address and whether the bank switch was intended.
# Context: Atari 5200 Guest faults panel: where a finding happened. $address is a hex address, $frame and $line count the video frame and scanline, $slot is the machine cycle within the line. Room: one line.
debug-a5200-fault-facts = Address { $address } · Frame { $frame } · Line { $line } · Slot { $slot }
# Context: Atari 5200 Guest faults panel: the byte involved in a finding; $value is hex. Added after the location line. Room: ~20 characters.
debug-a5200-fault-value = Value { $value }
# Context: Line of the copied Atari 5200 finding prompt: $pc is the address of the CPU instruction, maybe with a symbol name. Room: one line.
debug-a5200-fault-pc = CPU instruction { $pc }
# Context: Question ending the copied prompt for a finding that may be intentional; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-observation = Help me check whether this Atari 5200 behavior is intentional and explain what the hardware does.
# Context: Question ending the copied prompt for a likely fault; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-fault = Help me trace the cause of this Atari 5200 finding and suggest a change if needed.
# Context: MARIA display list tab in the Atari 7800 debugger.
debug-a7800-dl = MARIA display list

# Context: Empty state of the MARIA display list debugger.
debug-a7800-dl-wait = Waiting for MARIA DMA…

# Context: Zone list heading in the MARIA display list debugger.
debug-a7800-zones = Zones

# Context: Raster line selector in the MARIA display list debugger.
debug-a7800-lines = Raster lines

# Context: Object list heading in the MARIA display list debugger.
debug-a7800-objects = Objects

# Context: Heading above the indexed-colour object preview.
debug-a7800-object-preview = Object preview (palette indices)

# Context: Atari 7800 debugger toolbar: button that runs to the next line of the loaded source file.
shell-debugger-step-source = Step source
# Context: Atari 7800 debugger toolbar: tooltip of the "Step source" button. It follows calls into subroutines.
shell-debugger-step-source-help = Run to the next source line, entering calls

# Context: Atari 7800 debugger tab and headings above the recent opcode fetches.
debug-a7800-symbols = Symbols and source
# Context: Atari 7800 debugger, Symbols and source panel: column header for the SALLY (6502) CPU address of each recently fetched opcode.
debug-a7800-fetch-address = SALLY address
# Context: Atari 7800 debugger, Symbols and source panel: column header for the cartridge ROM offset each recently fetched opcode was read from.
debug-a7800-fetch-offset = ROM offset
# Context: Atari 7800 debugger, Symbols and source panel: shown in place of the recent opcode fetches table when nothing was captured.
debug-a7800-fetch-empty = No opcode fetches captured in this field.

## Atari 7800 graphics viewers

# Context: Debugger tab that opens the Atari 7800 graphics viewers (frame, character sheet, palettes, line buffers).
debug-a7800-gfx = Graphics
# Context: Atari 7800 debugger, Graphics panel: shown when the emulator cannot provide the graphics view at the current stopping point.
debug-a7800-gfx-unavailable = Graphics viewers are unavailable at this cut.
# Context: Atari 7800 debugger, Graphics panel: tab showing the captured video frame.
debug-a7800-gfx-frame = Frame
# Context: Atari 7800 debugger, Graphics panel: tab showing cartridge graphics decoded from a chosen address, as pixels or as characters.
debug-a7800-gfx-sheet = Graphics and characters
# Context: Atari 7800 debugger, Graphics panel: tab showing the background colour and the eight MARIA palettes.
debug-a7800-gfx-palettes = Palettes
# Context: Atari 7800 debugger, Graphics panel: tab showing the contents of MARIA's two line RAM buffers.
debug-a7800-gfx-lines = Line buffers
# Context: Atari 7800 debugger, Graphics panel: warning that the capture buffer overflowed. { $count } is the number of records lost.
debug-a7800-gfx-dropped = { $count } records did not fit in the capture.
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each object on the captured frame.
debug-a7800-gfx-objects = Object outlines
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each display zone on the captured frame.
debug-a7800-gfx-zones = Zone outlines
# Context: Atari 7800 debugger, Graphics panel: note explaining black lines, which were displayed by the TIA (2600 video chip) and are not captured.
debug-a7800-gfx-tia = Some captured lines showed TIA video and are black here.
# Context: Atari 7800 debugger, Graphics panel: shown instead of the frame before any frame has been captured.
debug-a7800-gfx-wait = Start capture, then run or step to see the frame.
# Context: Atari 7800 debugger, Graphics panel: label above the checkboxes that hide palettes, zones or objects from the drawn image only, without changing the game.
debug-a7800-gfx-hide = Hide in this view only
# Context: Atari 7800 debugger, Graphics panel: button that unhides every hidden palette, zone and object.
debug-a7800-gfx-show-all = Show all
# Context: Atari 7800 debugger, Graphics panel: checkbox that hides one display zone. { $address } is the zone's hexadecimal address, such as $1F00.
debug-a7800-gfx-zone = Zone { $address }
# Context: Atari 7800 debugger, Graphics panel: checkbox that decodes the graphics as character (indirect) mode, where bytes are character codes.
debug-a7800-gfx-characters = Characters
# Context: Atari 7800 debugger, Graphics panel: label of the hexadecimal start address of the graphics being decoded.
debug-a7800-gfx-address = Address
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many bytes wide each decoded object is.
debug-a7800-gfx-bytes = Bytes wide
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many scan lines tall each decoded object is.
debug-a7800-gfx-rows = Lines
# Context: Atari 7800 debugger, Graphics panel: label of the number input choosing which palette (0 to 7) colours the decoded graphics.
debug-a7800-gfx-palette = Palette
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently displaying.
debug-a7800-gfx-shown = On screen
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently filling for a later line.
debug-a7800-gfx-building = Being built
# Context: Debugger tab that opens the Atari 7800 memory, trace, code/data and profiler views.
debug-a7800-memory = Atari 7800 memory
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's work RAM, including its mirrored addresses.
debug-a7800-ram = Console RAM and mirrors
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM inside the RIOT (6532) chip.
debug-a7800-riot-ram = RIOT RAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the I/O and timer registers of the RIOT (6532) chip.
debug-a7800-riot-io = RIOT registers
# Context: Atari 7800 debugger, memory panel: memory region choice for the registers of the MARIA video chip.
debug-a7800-maria = MARIA registers
# Context: Atari 7800 debugger, memory panel: memory region choice for the recorded copy of values written to the write-only TIA registers.
debug-a7800-tia-shadow = TIA write shadow
# Context: Atari 7800 debugger, memory panel: memory region choice for the cartridge's ROM.
debug-a7800-cart-rom = Cartridge ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for RAM on the cartridge.
debug-a7800-cart-ram = Cartridge RAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's BIOS ROM.
debug-a7800-bios = BIOS ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for the ROM of the High Score Cartridge (HSC).
debug-a7800-hsc-rom = HSC ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for the battery-backed save RAM of the High Score Cartridge (HSC).
debug-a7800-hsc-sram = HSC SRAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM of the XM expansion module.
debug-a7800-xm-ram = XM RAM
# Context: Atari 7800 debugger, memory panel: tab listing the captured execution and bus events.
debug-a7800-trace = Trace
# Context: Atari 7800 debugger, memory panel: tab of the code/data log, which marks how each cartridge byte was used.
debug-a7800-cdl = Code / data
# Context: Atari 7800 debugger, memory panel: legend of the code/data log; each two-digit hexadecimal value is a flag bit. DLL is display list list, DL is display list.
debug-a7800-cdl-key = 01 CPU opcode · 02 CPU operand · 04 CPU data · 08 DLL · 10 DL · 20 MARIA map · 40 MARIA graphics
# Context: Atari 7800 debugger, memory panel: column headings above the profiler rows: program counter, storage location, instruction count, clock ticks spent.
debug-a7800-profile-columns = PC · Storage · Instructions · Ticks
# Context: Atari 7800 debugger, memory panel: placeholder in the search box for finding a byte value, typed in hexadecimal, in the memory view.
debug-a7800-find-byte = Find hex byte
# Context: Atari 7800 debugger, memory panel: heading above the last recorded SALLY CPU write to the selected byte.
debug-a7800-last-writer = Last writer
# Context: Atari 7800 debugger, memory panel: shown when the captured history holds no write to the selected byte.
debug-a7800-no-writer = No write in captured history
# Context: Atari 7800 debugger, memory panel: label of the number input choosing which page of a long region or log is shown.
debug-a7800-bank = Bank
# Context: Atari 7800 debugger, memory panel: warning that trace records were lost; the number lost follows this text.
debug-a7800-dropped = Dropped records
## Atari 7800 DMA budget and events
# Context: Debugger tab and heading for MARIA's DMA time per scan line and the DMA and register events.
debug-a7800-dma-budget = DMA budget / events
# Context: Atari 7800 debugger, DMA budget panel: shown before any DMA or register events have been captured.
debug-a7800-dma-wait = Run or step the Atari 7800 to capture DMA and register activity.
# Context: Atari 7800 debugger, DMA budget panel: warning that the capture does not cover the whole frame. { $lost } is the number of records lost.
debug-a7800-dma-partial = Partial capture · { $lost } records dropped
# Context: Atari 7800 debugger, DMA budget panel: toggle that selects the grid of events by scan line and position, instead of the budget view.
debug-a7800-dma-grid = Event grid
# Context: Atari 7800 debugger, DMA budget panel: legend entry and event label for time the CPU is stopped by MARIA's HALT signal.
debug-a7800-dma-halt = MARIA HALT
# Context: Atari 7800 debugger, DMA budget panel: legend entry for where MARIA ran out of DMA time on a line.
debug-a7800-dma-overrun = Budget cutoff
# Context: Atari 7800 debugger, DMA budget panel: label of the slider choosing which scan line's figures are shown.
debug-a7800-dma-line = Line
# Context: Atari 7800 debugger, DMA budget panel: figures for the chosen line. { $dma } is MARIA DMA time in dots, { $cpu } CPU cycles granted, { $slow } slow CPU cycles, { $seen } clock ticks captured.
debug-a7800-dma-line-budget = DMA { $dma } dots · CPU { $cpu } granted cycles · { $slow } slow cycles · { $seen } observed ticks
# Context: Atari 7800 debugger, DMA budget panel: button that filters events to the line's display zone. { $address } is the hexadecimal DLL (display list list) entry address.
debug-a7800-dma-zone = Show events for DLL { $address }
# Context: Atari 7800 debugger, DMA budget panel: checkbox that shows DMA passes and CPU cycle events alongside register accesses.
debug-a7800-dma-timing = DMA and CPU timing
# Context: Atari 7800 debugger, DMA budget panel: button that removes the display zone filter. { $address } is the filtered hexadecimal DLL entry address.
debug-a7800-dma-clear-zone = Clear DLL filter ({ $address })
# Context: Atari 7800 debugger, DMA budget panel: caption of the event grid: rows are scan lines, columns are clock ticks from the start of the line.
debug-a7800-dma-grid-axis = Line × reference tick within the line
# Context: Atari 7800 debugger, DMA budget panel: button that clears the grid cell filter. { $line } is the selected scan line, { $tick } the selected tick within it.
debug-a7800-dma-show-all = Show all events (selected { $line } × { $tick })
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the MARIA video chip.
debug-a7800-dma-maria = MARIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the TIA chip.
debug-a7800-dma-tia = TIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the RIOT (6532) chip.
debug-a7800-dma-riot = RIOT
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the POKEY sound chip.
debug-a7800-dma-pokey = POKEY
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering writes to the cartridge's bank switching registers.
debug-a7800-dma-bank = Bank registers
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: it reached the end marker of the display list.
debug-a7800-dma-terminator = Terminator
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out before the next object header could be read.
debug-a7800-dma-header-cutoff = Budget ended before the next header
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out partway through an object's graphics.
debug-a7800-dma-graphics-cutoff = Current object truncated
# Context: Atari 7800 debugger, DMA budget panel: event row for one MARIA DMA pass. { $request } is when DMA was requested, { $dots } its duration in dots, { $release } when the CPU is due to be released, { $cutoff } the translated reason it ended.
debug-a7800-dma-pass = DMA requested { $request } · { $dots } dots · release due { $release } · { $cutoff }
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA letting the CPU run again.
debug-a7800-dma-release = MARIA released HALT
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA raising a display list interrupt (DLI).
debug-a7800-dma-dli = DLI
# Context: Atari 7800 debugger, DMA budget panel: event label for a CPU cycle run at the slow clock speed.
debug-a7800-dma-slow = Slow CPU cycle

# Atari 7800 guest observations
# Context: Debugger tab listing likely programming faults found in the running game.
debug-a7800-guest = Guest faults
# Context: Atari 7800 debugger, Guest faults panel: button that clears what was already reported, so the faults can be reported again.
debug-a7800-guest-again = Report again
# Context: Atari 7800 debugger, Guest faults panel: hint that reads of uninitialised RAM are only tracked if the console is restarted while this panel is open.
debug-a7800-guest-ram = Power-cycle with this panel open to track RAM initialisation.
# Context: Atari 7800 debugger, Guest faults panel: shown when no faults have been found.
debug-a7800-guest-empty = Nothing found yet.
# Context: Atari 7800 debugger, Guest faults panel: button that copies a fault description as a prompt for an AI assistant.
debug-a7800-guest-copy = Copy prompt
# Context: Debugger tab and heading showing the state of the Atari 7800 sound chips.
debug-a7800-audio = 7800 audio
# Context: Atari 7800 debugger, audio panel: column header for the sound channel number.
debug-a7800-channel = Channel
# Context: Atari 7800 debugger, audio panel: column header for a POKEY channel's counter, also the label before the two YM2151 timer values.
debug-a7800-timer = Timer
# Context: Atari 7800 debugger, audio panel: column header for the value a POKEY channel currently feeds to the digital-to-analog converter.
debug-a7800-dac = DAC
# Context: Atari 7800 debugger, audio panel: column header for the note and frequency a POKEY channel is playing.
debug-a7800-pitch = Pitch
# Context: Atari 7800 debugger, audio panel: checkbox that silences one sound channel.
debug-a7800-mute = Mute
# Context: Atari 7800 debugger, audio panel: checkbox that plays only the checked sound channels.
debug-a7800-solo = Solo
# Context: Atari 7800 debugger, audio panel: footnote under the POKEY tables about the accuracy of the pitch column; Φ2 is the chip's clock.
debug-a7800-pitch-hint = POKEY notes use the nominal fast Φ2 clock. Slow bus cycles can lower the pitch.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Game menu item and command palette row, Atari 5200 only: shows or hides the on-screen keypad. Room: ~24 characters.
shell-menu-keypad = Keypad
# Context: Game menu item and command palette row, Atari 5200 only: opens joystick calibration. Room: ~28 characters.
shell-menu-calibrate-stick = Calibrate joystick…
# Context: Title of the on-screen keypad window (Atari 5200, Jaguar and others). Room: ~20 characters.
keypad-title = Keypad
# Context: Title of the on-screen keyboard window, for a console that takes a keyboard. Room: ~20 characters.
keyboard-title = Keyboard
# Context: Keypad window: tab for the controller in one port of the console; $port is 1 to 4. Room: ~10 characters.
keypad-port = Port { $port }
# Context: Keypad window: tab for the keys on the console's own case, beside the tabs for its ports. Room: ~10 characters.
keypad-console = Console
# Context: Screen reader name of a keypad key: $key is the mark on the key, $name is what the game's manual calls it.
keypad-key-named = { $key }: { $name }
# Context: Screen reader name of the picture the player chose to show above the keypad.
keypad-picture-alt = Your picture for this game's keypad
# Context: Keypad window button: opens joystick calibration. Room: ~28 characters.
keypad-calibrate = Calibrate joystick…
# Context: Keypad window button: picks a PNG file to show above the keys. Room: ~22 characters.
keypad-choose-picture = Choose picture…
# Context: Keypad window button: stops showing the chosen picture. Room: ~22 characters.
keypad-remove-picture = Remove picture
# Context: Keypad window, help for players using a gamepad. South and East are button positions. Room: two lines.
keypad-pad-hint = Move with the D-pad. South button presses the key and closes. East button just closes.
# Context: Keypad window: the chosen picture file cannot be shown. Room: two lines.
keypad-picture-unreadable = This picture cannot be shown. Choose a PNG file.
# Context: Shown when the chosen keypad picture has a file name that cannot be stored. Room: one or two sentences.
keypad-picture-name = This file name cannot be saved. Rename the file and choose it again.
# Context: Keypad window checkbox: puts key outlines directly on the chosen card picture instead of below it. Room: ~24 characters.
keypad-keys-on-picture = Keys on the picture
# Context: Keypad window button: shows or hides the four inset sliders for Keys on the picture. Room: ~16 characters.
keypad-key-area = Key area
# Context: Keypad window slider: left inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-left = Left
# Context: Keypad window slider: top inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-top = Top
# Context: Keypad window slider: right inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-right = Right
# Context: Keypad window slider: bottom inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-bottom = Bottom
# Context: Title of the window with the player's own image over the picture of the game. Room: ~24 characters.
screen-overlay-title = Screen overlay
# Context: Screen overlay window: checkbox that shows the image over the picture. Room: ~16 characters.
screen-overlay-show = Show
# Context: Screen overlay window: screen reader name of the list of the game's overlays.
screen-overlay-slot = Overlay
# Context: Screen overlay window: one row of the list of overlays; $slot is its number, 1 to 8, and $file the name of its file. Room: ~28 characters.
screen-overlay-named = { $slot }: { $file }
# Context: Screen overlay window: stands for the file name in a row that has no file. Room: ~16 characters.
screen-overlay-empty = empty
# Context: Screen overlay window: help for a row that has no file. Room: three lines.
screen-overlay-empty-help = Choose a PNG image to lay over the picture, like a plastic sheet on a television. Clear areas let the game through.
# Context: Screen overlay window button: picks a PNG file. Room: ~22 characters.
screen-overlay-choose = Choose image…
# Context: Screen overlay window button: takes the image out of this row. The file is kept. Room: ~22 characters.
screen-overlay-remove = Remove
# Context: Screen overlay window: the chosen file cannot be shown. Room: two lines.
screen-overlay-unreadable = This image cannot be shown. Choose a PNG file.
# Context: Shown when the chosen overlay has a file name that cannot be stored. Room: one or two sentences.
screen-overlay-name = This file name cannot be saved. Rename the file and choose it again.
# Context: Screen overlay window: slider for the left edge of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-left = Left
# Context: Screen overlay window: slider for the top edge of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-top = Top
# Context: Screen overlay window: slider for the width of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-width = Width
# Context: Screen overlay window: slider for the height of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-height = Height
# Context: Screen overlay window: slider for how opaque the image is. Room: ~16 characters.
screen-overlay-opacity = Opacity
# Context: Screen overlay window: slider for the light of the room on the front of the image. Room: ~16 characters.
screen-overlay-room = Room light
# Context: Screen overlay window: help under the room light slider. Room: three lines.
screen-overlay-room-help = How much the image shows where the picture is dark.
# Context: Screen overlay window button: puts the image back over the whole picture. Room: ~28 characters.
screen-overlay-reset = Cover the whole picture
# Context: Title of the joystick calibration dialog; $port is the console port, 1 to 4. Room: one line.
calibration-title = Calibrate joystick, port { $port }
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-left-stick = Calibrate controller { $number }, left stick
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-right-stick = Calibrate controller { $number }, right stick
# Context: Title of the dialog that adjusts one stick, trigger or knob. $control is the control and its port. Room: one line.
adjust-title = Adjust { $control }
# Context: Adjust dialog, above a bar that follows the player's stick or trigger; also the bar's accessible name. Room: one line.
adjust-place = Position now
# Context: Adjust dialog, choice for a knob: it goes where the stick is. Room: ~26 characters.
adjust-follow = Follow the stick
# Context: Adjust dialog, choice for a knob: it turns for as long as the stick is held. Room: ~26 characters.
adjust-turn = Turn while held
# Context: Adjust dialog, slider in percent: how far or fast the control moves. Room: ~20 characters.
adjust-sensitivity = Sensitivity
# Context: Adjust dialog, slider in percent: travel near the rest of a stick or trigger that does nothing. Room: ~20 characters.
adjust-dead-zone = Dead zone
# Context: Adjust dialog button: exchanges the control's two directions. Room: ~18 characters.
adjust-reverse = Reverse
# Context: Adjust dialog button: puts the knob of the running game in its middle. Room: ~18 characters.
adjust-center = Center
# Context: Adjust dialog button: opens the calibration of the stick. Room: ~22 characters.
adjust-calibrate = Calibrate stick…
# Context: Adjust dialog button that closes it. Every change is already in use. Room: ~16 characters.
adjust-done = Done
# Context: Game menu item, command palette row and quick menu item: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
shell-menu-console-panel = Console controls
# Context: Title of the window with the switches and knobs on the case of the emulated console. Room: ~24 characters.
console-panel-title = Console controls
# Context: Console controls window: a switch is on. Room: ~8 characters.
console-panel-on = On
# Context: Console controls window: a switch is off. Room: ~8 characters.
console-panel-off = Off
# Context: Console controls window, button beside a knob: puts it in its middle. Room: ~12 characters.
console-panel-center = Center
# Context: Console controls window, accessible name of "Center". $control is the knob. Read by screen readers only.
console-panel-center-for = Center { $control }
# Context: One button in the list of shell-chip-start-buttons. $button is its name on the console, $key the key or controller button that presses it. Room: ~16 characters.
console-panel-button-key = { $button }: { $key }
# Context: Console controls window, help for players using a gamepad. South and East are button positions. Room: two lines.
console-panel-pad-hint = Up and down choose, left and right change. South button switches or centers. East button closes.
# Context: Same help when the window has only buttons to press. Room: two lines.
console-panel-pad-hint-buttons = Up and down choose. South button presses. East button closes.
# Context: Console controls window, while a recorded movie plays. Room: one line.
console-panel-movie = The movie sets these controls.
# Context: Joystick calibration, step 1. Room: two lines.
calibration-rest = Let go of the stick, then choose Next.
# Context: Joystick calibration, step 2. Room: two lines.
calibration-circle = Move the stick all the way around a few times, then choose Save.
# Context: Joystick calibration, help for players using a gamepad. South and East are button positions. Room: two lines.
calibration-pad-hint = South button: Next or Save. East button: Cancel.
# Context: Joystick calibration button: go to step 2. Room: ~16 characters.
calibration-next = Next
# Context: Joystick calibration button: keep what was measured. Room: ~16 characters.
calibration-save = Save
# Context: Joystick calibration button: go back to step 1. Room: ~18 characters.
calibration-restart = Start over
# Context: Joystick calibration button: forget the measurements and use the standard range. Room: ~18 characters.
calibration-defaults = Use defaults
# Context: Screen reader name of the square that shows where the stick is.
calibration-plot = Position of the stick

# Atari 5200 debugger
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the GTIA chip registers. Room: ~24 characters.
debug-a5200-gtia-shadow = GTIA write shadow
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the ANTIC chip registers. Room: ~24 characters.
debug-a5200-antic-shadow = ANTIC write shadow
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the POKEY chip registers. Room: ~24 characters.
debug-a5200-pokey-shadow = POKEY write shadow
# Context: Atari 5200 profiler: collapsible heading over the execution cost of each cartridge bank. Room: ~30 characters.
debug-a5200-profile-banks = Cartridge bank totals
# Context: Atari 5200 profiler: name of the code that is in no cartridge bank. Room: ~16 characters.
debug-a5200-unbanked = Unbanked
# Context: Atari 5200 profiler: collapsible heading over the cost of each interrupt handler. Room: ~30 characters.
debug-a5200-profile-interrupts = Interrupt handlers
# Context: Atari 5200 profiler row: $name is a hex bank number or the unbanked label; $instructions counts executed instructions; $ticks counts master clock ticks. Room: one line.
debug-a5200-bank-cost = { $name } · { $instructions } instructions · { $ticks } master ticks
# Context: Atari 5200 profiler row: $source is a hardware interrupt name, $address where the handler starts, $entries how often it ran, $ticks its master clock ticks including what it calls. Room: one line.
debug-a5200-handler-cost = { $source } at { $address } · { $entries } entries · { $ticks } inclusive master ticks

## PC Engine video viewers (#597).

# Context: Video debugger tab of a PC Engine game. Room: ~10 characters.
shell-debugger-pce-tab = Video
# Context: PC Engine video panel while the other video chip is being read. Room: one line.
shell-debugger-pce-reading = Reading session…
# Context: PC Engine video panel when the viewers cannot be read. Room: one line.
shell-debugger-pce-unavailable = The video viewers are unavailable at this cut.
# Context: Button that picks one of the two video chips of a SuperGrafx; VDC is the chip name. Room: ~8 characters.
shell-debugger-pce-vdc = VDC { $number }
# Context: Page button in the PC Engine video panel: tile graphics. Room: ~12 characters.
shell-debugger-pce-tiles = Tiles
# Context: Page button and table column: color palette. Room: ~12 characters.
shell-debugger-pce-palette = Palette
# Context: Page button: chip registers. Room: ~12 characters.
shell-debugger-pce-registers = Registers
# Context: Page button: per-line raster information. Room: ~12 characters.
shell-debugger-pce-raster = Raster
# Context: Choice of which tiles to show: the background's. Room: ~24 characters.
shell-debugger-pce-background-tiles = Background tiles
# Context: Choice of which tiles to show: the 16×16 sprite blocks. Room: ~24 characters.
shell-debugger-pce-sprite-cells = Sprite cells
# Context: Palette picker entry; $number is 0–15. Room: ~14 characters.
shell-debugger-pce-palette-number = Palette { $number }
# Context: Checkbox: draw sprite cells from the second pair of bit planes. Room: ~28 characters.
shell-debugger-pce-plane-pair = Second plane pair
# Context: Tooltip of a sprite cell; $cell and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-cell-hover = Cell { $cell } · VRAM word { $address }
# Context: Tooltip of a background tile; $tile and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-tile-hover = Tile { $tile } · VRAM word { $address }
# Context: Size of the background map (BAT) in tiles. Room: one line.
shell-debugger-pce-bat-size = BAT: { $width }×{ $height } tiles
# Context: Legend of the outline drawn on the map; BXR and BYR are register names. Room: one line.
shell-debugger-pce-bat-window = Outline: screen window at BXR/BYR, wrapping at the map edges
# Context: Tooltip of a map cell; $tile is a hexadecimal number. Room: one line.
shell-debugger-pce-bat-hover = Column { $column }, row { $row } · tile { $tile } · palette { $palette }
# Context: Sprite page: no screen line exceeds the sprite limit. Room: one line.
shell-debugger-pce-no-overflow = No line has more than 16 sprite cells.
# Context: Sprite page warning; $lines is a list such as 3–5, 9. Room: one line.
shell-debugger-pce-overflow-lines = Lines over the sprite limit: { $lines }
# Context: Slider that picks the screen line to inspect. Room: ~20 characters.
shell-debugger-pce-display-line = Screen line
# Context: Sprite use of the chosen screen line. Room: one line.
shell-debugger-pce-line-load = Line { $line }: { $cells } cells wanted, { $limit } shown at most
# Context: Note under the sprite counts; SATB is the sprite table. Room: two lines.
shell-debugger-pce-selection-note = Selected in SATB order. A short blanking period can drop more cells.
# Context: Sprite table column: the sprite picture. Room: ~10 characters.
shell-debugger-pce-image = Image
# Context: Sprite table column: width and height. Room: ~10 characters.
shell-debugger-pce-size = Size
# Context: Sprite table column: pattern number. Room: ~10 characters.
shell-debugger-pce-pattern = Pattern
# Context: Sprite table column: priority over the background. Room: ~12 characters.
shell-debugger-pce-priority = Priority
# Context: Sprite table column: mirroring. Room: ~10 characters.
shell-debugger-pce-flip = Flip
# Context: Sprite table column: state on the chosen screen line. Room: ~14 characters.
shell-debugger-pce-on-line = On this line
# Context: Sprite priority value: drawn over the background. Room: ~10 characters.
shell-debugger-pce-front = Front
# Context: Sprite priority value: drawn behind the background. Room: ~10 characters.
shell-debugger-pce-behind = Behind
# Context: Sprite state on the line: displayed. Room: ~12 characters.
shell-debugger-pce-shown = Shown
# Context: Sprite state on the line: cut by the sprite limit. Room: ~12 characters.
shell-debugger-pce-sprite-dropped = Dropped
# Context: Sprite state on the line: half cut by the sprite limit. Room: ~16 characters.
shell-debugger-pce-partly-dropped = Half dropped
# Context: Heading over the background colors. Room: ~28 characters.
shell-debugger-pce-background-palettes = Background palettes
# Context: Heading over the sprite colors. Room: ~28 characters.
shell-debugger-pce-sprite-palettes = Sprite palettes
# Context: Tooltip of a color; $index and $value are hexadecimal numbers. Room: one line.
shell-debugger-pce-entry = Entry { $index } · value { $value }
# Context: Raster page: where the beam stopped; clocks are master clocks. Room: one line.
shell-debugger-pce-beam = Line { $line }, clock { $clocks }, raster counter { $counter }
# Context: Programmed horizontal display window in dots. Room: one line.
shell-debugger-pce-horizontal = Horizontal: sync { $sync }, start { $start }, width { $width }, end { $end } dots
# Context: Programmed vertical display window in lines. Room: one line.
shell-debugger-pce-vertical = Vertical: sync { $sync }, start { $start }, height { $height }, end { $end } lines
# Context: Burst mode (display off for the whole field) is active. Room: one line.
shell-debugger-pce-burst-on = Burst mode: on
# Context: Burst mode is not active. Room: one line.
shell-debugger-pce-burst-off = Burst mode: off
# Context: Registers of the VRAM copy (DMA); values are hexadecimal. Room: one line.
shell-debugger-pce-vram-dma = VRAM DMA: source { $source }, destination { $destination }, length { $length }
# Context: Sprite table copy that runs when requested. Room: one line.
shell-debugger-pce-satb-once = SATB DMA: source { $source }, on request
# Context: Sprite table copy that runs every field. Room: one line.
shell-debugger-pce-satb-repeat = SATB DMA: source { $source }, every field
# Context: Button that starts recording per-line information. Room: ~20 characters.
shell-debugger-pce-start-capture = Start capture
# Context: Button that stops the recording. Room: ~20 characters.
shell-debugger-pce-stop-capture = Stop capture
# Context: Button that empties the recording. Room: ~20 characters.
shell-debugger-pce-clear-capture = Clear history
# Context: Note under the recording buttons. Room: two lines.
shell-debugger-pce-capture-hint = Run or step after starting. Stopping or loading a state discards the lines.
# Context: Checkbox: show the field before the one in progress. Room: ~28 characters.
shell-debugger-pce-previous-field = Show previous field
# Context: Heading of the recorded lines; $field is the field number. Room: one line.
shell-debugger-pce-field = Field { $field }
# Context: Raster table column: video line. Room: ~8 characters.
shell-debugger-pce-line = Line
# Context: Raster table column: the chip's raster counter. Room: ~10 characters.
shell-debugger-pce-counter = Counter
# Context: Raster table column: display, blanking or burst. Room: ~10 characters.
shell-debugger-pce-state = State
# Context: Raster table column: clock of the line where the raster interrupt fired. Room: ~12 characters.
shell-debugger-pce-compare-clock = RCR clock
# Context: Raster table value: burst mode. Room: ~10 characters.
shell-debugger-pce-burst = Burst
# Context: Raster table value: picture lines. Room: ~10 characters.
shell-debugger-pce-display = Display
# Context: Raster table value: lines outside the picture. Room: ~10 characters.
shell-debugger-pce-blanking = Blank
# Context: SuperGrafx priority chip: width of one of its two windows. Room: one line.
shell-debugger-pce-window = Window { $number } width: { $width }
# Context: SuperGrafx: which video chip the ST0, ST1 and ST2 instructions write. Room: one line.
shell-debugger-pce-st-target = ST0–ST2 write to VDC { $number }
# Context: Button that saves the shown graphics as a PNG file. Room: ~16 characters.
shell-debugger-pce-save-png = Save PNG…
# Context: Context menu item: copy the picture. Room: ~24 characters.
shell-debugger-pce-copy-image = Copy image
# Context: Context menu item: save the picture. Room: ~24 characters.
shell-debugger-pce-save-image = Save image…

# Game Boy Advance debugger panels
# Context: GBA debugger, engine panels: state label of a channel, timer or DMA that is running now. Room: ~32 characters.
debug-gba-active = Active
# Context: GBA debugger: button that writes the edited value. Room: ~32 characters.
debug-gba-apply = Apply
# Context: Title of the GBA audio debugger panel. Room: ~32 characters.
debug-gba-audio = GBA audio
# Context: GBA PPU panel: view of the two bitmap pages (modes 3 to 5). Room: ~32 characters.
debug-gba-bitmap = Bitmap pages
# Context: GBA PPU panel: label before the number of the 16 KiB tile data block. Room: ~32 characters.
debug-gba-charblock = Character block
# Context: GBA events panel: button that forgets the collected events. Room: ~32 characters.
debug-gba-clear = Clear history
# Context: GBA debugger: the direct memory access engine. Keep the acronym. Room: ~32 characters.
debug-gba-dma = DMA
# Context: GBA events panel: label before the count of events that did not fit in the log. Room: ~32 characters.
debug-gba-dropped = Events dropped
# Context: GBA audio panel: volume envelope of a sound channel. Room: ~32 characters.
debug-gba-envelope = Envelope
# Context: Title of the GBA events debugger panel. Room: ~32 characters.
debug-gba-events = GBA events
# Context: GBA events panel: label before the number of the video field. Room: ~32 characters.
debug-gba-field = Field
# Context: GBA events panel: event type, a Direct Sound FIFO asked for more data. Room: ~32 characters.
debug-gba-fifo-request = FIFO refill request
# Context: GBA debugger: the horizontal blanking period. Keep the term. Room: ~32 characters.
debug-gba-hblank = HBlank
# Context: Title of the GBA I/O register panel. Room: ~32 characters.
debug-gba-io = GBA I/O
# Context: GBA events panel: event type, the program wrote an I/O register. Room: ~32 characters.
debug-gba-io-write = I/O write
# Context: GBA events panel: event type, an interrupt was requested. Room: ~32 characters.
debug-gba-irq = IRQ request
# Context: GBA events panel: button that shows the newest field. Room: ~32 characters.
debug-gba-latest = Latest field
# Context: GBA PPU panel: view of the separate picture layers. Room: ~32 characters.
debug-gba-layers = Layers
# Context: GBA debugger: label before a scanline number. Room: ~32 characters.
debug-gba-line = Line
# Context: GBA PPU panel: checkbox that redraws the line being displayed from the current registers. Room: ~32 characters.
debug-gba-line-preview = Recompose the current visible line
# Context: GBA PPU panel: view of a background tile map. Room: ~32 characters.
debug-gba-map = Tile map
# Context: GBA audio panel: checkbox that silences one channel in the speakers only; the emulated sound is unchanged. Room: ~32 characters.
debug-gba-mute = Mute in host playback
# Context: GBA events panel: shown while the log is empty. Room: ~32 characters.
debug-gba-no-events = Run or step to collect events.
# Context: GBA PPU panel: shown when the current video mode has no such picture. Room: ~32 characters.
debug-gba-no-image = This image is unavailable in the current mode.
# Context: GBA PPU panel: view of the sprite list. Room: ~32 characters.
debug-gba-oam = Objects
# Context: GBA PPU panel: sprite drawing cycles a line needs against the cycles it has. Room: ~32 characters.
debug-gba-obj-cost = OAM line demand / budget (cycles)
# Context: GBA events panel: button that opens the panel of the engine behind the event. Room: ~32 characters.
debug-gba-open-engine = Open engine
# Context: GBA events panel: button that shows the instruction that caused the event. Room: ~32 characters.
debug-gba-open-instruction = Open instruction
# Context: GBA PPU panel: view of the color palette. Room: ~32 characters.
debug-gba-palette = Palette
# Context: GBA PPU panel: note under the palette, background colors are above and sprite colors below. Room: ~32 characters.
debug-gba-palette-banks = BG above, OBJ below
# Context: GBA audio panel: period of a sound channel. Room: ~32 characters.
debug-gba-period = Period
# Context: GBA audio panel: follows a number, bytes of a FIFO sample word still to be played. Room: ~32 characters.
debug-gba-pipe-bytes = bytes in playback pipe
# Context: Title of the GBA picture debugger panel. Room: ~32 characters.
debug-gba-ppu = GBA PPU
# Context: GBA debugger: the cartridge prefetch buffer. Room: ~32 characters.
debug-gba-prefetch = Game Pak prefetch
# Context: GBA events panel: legend of the raster chart, lines go down and dots go right; D+cycle is the notation used in the details. Room: ~32 characters.
debug-gba-raster-axis = Line ↓ · Dot → · D+cycle in details
# Context: GBA debugger: label before the oscillator cycle at which an engine can run again. Room: ~32 characters.
debug-gba-ready = Ready at oscillator cycle
# Context: GBA debugger: reload value of a timer or DMA counter. Room: ~32 characters.
debug-gba-reload = Reload
# Context: GBA debugger: units a DMA channel still has to move. Room: ~32 characters.
debug-gba-remaining = Remaining
# Context: GBA debugger: state label of a DMA channel that may take the bus. Room: ~32 characters.
debug-gba-runnable = Runnable
# Context: GBA PPU panel: button that saves the picture shown, opens a file dialog. Room: ~32 characters.
debug-gba-save = Save PNG…
# Context: GBA audio panel: label before the step number of the sound sequencer. Room: ~32 characters.
debug-gba-sequencer = Sequencer step
# Context: GBA audio panel: checkbox that plays only this channel in the speakers. Room: ~32 characters.
debug-gba-solo = Solo in host playback
# Context: GBA events panel: button that starts collecting events. Room: ~32 characters.
debug-gba-start = Start capture
# Context: GBA events panel: button that stops collecting events. Room: ~32 characters.
debug-gba-stop = Stop capture
# Context: GBA PPU panel: view of the tile data. Room: ~32 characters.
debug-gba-tiles = Tiles
# Context: GBA events panel: event type, a timer overflowed. Room: ~32 characters.
debug-gba-timer = Timer overflow
# Context: GBA audio panel: sample memory of the wave channel. Keep the term. Room: ~32 characters.
debug-gba-wave = Wave RAM
# Context: GBA PPU panel: checkbox that outlines the windows on the picture. Room: ~32 characters.
debug-gba-window-preview = Window rectangles and sampled OBJ window on the current line
# Context: GBA PPU panel: heading of the window and blending registers. Room: ~32 characters.
debug-gba-windows = Windows and blending
# Context: GBA debugger: label before the video mode number or the mode of an engine. Room: ~32 characters.
debug-gba-mode = Mode
# Context: GBA PPU panel: label before the bitmap page number. Room: ~32 characters.
debug-gba-page = Page
# Context: GBA PPU panel: DISPCNT bit that frees sprite memory during horizontal blanking. Room: ~32 characters.
debug-gba-hblank-obj = HBlank OBJ access
# Context: GBA PPU panel: DISPCNT bit, sprite tiles are laid out in one dimension. Room: ~32 characters.
debug-gba-obj-layout = OBJ 1D
# Context: GBA PPU panel: DISPCNT bit that turns the picture off. Room: ~32 characters.
debug-gba-blank = Forced blank
# Context: GBA PPU panel: the current line equals the line chosen for the interrupt. Keep VCOUNT. Room: ~32 characters.
debug-gba-vcount-match = VCOUNT match
# Context: GBA PPU panel: drawing priority of a layer or sprite. Room: ~32 characters.
debug-gba-priority = Priority
# Context: GBA PPU panel: the mosaic effect. Room: ~32 characters.
debug-gba-mosaic = Mosaic
# Context: GBA PPU panel: label before the number of the 2 KiB tile map block. Room: ~32 characters.
debug-gba-screenblock = Screen block
# Context: GBA PPU panel: an affine background repeats beyond its edges. Room: ~32 characters.
debug-gba-wrap = Wrap
# Context: GBA PPU panel: size of a background or sprite. Room: ~32 characters.
debug-gba-size = Size
# Context: GBA DMA registers: how the destination address changes. Room: ~32 characters.
debug-gba-dst-mode = Destination mode
# Context: GBA DMA registers: how the source address changes. Room: ~32 characters.
debug-gba-src-mode = Source mode
# Context: GBA DMA registers: the channel starts again at the next trigger. Room: ~32 characters.
debug-gba-repeat = Repeat
# Context: GBA DMA registers: what triggers the transfer. Room: ~32 characters.
debug-gba-start-timing = Start timing
# Context: GBA registers: enable bit of a channel or timer. Room: ~32 characters.
debug-gba-enable = Enable
# Context: GBA timer registers: clock divider. Room: ~32 characters.
debug-gba-prescaler = Prescaler
# Context: GBA timer registers: the timer counts the overflows of the timer before it. Room: ~32 characters.
debug-gba-cascade = Cascade
# Context: GBA registers: WAITCNT bit that tells a Game Boy cartridge from a GBA one. Room: ~32 characters.
debug-gba-pak-type = Game Pak type
# Context: GBA events panel: event type, DMA refilled a Direct Sound FIFO. Room: ~32 characters.
debug-gba-fifo-refill = FIFO DMA refill
# Context: GBA PPU panel: blending register value, no effect. Room: ~32 characters.
debug-gba-blend-none = No color effect
# Context: GBA PPU panel: blending register value, two layers are mixed. Room: ~32 characters.
debug-gba-blend-alpha = Alpha blend
# Context: GBA PPU panel: blending register value, fade to white. Room: ~32 characters.
debug-gba-blend-light = Brighten
# Context: GBA PPU panel: blending register value, fade to black. Room: ~32 characters.
debug-gba-blend-dark = Darken
# Context: GBA debugger: button that starts editing a value. Room: ~32 characters.
debug-gba-edit = Edit
# Context: GBA debugger: input label, hexadecimal byte offset of the edit. Room: ~32 characters.
debug-gba-offset = Byte offset (hex)
# Context: GBA debugger: input label, hexadecimal 16-bit value of the edit. Room: ~32 characters.
debug-gba-word = Halfword (hex)
## Atari 7800 CPU and bus

# Context: Debugger tab for the SALLY CPU's instructions and the bus events shared with MARIA.
debug-a7800-cpu-bus = CPU and bus
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until MARIA starts the next display zone.
debug-a7800-step-zone = Step zone
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until the next display list interrupt (DLI).
debug-a7800-next-dli = Next DLI
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists individual bus events.
debug-a7800-bus-events = Bus events
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists executed instructions.
debug-a7800-instructions = Instructions
# Context: Atari 7800 debugger, CPU and bus panel: shown before any activity has been captured.
debug-a7800-cpu-bus-waiting = Run to capture CPU and bus activity.
# Context: Atari 7800 debugger, CPU and bus panel: describes the capture. { $since } is the clock tick it starts at, { $dropped } the number of records lost.
debug-a7800-bus-coverage = Capture from tick { $since } · { $dropped } dropped
# Context: Atari 7800 debugger, CPU and bus panel: shown in an instruction row when the instruction's bytes could not be read, so it cannot be disassembled.
debug-a7800-bytes-unavailable = Instruction bytes unavailable
# Context: Atari 7800 debugger, CPU and bus panel: tag on an event row where the CPU was given the bus for one access.
debug-a7800-grant = grant
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU being stopped. { $pin } is HALT or WSYNC, { $address } the hexadecimal address it was accessing, { $until } the tick it resumes.
debug-a7800-hold = { $pin } holds ${ $address } until tick { $until }
# Context: Atari 7800 debugger, CPU and bus panel: event row for MARIA giving the bus back to the CPU.
debug-a7800-bus-release = MARIA releases the bus
# Context: Atari 7800 debugger, CPU and bus panel: event row for a display list interrupt (DLI) reaching the CPU.
debug-a7800-dli-delivered = DLI delivered
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt. { $pin } is NMI or IRQ, { $ticks } the delay in clock ticks.
debug-a7800-interrupt-latency = { $pin } entry · { $ticks } ticks
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt whose delay is unknown. { $pin } is NMI or IRQ.
debug-a7800-interrupt-unavailable = { $pin } entry · latency unavailable
# Context: Instruction in the Remote debugger section for an Atari 7800 game, above the server address.
debug-a7800-gdb-client = Connect with a local GDB client that supports MOS 6502.

# Context: Atari 7800 debugger, memory panel: button in the code/data tab that copies the disassembled cartridge as DASM assembler source.
debug-a7800-dasm-copy = Copy DASM source
# Context: Atari 7800 debugger, memory panel: confirmation shown after the disassembly was copied to the clipboard.
debug-a7800-dasm-copied = Copied the cartridge disassembly to the clipboard.
# Context: Atari 7800 debugger, memory panel: error shown when the disassembly could not be produced.
debug-a7800-dasm-error = Could not export the cartridge disassembly.

# Context: Atari 7800 debugger, memory panel: heading shown when editing the High Score Cartridge save RAM.
debug-a7800-score-editor = High-score editor
# Context: Atari 7800 debugger, memory panel: warning under the high-score editor heading that all games use the same save and debugger edits are not kept afterwards.
debug-a7800-score-sram = Games share this save. Debugger changes stay in this session.
# Context: Atari 7800 debugger, memory panel: hint shown while the game is running and bytes cannot be edited.
debug-a7800-pause-to-edit = Pause to edit or freeze bytes.
# Context: Atari 7800 debugger, memory panel: hint shown when paused and no byte is selected.
debug-a7800-select-to-edit = Select a byte in the grid to edit or freeze a range.
# Context: Atari 7800 debugger, memory panel: placeholder in the text box for the new byte values in hexadecimal.
debug-a7800-edit-bytes = Hex bytes
# Context: Atari 7800 debugger, memory panel: button that writes the typed bytes starting at the selected address.
debug-a7800-write-bytes = Write bytes
# Context: Atari 7800 debugger, memory panel: label of the number input for how many bytes to freeze from the selected address.
debug-a7800-freeze-length = Bytes to freeze
# Context: Atari 7800 debugger, memory panel: button that locks the selected bytes at their current values.
debug-a7800-freeze-bytes = Freeze current bytes
# Context: Atari 7800 debugger, memory panel: button beside a frozen address range that releases it.
debug-a7800-unfreeze = Remove freeze

## Atari Jaguar video viewers

# Context: Title and menu item of the debugger panel for sound output.
debug-jag-audio = Jaguar audio
# Context: Title and menu item of the debugger panel for the CD unit.
debug-jag-cd = Jaguar CD
# Context: Title and menu item of the debugger panel for the save memories.
debug-jag-saves = Save devices
# Context: Title and menu item of the debugger panel for the controllers.
debug-jag-ports = Controller ports
# Context: Device panels when the emulation stopped where the device cannot be read.
debug-jag-device-unavailable = This device is unavailable at the current cut.
# Context: Audio panel label: the serial clock in use. SCLK is a register name.
debug-jag-sclk = Effective SCLK
# Context: Audio panel, value of Effective SCLK: no clock is running.
debug-jag-sclk-idle = Idle
# Context: Audio panel, value of Effective SCLK: the Jerry chip makes the clock.
debug-jag-sclk-internal = Jerry clock
# Context: Audio panel, value of Effective SCLK: the CD unit makes the clock.
debug-jag-sclk-external = External clock
# Context: Audio panel, title of the graph with the console's sound. I²S is the link's name.
debug-jag-i2s-output = I²S output
# Context: Audio panel, title of the graph with the disc's sound. CD-DA is the format's name.
debug-jag-cdda-input = CD-DA input
# Context: Audio panel graphs before any sound was recorded.
debug-jag-no-audio = Waiting for audio samples
# Context: CD and audio panels, note above a list whose oldest entries are gone.
debug-jag-history-cut = { $count } older entries dropped
# Context: CD panel label: the disc in the tray.
debug-jag-disc = Disc
# Context: CD panel, title of the list with waiting data. FIFO is the hardware's queue.
debug-jag-fifo = FIFO (32-bit words)
# Context: CD panel label: the half of a queue entry that is kept for the next read.
debug-jag-fifo-low = Latched low word
# Context: CD panel, title of one session's track list. TOC means table of contents.
debug-jag-toc-session = Session { $session } TOC
# Context: CD panel, title of the log of messages with the drive. DSA is the link's name.
debug-jag-dsa = DSA command and response log
# Context: Drive log, kind of entry: sent to the drive.
debug-jag-dsa-command = Command
# Context: Drive log, kind of entry: received from the drive.
debug-jag-dsa-response = Response
# Context: CD panel, disc number in the list of sectors read.
debug-jag-sector-disc = Disc { $disc }
# Context: Save devices panel, section title: the save memory in the cartridge.
debug-jag-cart-eeprom = Cartridge EEPROM
# Context: Save devices panel, section title: the save memory in the CD unit.
debug-jag-cd-eeprom = CD EEPROM
# Context: Save devices panel, section title. The product name of a save cartridge.
debug-jag-memory-track = Memory Track
# Context: Save devices panel, when the machine does not have this device.
debug-jag-save-unfitted = This save device is not fitted.
# Context: Save devices panel, size and number of the last change.
debug-jag-save-size = { $bytes } bytes · generation { $generation }
# Context: Save devices panel, label of the field to jump to a hexadecimal position.
debug-jag-save-offset = Hex offset
# Context: Controller ports panel label: the button row that the game selected.
debug-jag-port-latch = Row latch
# Context: Controller ports panel, title of one port.
debug-jag-port = Port { $port }
# Context: Controller ports panel: nothing is connected.
debug-jag-port-empty = Empty
# Context: Controller ports panel, device name: the console's own controller.
debug-jag-port-pad = Jaguar pad
# Context: Controller ports panel, device name: an adapter for four controllers. A product name.
debug-jag-port-tap = Team Tap
# Context: Controller ports panel, device name: a controller with a turning knob.
debug-jag-port-rotary = Rotary controller
# Context: Controller ports panel, device name: the knob controller with an identification part.
debug-jag-port-rotary-id = Rotary controller with ID diode
# Context: Controller ports panel, device name: an Atari ST mouse.
debug-jag-port-mouse-st = ST mouse
# Context: Controller ports panel, device name: a Commodore Amiga mouse.
debug-jag-port-mouse-amiga = Amiga mouse
# Context: Controller ports panel, device name: an Amiga mouse on an adapter for the Atari ST.
debug-jag-port-mouse-amiga-st = Amiga mouse on ST adapter
# Context: Controller ports panel, state of a mouse or knob: position, movement left to report, buttons.
debug-jag-port-encoder = Phase X/Y { $x }/{ $y } · pending { $dx }/{ $dy } · buttons { $buttons }
# Context: Controller ports panel, title of the button grid. Pro buttons are extra buttons of a later controller.
debug-jag-port-matrix = Switch matrix rows 0–3 · Pro buttons
# Context: Controller ports panel, one socket of the Team Tap adapter.
debug-jag-port-socket = Socket { $socket }

# Context: Tab and title of the viewer for the picture's objects.
debug-jag-video-objects = Objects
# Context: Tab and title of the viewer for the two buffers of one screen line.
debug-jag-video-line-buffers = Line buffers
# Context: Tab and title of the palette viewer. CLUT is the hardware's name.
debug-jag-video-clut = CLUT
# Context: Tab and title of the viewer for the beam position and video interrupts.
debug-jag-video-timing = Video timing
# Context: Video viewers when the emulation stopped where they cannot be read.
debug-jag-video-unavailable = The video viewers are unavailable at this cut.
# Context: Objects viewer status line. OLP and OBF are register names.
debug-jag-video-status = OLP ${ $olp } · OBF { $flag } · { $lines } lines recorded
# Context: Objects viewer before any line was recorded.
debug-jag-video-no-pass = No object pass yet. Run or step the game.
# Context: Objects viewer while recording is off.
debug-jag-video-start-frame = Start capture, then run a frame.
# Context: Objects viewer hint above the recorded picture.
debug-jag-video-click-pixel = Click a pixel to find the object that drew it. One row per recorded line.
# Context: Objects viewer button that saves the picture. The ellipsis means a file dialog follows.
debug-jag-video-save-png = Save PNG…
# Context: Objects viewer, title of the graph with the time spent on each line.
debug-jag-video-line-cost = Cost per line (system ticks)
# Context: Tooltip on one line of the cost graph. VC is the line counter, a phrase is eight bytes.
debug-jag-video-line-row = VC { $vc } · { $objects } objects · { $phrases } phrases · { $ticks } ticks
# Context: State of a recorded line: the object list is still being processed.
debug-jag-video-line-running = running
# Context: State of a recorded line: the time ran out before the list ended.
debug-jag-video-line-cut-off = cut off
# Context: Objects viewer, title of the list for the chosen line. VC is the line counter.
debug-jag-video-list-at = Object list at VC { $vc }
# Context: Objects viewer, note below a list that was shortened.
debug-jag-video-omitted = { $count } more objects not listed.
# Context: Object list header: where the object is in memory. Room: ~10 characters.
debug-jag-video-col-address = Address
# Context: Object list header: kind of object. Room: ~10 characters.
debug-jag-video-col-type = Type
# Context: Object list header: remaining lines. Room: ~8 characters.
debug-jag-video-col-height = Height
# Context: Object list header: bits per pixel. Room: ~8 characters.
debug-jag-video-col-depth = Depth
# Context: Object list header: zoom factors. Room: ~10 characters.
debug-jag-video-col-scale = Scale
# Context: Object list header: option bits. Room: ~8 characters.
debug-jag-video-col-flags = Flags
# Context: Object list header: pixels written to the line. Room: ~8 characters.
debug-jag-video-col-words = Words
# Context: Object list header: time spent. Room: ~8 characters.
debug-jag-video-col-ticks = Ticks
# Context: Object list header: result of a branch object. Room: ~12 characters.
debug-jag-video-col-branch = Branch
# Context: Object list, condition of a branch object: the beam is in the second half of the line.
debug-jag-video-second-half = 2nd half
# Context: Object list, condition of a branch object that is never true.
debug-jag-video-never = never
# Context: Object list, a branch object that was followed. $target is an address.
debug-jag-video-taken = { $condition } → ${ $target } taken
# Context: Object list, a branch object that was not followed. $target is an address.
debug-jag-video-not-taken = { $condition } → ${ $target } not taken
# Context: Details of the chosen object, first line. Header and link are its fields in memory.
debug-jag-video-object-head = { $kind } at ${ $address } · header ${ $header } · link ${ $link }
# Context: Details of the chosen object, second line. pitch, dwidth, iwidth, index and firstpix are field names.
debug-jag-video-object-data = Data ${ $data } · pitch { $pitch } · dwidth { $dwidth } · iwidth { $iwidth } · index { $index } · firstpix { $first }
# Context: Details of the chosen object when none of its lines were drawn. OP is the Object Processor.
debug-jag-video-no-rows = The OP did not reach this object's rows.
# Context: Details of the chosen object when it has no picture to show.
debug-jag-video-no-bitmap = No bitmap preview.
# Context: Title of the chosen object's picture, read from the current memory.
debug-jag-video-bitmap = Bitmap { $width }×{ $height } from memory now
# Context: Result of a click on the picture: the object that drew that pixel. VC is the line counter.
debug-jag-video-pick-object = VC { $vc } word { $word }: object { $index }, { $kind } at ${ $address }
# Context: Result of a click on the picture: the object is not in the shortened list.
debug-jag-video-pick-past = VC { $vc } word { $word }: drawn by an object past the list bound
# Context: Result of a click on the picture: only background is there.
debug-jag-video-pick-none = VC { $vc } word { $word }: no object stored it
# Context: Line buffers viewer hint. VMODE is a register name.
debug-jag-video-lines-help = 720 words each, decoded under the current VMODE. Click a word.
# Context: Line buffers viewer, title of the buffer that is on screen now.
debug-jag-video-buffer-scan = Buffer { $name } · scanning out
# Context: Line buffers viewer, title of the buffer being filled. OP is the Object Processor.
debug-jag-video-buffer-write = Buffer { $name } · OP write buffer
# Context: Line buffers viewer, the chosen word in buffers A and B.
debug-jag-video-word = Word { $word } · A ${ $a } · B ${ $b }
# Context: Palette viewer, number and value of the chosen colour.
debug-jag-video-entry = Entry { $index } · ${ $value }
# Context: Video timing viewer: current beam position. HC and VC are counter names.
debug-jag-video-beam = Beam: HC { $hc } (half { $half }) · VC { $vc } (field { $field })
# Context: Video timing viewer, beam position of one interrupt, after its sources. HC and VC are counter names.
debug-jag-video-irq-at = at: HC { $hc } (half { $half }) · VC { $vc } (field { $field })
# Context: Video timing viewer: interrupts the game turned on. INT1 is a register name.
debug-jag-video-int-enabled = INT1 enabled: { $sources }
# Context: Video timing viewer: interrupts that wait for the processor. INT1 is a register name.
debug-jag-video-int-pending = INT1 pending: { $sources }
# Context: Video timing viewer, interrupt source: the line counter.
debug-jag-video-source-video = Video
# Context: Video timing viewer, interrupt source: a stop object of the Object Processor.
debug-jag-video-source-op-stop = OP stop
# Context: Video timing viewer: the list of interrupt sources is empty.
debug-jag-video-none = none
# Context: Video timing viewer, title of the interrupt log.
debug-jag-video-irqs = Interrupts raised, newest first
# Context: Video timing viewer: recording is on and the interrupt log is empty.
debug-jag-video-irqs-empty = None recorded.
# Context: Video timing viewer: recording is off, so there is no interrupt log.
debug-jag-video-irqs-start = Start capture to record them.
# Context: Tab and title of the viewer for blitter commands. The blitter copies and fills memory.
debug-jag-blit-log = Blitter log
# Context: Blitter log choice: show the previous complete field.
debug-jag-blit-last-field = Last complete field
# Context: Blitter log choice: show the field that is still being drawn.
debug-jag-blit-running-field = Field in progress
# Context: Blitter log status line: number of commands and their total time.
debug-jag-blit-status = Commands: { $blits } · { $ticks } ticks
# Context: Blitter log warning when recording began in the middle of a field.
debug-jag-blit-partial = Capture started mid-field, so earlier commands are missing.
# Context: Blitter log warning when there were too many commands to keep.
debug-jag-blit-omitted = Log cut: { $count } more commands not kept.
# Context: Blitter log when the chosen field has no commands.
debug-jag-blit-empty = No blitter command in this field.
# Context: One row of the blitter log: number, line, size, source and destination address generators, time.
debug-jag-blit-row = #{ $index } · VC { $vc } · { $size } · A{ $source } → A{ $destination } · { $ticks } ticks
# Context: Blitter log, mark on a command that the game stopped.
debug-jag-blit-aborted = aborted
# Context: Details of the chosen blitter command. $bits lists hardware flag names.
debug-jag-blit-mode = Command ${ $command } · { $bits }
# Context: Details of the chosen blitter command: colour shading and depth, each on or off.
debug-jag-blit-shading = Gouraud: { $gouraud } · Z: { $depth }
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-on = on
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-off = off
# Context: Details of the chosen blitter command: where it reads. bpp means bits per pixel.
debug-jag-blit-source = Source A{ $generator }: base ${ $base } · pixel ({ $x }, { $y }) · { $bpp } bpp · width { $width } · X step { $step }
# Context: Details of the chosen blitter command: where it writes. bpp means bits per pixel.
debug-jag-blit-destination = Destination A{ $generator }: base ${ $base } · pixel ({ $x }, { $y }) · { $bpp } bpp · width { $width } · X step { $step }
# Context: Value of X step in the blitter details: eight bytes at a time.
debug-jag-blit-step-phrase = phrase
# Context: Value of X step in the blitter details: one pixel at a time.
debug-jag-blit-step-pixel = pixel
# Context: Value of X step in the blitter details: the position does not move.
debug-jag-blit-step-hold = held
# Context: Value of X step in the blitter details: a fractional amount set by the game.
debug-jag-blit-step-increment = increment
# Context: Details of the chosen blitter command: time, memory accesses and beam position at the start.
debug-jag-blit-cost = { $ticks } system ticks · { $reads } reads · { $writes } writes · launched at HC { $hc } VC { $vc }
# Context: Blitter details, title of the register table.
debug-jag-blit-registers = Registers at launch
# Context: Blitter viewer hint above the picture that marks a command's pixels.
debug-jag-blit-overlay = Recorded screen lines. Marked pixels show bytes this command wrote; a phrase write counts all eight bytes.
# Context: Blitter viewer when the command wrote nothing that is on screen.
debug-jag-blit-not-visible = No recorded screen line shows the written bytes.
# Context: Blitter viewer warning when a command wrote to too many places to record.
debug-jag-blit-spans-cut = Written ranges passed the record limit, so the marks are incomplete.

## PC Engine event viewer (#603).

# Context: Debugger tab: timeline of hardware events of the PC Engine. Room: ~14 characters.
shell-debugger-pce-events-tab = PCE events
# Context: Button that begins recording events. Room: ~20 characters.
shell-debugger-pce-events-start = Start capture
# Context: Button that stops recording events. Room: ~20 characters.
shell-debugger-pce-events-stop = Stop capture
# Context: Button that empties the recorded history. Room: ~20 characters.
shell-debugger-pce-events-clear = Clear history
# Context: Shown while the event capture is off. Room: ~70 characters.
shell-debugger-pce-events-hint = Start the capture, then run or step the game to collect events.
# Context: Shown while the recorded events are being fetched. Room: ~30 characters.
shell-debugger-pce-events-reading = Reading session…
# Context: Shown when the capture is on and nothing was recorded yet. Room: ~50 characters.
shell-debugger-pce-events-empty = No events yet. Run or step the game.
# Context: List entry that always shows the newest video field. Room: ~30 characters.
shell-debugger-pce-events-latest = Latest complete field
# Context: Label of the list of video fields. Room: ~12 characters.
shell-debugger-pce-events-field-picker = Field
# Context: One video field, numbered. Room: ~20 characters.
shell-debugger-pce-events-field = Field { $field }
# Context: Mark on a video field recorded only in part. Room: ~12 characters.
shell-debugger-pce-events-partial = Partial
# Context: Warning: events beyond the limit were not kept. Room: ~50 characters.
shell-debugger-pce-events-lost = { $count } events exceeded the field limit
# Context: Number of events listed below. Room: ~30 characters.
shell-debugger-pce-events-count = { $count } events shown
# Context: Accessible name of the plot of events by scanline and position. Room: ~40 characters.
shell-debugger-pce-events-map = PC Engine field event grid
# Context: Caption of the plot: rows are scanlines, columns are master clocks. Room: ~40 characters.
shell-debugger-pce-events-axes = Line ↓ · Master clock →
# Context: Which CPU instruction was running when the event happened. Room: ~40 characters.
shell-debugger-pce-events-during = During the instruction at { $address }
# Context: Button that opens the disassembly at that instruction. Room: ~24 characters.
shell-debugger-pce-events-listing = Show in listing
# Context: Filter checkbox: CPU writes to the video display controller. Room: ~16 characters.
shell-debugger-pce-events-vdc = VDC writes
# Context: Filter checkbox: CPU writes to the color encoder. Room: ~16 characters.
shell-debugger-pce-events-vce = VCE writes
# Context: Filter checkbox: CPU writes to the sound generator. Room: ~16 characters.
shell-debugger-pce-events-psg = PSG writes
# Context: Filter checkbox: interrupt activity. Room: ~16 characters.
shell-debugger-pce-events-irq = Interrupts
# Context: Filter checkbox: direct memory transfers. Room: ~16 characters.
shell-debugger-pce-events-dma = DMA
# Context: Filter checkbox: CD sectors delivered by the drive. Room: ~16 characters.
shell-debugger-pce-events-cd = CD sectors
# Context: Filter checkbox: 4-bit samples of the ADPCM decoder. Room: ~16 characters.
shell-debugger-pce-events-adpcm = ADPCM nibbles
# Context: Event: the video controller raised status bits. Room: ~30 characters.
shell-debugger-pce-events-status = { $chip } status { $bits }
# Context: Event: an interrupt input became active. Room: ~30 characters.
shell-debugger-pce-events-asserted = { $line } asserted
# Context: Event: an interrupt input became inactive. Room: ~30 characters.
shell-debugger-pce-events-released = { $line } released
# Context: Event: the timer asked for an interrupt. Room: ~30 characters.
shell-debugger-pce-events-timer-set = Timer request set
# Context: Event: the timer interrupt request was cleared. Room: ~30 characters.
shell-debugger-pce-events-timer-clear = Timer request cleared
# Context: Event: the CPU read an interrupt vector. Room: ~40 characters.
shell-debugger-pce-events-handler = Interrupt vector { $vector } → { $target }
# Context: Event: the drive delivered a data sector. Room: ~30 characters.
shell-debugger-pce-events-data-sector = Data sector { $lba }
# Context: Event: playback reached an audio sector. Room: ~30 characters.
shell-debugger-pce-events-audio-sector = CD-DA sector { $lba }
# Context: Event: the ADPCM decoder read a 4-bit sample. Room: ~40 characters.
shell-debugger-pce-events-nibble = ADPCM nibble { $value } from { $address }

# Context: Tab and title of the viewer that shows which chip used the main bus over time.
debug-jag-bus-timeline = Bus arbitration
# Context: Bus timeline when the emulation stopped where it cannot be read.
debug-jag-bus-unavailable = The bus timeline is unavailable at this cut.
# Context: Bus timeline, the period on show.
debug-jag-bus-field = Field · ticks { $start }–{ $end }
# Context: Bus timeline warning when the field had too many entries. Occupancy is the summary table.
debug-jag-bus-truncated = Timeline cut at the recording limit. Occupancy covers the entire field.
# Context: Bus timeline, bus owner: the memory refresh.
debug-jag-bus-refresh = Refresh
# Context: Bus timeline table header with three columns.
debug-jag-bus-columns = Reference ticks · Bus owner · Waiting masters
# Context: Bus timeline, bus owner: nobody.
debug-jag-bus-idle = Idle
# Context: Bus timeline entry: a memory bank opened another row.
debug-jag-bus-page = DRAM bank { $bank } · Open row { $row }
# Context: Bus timeline, label of the field for a memory address.
debug-jag-bus-address = DRAM address (hex)
# Context: Bus timeline error below the address field.
debug-jag-bus-invalid-address = Enter a DRAM address between $000000 and $1FFFFF.
# Context: Bus timeline button that shows the instruction that last wrote the address.
debug-jag-bus-writer-pc = Go to last writer at { $pc }
# Context: Bus timeline result: a chip wrote the address without a processor. DMA is that kind of transfer.
debug-jag-bus-writer-dma = Last writer: DMA beat { $beat } at tick { $at }
# Context: Bus timeline result: a write is known but not where it came from.
debug-jag-bus-writer-unknown = The last write was recorded, but its source instruction is unknown.
# Context: Bus timeline result: no write since recording began.
debug-jag-bus-writer-missing = No write recorded for this byte since tick { $from }.

# Context: Atari 7800 debugger, audio panel: label before the YM2151 status register value.
debug-a7800-ym-status = Status
# Context: Atari 7800 debugger, audio panel: column header for which operators of a YM2151 channel are keyed on (playing).
debug-a7800-ym-key-on = Key on

# Context: Button that starts the search for programming mistakes in the running game.
debug-jag-fault-start = Start detectors
# Context: Button that stops the search for programming mistakes.
debug-jag-fault-stop = Stop detectors
# Context: Button on a finding that lets its rule report once more.
debug-jag-fault-again = Report again
# Context: Note in the panel with programming mistakes.
debug-jag-fault-coverage = Up to four reports per rule. Stopping clears the findings.
# Context: Panel with programming mistakes while its list is empty.
debug-jag-fault-empty = Nothing found yet.
# Context: Finding, first line: which processor used which address.
debug-jag-fault-at = { $cpu } at { $address }.
# Context: Finding, second line: address of the instruction.
debug-jag-fault-pc = Instruction at { $pc }.
# Context: Finding with advice: a jump outside the chip's own memory (SRAM).
debug-jag-fault-jag-external-branch = A branch from external memory may corrupt prefetched instructions. Move the branch into local SRAM.
# Context: Finding with advice: a jump right after another jump. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-branch = A branch occupied a taken delay slot. Move the second branch out of the slot.
# Context: Finding with advice. MOVEI and MOVE PC are instruction names. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-move = MOVEI or MOVE PC occupied a taken delay slot. Move it out of the slot.
# Context: Finding with advice for step-by-step execution. MOVEI is an instruction name.
debug-jag-fault-jag-step-movei = Single-stepping into an external MOVEI can empty the prefetch queue. Step through a copy in local SRAM.
# Context: Finding with advice: an address that is not a multiple of the data size.
debug-jag-fault-jag-operand-alignment = A RISC operand was misaligned. Use natural alignment.
# Context: Finding with advice: a write used a value before it was ready.
debug-jag-fault-jag-indexed-store = An indexed store read an unfinished result. Force a read dependency first.
# Context: Finding with advice: a late read replaces a newer value in the same register.
debug-jag-fault-jag-load-overwrite = A pending external load targeted the same register. Insert a read dependency before the overwrite.
# Context: Finding with advice. DMAEN is the name of a control bit.
debug-jag-fault-jag-dsp-dma-store = The DSP stored a longword to DRAM with DMAEN set. Clear DMAEN before external accesses.
# Context: Finding with advice: the blitter was still busy. IDLE is the name of a status bit.
debug-jag-fault-jag-active-blitter-write = Blitter registers changed during a blit. Wait for IDLE before programming.
# Context: Finding with advice: a picture object at a wrong address.
debug-jag-fault-jag-object-alignment = An active bitmap header was misaligned. Align fixed headers to 16 bytes and scaled headers to 32 bytes.
# Context: Finding with advice: a picture list without an end mark. STOP is an object name.
debug-jag-fault-jag-object-no-stop = The object list ended without STOP. End the traversed list with a type-4 STOP object.
# Context: Finding with advice: the save memory was locked. EWEN is a command name.
debug-jag-fault-jag-eeprom-protected = A programming command reached a protected EEPROM. Send EWEN before programming.

## Game Boy Advance link desk (ADR-0034 D14).

# Context: Heading of the Game Boy Advance link desk.
gba-link-title = Game Boy Advance link
# Context: Button: leave the link desk.
gba-link-back = Back to library
# Context: Button: pause the linked consoles.
gba-link-pause = Pause
# Context: Button: continue the paused consoles.
gba-link-resume = Resume
# Context: Button: power off every linked console.
gba-link-end = End session
# Context: Label of the console count selector.
gba-link-consoles = Consoles
# Context: Name of one linked console; $number is 1 to 4.
gba-link-console = Console { $number }
# Context: Title over the screen of the focused console; $number is 1 to 4.
gba-link-console-focus = Console { $number } · focus
# Context: Label of the choice between one window and a window per console.
gba-link-screens = Screens
# Context: Choice: every console in one window.
gba-link-one-window = One window
# Context: Choice: each console in a window of its own.
gba-link-windows = A window for each console
# Context: Checkbox: the console whose window is active is the one heard.
gba-link-follow-focus = Sound follows the focused window
# Context: Checkbox: the gamepad or keys of console 1 drive whichever console has the focus.
gba-link-follow-controls = Console 1's controls follow the focus
# Context: Label of the choice of the focused console, which is heard; F6 and Alt are key names.
gba-link-focus = Focus (F6 or Alt+1–4)
# Context: Title of one console's window; $number is 1 to 4.
gba-link-window-title = Game Boy Advance — Console { $number }
# Context: Title of the window of the focused console.
gba-link-window-title-focus = Game Boy Advance — Console { $number } (focus)
# Context: Notice after the player closed one console's window.
gba-link-window-closed = A console window was closed. Every console is shown here again.
# Context: Error for a console window; $reason is English text from the system.
gba-link-window-failed = Could not show a console window: { $reason }
# Context: Notice: the linked consoles stopped on an error.
gba-link-stopped = The link session stopped.
# Context: Notice: a command was not accepted; $reason is English text from the program.
gba-link-refused = The link session refused the command: { $reason }
# Context: Notice: the session started without sound; $reason is English text from the system.
gba-link-no-audio = No audio device: { $reason }
# Context: Button: put the cartridge of the first console in every console.
gba-link-copy-cartridge = Use console 1's cartridge in all
# Context: Button on a console: opens the file picker.
gba-link-choose-cartridge = Choose cartridge…
# Context: Button on a console: empty its cartridge slot.
gba-link-remove-cartridge = Remove
# Context: Under a console without a cartridge. Single-Pak is Nintendo's name for one-cartridge multiplayer.
gba-link-empty-slot = Empty slot: waits for a Single-Pak download.
# Context: Explains the empty cartridge slot, in the setup of the link.
gba-link-download-hint = A console without a cartridge boots the BIOS and can receive a game from another console.
# Context: Shown instead of the start button while every slot is empty.
gba-link-need-cartridge = Choose a cartridge for at least one console.
# Context: Error: a multiboot (.mb) program was chosen as a cartridge.
gba-link-multiboot = A multiboot program is not a cartridge. Start it from the library.
# Context: Button: power on every console on the cable.
gba-link-start = Start link session
# Context: Shown until the first picture of the linked consoles.
gba-link-starting = Starting the consoles…
# Context: Shown in the main window while each console has its own.
gba-link-windows-live = Each console is in its own window.
# Context: Label before the controller assigned to one console.
gba-link-controls = Controls:
# Context: Controller choice: a gamepad; $number is 1 to 4.
gba-link-pad = Gamepad { $number }
# Context: Controller choice: a keyboard layout; $number is 1 to 3.
gba-link-keys = Keyboard { $number }
# Context: Controller choice: a gamepad and a keyboard layout together.
gba-link-pad-keys = Gamepad { $pad } + keyboard { $keyboard }
# Context: Controller choice: nothing drives this console.
gba-link-unassigned = Unassigned
# Context: Keys of keyboard 1, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-first = Arrows · Z X · A S · Backspace · Enter
# Context: Keys of keyboard 2, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-second = I J K L · N M · U O · H · P
# Context: Keys of keyboard 3 (numeric keypad), in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-third = Keypad 8 4 6 2 · 0 . · 7 9 · + · Enter

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Performance panel heading: how the Jaguar processors share the memory bus. Room: ~32 characters.
shell-performance-jag-bus = Memory bus by processor
# Context: Performance panel note under the Jaguar bus heading. Room: two lines.
shell-performance-jag-note = Share of a field spent holding the bus. Counted in one field every few seconds.
# Context: Performance panel line under one Jaguar processor; $percent of a field waiting for the bus, $transfers a count. Room: one line.
shell-performance-jag-wait = waited { $percent }% · { $transfers } transfers
