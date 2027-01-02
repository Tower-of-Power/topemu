# SPDX-License-Identifier: MPL-2.0
### Settings window: page list, pages and the footer row.

## Footer row, under every page.

# Context: Settings footer and first-run screen, label beside the language picker. Room: ~12 characters.
settings-language-label = Language
    .tooltip = The language of menus and messages. Auto follows the system language.
# Context: Language picker entry that follows the system; $language is the name of the language it resolved to, in that language (for example "English"). Room: ~24 characters.
settings-language-auto = Auto ({ $language })
# Context: Language picker, badge after a language whose translation is a preview (machine-assisted or incomplete). Room: ~10 characters.
settings-language-preview = Preview
# Context: Language picker tooltip line, added while a preview translation is chosen: what a preview translation is. Room: ~90 characters.
settings-language-preview-note = Preview translations are machine-assisted drafts that a fluent speaker has not reviewed yet.
# Context: Settings footer, primary button that closes the window. Changes are already applied. Room: ~10 characters.
settings-done = Done

## Window title and scope chip. Migrated in UX-B1.

# Context: Settings window heading and accessible dialog name. Room: ~16 characters.
settings-title = Settings
# Context: Chip beside the Settings heading when the window edits emulator-wide settings. Room: ~10 characters.
settings-scope-global = Global

## Controls tab: player cards (UX-A10). One card per console port.

# Context: Controls tab, heading of a player's card; $number is the console port, from 1. Room: ~12 characters.
controls-player-title = Player { $number }
# Context: Controls tab, player card: a physical controller by the host's number, from 1. Room: ~16 characters.
controls-pad-controller = Controller { $number }
# Context: Controls tab, player card: $controller is "Controller 2", $name the name the device reports. Room: ~48 characters.
controls-pad-named = { $controller } · { $name }
# Context: Controls tab, player card's controller line; $controller names the controller, $status is Connected or Disconnected. Room: ~64 characters.
controls-pad-line = { $controller } · { $status }
# Context: Controls tab, player card: the assigned controller is plugged in. Room: ~14 characters.
controls-pad-connected = Connected
# Context: Controls tab, player card: the assigned controller is unplugged; also a warning chip. Room: ~14 characters.
controls-pad-disconnected = Disconnected
# Context: Controls tab, player card when no binding row names a controller. Room: ~28 characters.
controls-pad-none = No controller assigned
# Context: Controls tab, player card chip: the pad wears A B X Y letters with A at the bottom. Brand-neutral wording. Room: ~20 characters.
controls-pad-family-xbox = Xbox-style labels
# Context: Controls tab, player card chip: the pad wears cross, circle, square and triangle. Room: ~20 characters.
controls-pad-family-playstation = Shape labels
# Context: Controls tab, player card chip: the pad wears letters with A on the right and B at the bottom. Room: ~20 characters.
controls-pad-family-switch = Switch-style labels
# Context: Controls tab, player card chip: unknown labels, so buttons are named by position. Room: ~20 characters.
controls-pad-family-generic = Position names
# Context: Controls tab, player card button: the next controller button pressed plays for this player. Room: ~18 characters.
controls-assign = Assign by press
# Context: Controls tab, accessible name of the Assign by press button; $player is "Player 1". Not shown.
controls-assign-for = Assign a controller to { $player } by pressing a button on it
# Context: Controls tab, live note while waiting for a controller press; $player is "Player 1". Room: one line.
controls-assign-listening = Press any button on the controller for { $player }. Escape cancels.
# Context: Controls tab, note after Assign by press; $controller is "Controller 2", $player is "Player 1". Room: one line.
controls-assign-done = { $controller } now plays as { $player }.
# Context: Controls tab, note after Escape during Assign by press; $player is "Player 1". Room: one line.
controls-assign-cancelled = Cancelled. { $player } keeps its controller.
# Context: Controls tab, note when the port has no controller rows to move; $player is "Player 1". Room: one line.
controls-assign-no-rows = { $player } has no controller buttons yet. Use Set up all buttons first.
# Context: Controls tab, player card button; $other is "Player 2". Room: ~22 characters.
controls-swap = Swap with { $other }
# Context: Controls tab, accessible name of the Swap button; $player and $other are "Player 1" and "Player 2". Not shown.
controls-swap-for = Swap the controllers of { $player } and { $other }
# Context: Controls tab, note after a swap; $first and $second are "Player 1" and "Player 2". Room: one line.
controls-swap-done = { $first } and { $second } swapped controllers.
# Context: Controls tab, note when one of the two players has no controller rows, so a swap changes nothing. Room: one line.
controls-swap-nothing = Nothing to swap: both players need a controller.
# Context: Controls tab, player card button that starts a step-by-step capture of every button. Room: ~22 characters.
controls-guided-start = Set up all buttons
# Context: Controls tab, accessible name of Set up all buttons; $player is "Player 1". Not shown.
controls-guided-start-for = Set up all buttons for { $player }
# Context: Controls tab, guided setup prompt; $step and $total count the steps, $action is the pad button ("Start"). Room: one line.
controls-guided-step = Step { $step } of { $total }: press the key or controller button for { $action }.
# Context: Controls tab, guided setup button: return to the previous button. Room: ~10 characters.
controls-guided-back = Back
# Context: Controls tab, guided setup button: leave this button as it is. Room: ~10 characters.
controls-guided-skip = Skip
# Context: Controls tab, guided setup button: stop the setup, keeping what was set. Room: ~10 characters.
controls-guided-cancel = Cancel
# Context: Controls tab, note when the guided setup ends; $set and $skipped count buttons. Room: one line.
controls-guided-done = Setup finished: { $set } set, { $skipped } skipped.
# Context: Controls tab, note when the guided setup is cancelled. Room: one line.
controls-guided-cancelled = Setup cancelled. Buttons set so far are kept.
# Context: Controls tab, toggle button that lights the row of each key or button pressed. Room: ~16 characters.
controls-test-mode = Test mode
# Context: Controls tab, the same toggle while test mode is on. Room: ~16 characters.
controls-test-mode-stop = Stop testing
# Context: Controls tab, live note while test mode is on. Room: one line.
controls-test-mode-hint = Press any key or controller button: its row lights up. Escape stops.
# Context: Controls tab, live note when test mode ends. Room: one line.
controls-test-mode-off = Test mode is off.
# Context: Controls tab, player card chip while test mode sees a control of this player pressed. Room: ~10 characters.
controls-test-pressed = Pressed
# Context: Controls tab, appended to a binding row's accessible description in test mode. Not shown.
controls-row-pressed = Pressed now.
# Context: Controls tab, label before the player card's peripheral picker. Room: ~12 characters.
controls-peripheral = Peripheral
# Context: Controls tab, peripheral picker entry for the device chosen for the console port above. Room: ~24 characters.
controls-peripheral-port-device = The port's own device
# Context: Controls tab, accessible name of the peripheral picker; $player is "Player 1". Not shown.
controls-peripheral-for = Peripheral for { $player }
# Context: Controls tab, heading of the How to use card; $device is the peripheral's name. Room: ~40 characters.
controls-howto-title = How to use { $device }
# Context: Controls tab, How to use card: two ways to press an action; $first is a key, $second a controller button. Room: ~40 characters.
controls-howto-or = { $first } or { $second }
# Context: Controls tab, How to use card: nothing presses this action. Room: ~12 characters.
controls-howto-unbound = Not bound
# Context: Controls tab, conflict card button: the other row takes the captured row's previous control. Room: ~10 characters.
controls-conflict-swap = Swap
# Context: Controls tab, conflict card button: the control presses both rows. Room: ~12 characters.
controls-conflict-keep-both = Keep both
# Context: Controls tab, conflict card: $control was moved from $other to $row (row names such as "B on port 1"). Room: two lines.
controls-conflict-moved = { $control } now presses { $row } and no longer presses { $other }. Swap the two rows' controls, or keep { $control } on both?
# Context: Controls tab, note after choosing Swap; $row and $other are row names such as "B on port 1". Room: one line.
controls-conflict-swapped = { $row } and { $other } swapped controls.
# Context: Controls tab, note after choosing Keep both; $control is a key or button, $row and $other row names. Room: one line.
controls-conflict-kept = { $control } now presses both { $row } and { $other }.

## Global Audio page: output rows (UX-A9). A row with one possible choice is shown as plain text.

# Context: Audio settings page, small heading above the driver, device and latency rows. Room: ~16 characters.
settings-audio-output-heading = Output
# Context: Audio settings page, caption of the audio driver choice (for example PulseAudio or WASAPI). Room: ~16 characters.
settings-audio-driver = Driver
# Context: Audio settings page, driver choice that lets SDL pick; $driver is the driver SDL runs now, such as "pipewire". Room: ~28 characters.
settings-audio-driver-automatic = Automatic ({ $driver })
# Context: Audio settings page, caption of the output device choice (speakers, headphones). Room: ~16 characters.
settings-audio-device = Output device
# Context: Audio settings page, device choice that follows the operating system's default output. Room: ~24 characters.
settings-audio-device-default = System default
# Context: Audio settings page, the chosen device when it is not connected; $device is the device's name as the system reports it. Room: ~40 characters.
settings-audio-device-missing = { $device } (not connected)
# Context: Audio settings page, caption of the output buffer length choice. Room: ~16 characters.
settings-audio-latency = Latency
# Context: Audio settings page, latency choice that keeps the driver's own buffer size. Room: ~16 characters.
settings-audio-latency-automatic = Automatic
# Context: Audio settings page, one latency choice; $ms is a number of milliseconds. Room: ~10 characters.
settings-audio-latency-ms = { $ms } ms
# Context: Audio settings page, help line under the rows; $frames is the open device's buffer in sample frames. Room: one short line.
settings-audio-buffer = The device buffer holds { $frames } sample frames.
# Context: Audio settings page, help line under the output rows. Room: one line.
settings-audio-output-help = Changes apply at once. A running game keeps playing. Lower latency reacts faster but may crackle.

## Global Video page (UX-A9).

# Context: Video settings page, caption above the read-only renderer description. Room: ~16 characters.
settings-video-renderer-label = Renderer
# Context: Video settings page, renderer description while a shader preset draws the picture. Room: ~40 characters.
settings-video-renderer-gl = OpenGL (a shader preset is on)
# Context: Video settings page, renderer description without a shader preset; $renderer is SDL's renderer name, such as "metal" or "opengl". Room: ~56 characters.
settings-video-renderer-sdl = SDL ({ $renderer }); OpenGL while a shader preset is on
# Context: Video settings page, renderer description after a shader preset was turned off because OpenGL failed; $renderer is SDL's renderer name; $preset is the preset's name. Room: ~64 characters.
settings-video-renderer-fallback = SDL ({ $renderer }); OpenGL is unavailable, so { $preset } is off
# Context: Video settings page, help line under the renderer. Room: one line.
settings-video-renderer-help = TopEmu picks the renderer: OpenGL while a shader preset is on, SDL otherwise.
# Context: Video settings page, toggle that locks the picture to the display's refresh. Room: ~16 characters.
settings-video-vsync = VSync
# Context: Video settings page, help line under the VSync toggle. Room: one line.
settings-video-vsync-help = Locks the picture to the display's refresh to avoid tearing. Applies at once.
# Context: Video settings page, note under VSync while compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = A timer paces the picture while compare is on.
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = This display driver did not accept VSync, so a timer paces the picture.
# Context: Video settings page, heading of the custom shader preset section. Room: ~32 characters.
settings-video-shader-file = Custom shader preset
# Context: Video settings page, shown in place of the path when the custom shader preset has no file. Room: ~32 characters.
settings-video-shader-file-none = No file chosen
# Context: Video settings page, button that opens the file dialog for the custom shader preset. Room: ~20 characters.
settings-video-shader-file-choose = Choose file…
# Context: Video settings page, button that forgets the custom shader preset's file. Room: ~12 characters.
settings-video-shader-file-clear = Clear
# Context: Video settings page, help line under the custom shader preset. Room: two lines.
settings-video-shader-file-help = A .slangp file. To use it, choose Custom preset as the Shader on a system's Video page. Choose the file again to reload it.
# Context: Notice and status bar text when a game's shader is Custom preset and no file was chosen. Room: two sentences.
settings-video-shader-file-missing = The custom shader preset has no file. Choose one on the Video page of the settings. The picture is drawn plain.

## Library page: the living room's preferences (UX-D5, ADR-0024 §10).

# Context: Heading of the Library page section about the living room, the full-screen interface for a TV and a controller. Room: ~24 characters.
settings-living-room-title = Living room
# Context: Library page toggle: open the living room instead of the desktop when TopEmu starts. Room: ~32 characters.
settings-living-room-start = Start in living room
# Context: Help under "Start in living room". Room: ~160 characters.
settings-living-room-start-help = TopEmu opens full screen on the living room. Its Home menu (Start button) switches to the desktop.
# Context: Library page toggle: play short generated sounds when moving, selecting and going back in the living room. Room: ~32 characters.
settings-living-room-sounds = Navigation sounds
# Context: Help under "Navigation sounds". Room: ~160 characters.
settings-living-room-sounds-help = Short tones for moving, selecting, going back and reaching an end, at the main volume.

## Per-system tabs (General, Video, Audio). Added in UX-A5.

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed by default in both Player and Developer views. Room: ~28 characters.
settings-show-advanced = Show advanced options

## Option rows (UX-B3). Labels and choices live in options.ftl.

# Context: Settings, quiet line under an option without help of its own: when a change takes effect. $timing is next-start, video-output or immediately. Room: one line.
settings-option-timing = { $timing ->
        [next-start] Applies at next start.
        [video-output] Updates video output.
       *[immediately] Applies immediately.
    }
# Context: Settings, quiet line under an option: $description says what it does (already translated, ends with a full stop), then when a change takes effect. $timing is next-start, video-output or immediately. Room: two lines.
settings-option-help = { $timing ->
        [next-start] { $description } Applies at next start.
        [video-output] { $description } Updates video output.
       *[immediately] { $description } Applies immediately.
    }
# Context: Settings, a game's option line when the game overrides it: $help is the line above, $value the global choice it replaces. Room: two lines.
settings-option-help-global = { $help } Global: { $value }.
# Context: Settings, note under an option whose saved value this build does not offer; $saved is the saved key as stored, $used the choice used instead. Room: one line.
settings-saved-value-unavailable-used = Saved value “{ $saved }” is not available, so { $used } is used.
# Context: Settings, note under an option whose saved value this build does not offer and nothing replaces; $saved is the saved key as stored. Room: one line.
settings-saved-value-unavailable = Saved value “{ $saved }” is not available.
# Context: Settings, an option's menu or switch when none of its choices is current. Room: ~16 characters.
settings-value-unavailable = Unavailable
# Context: Settings, controller menu: heading over devices that need an adapter or are for homebrew. Room: ~24 characters.
settings-value-adapters = Homebrew / adapters

## A game's Cartridge section and the Audio tab's Enhancements (UX-B3).

# Context: Game settings, Cartridge section: label of the board menu. $kind is neogeo (an arcade board variant), a2600 (a bank-switching scheme) or cartridge. Room: ~20 characters.
settings-cartridge-board-heading = { $kind ->
        [neogeo] Board
        [a2600] Cartridge scheme
        [a5200] Cartridge type
       *[cartridge] Cartridge board
    }
# Context: Game settings, Cartridge section: label of the menu that chooses which console a cartridge is for. Room: ~20 characters.
settings-cartridge-system = Cartridge system
# Context: Audio tab, heading over enhancement options such as Enhanced PSG. Room: ~20 characters.
settings-enhancements-heading = Enhancements
# Context: Audio tab, a game's Enhanced PSG check box: the global choice overrides it; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-global-override = { $state ->
        [on] Global override: On
       *[off] Global override: Off
    }
# Context: Audio tab, what the running game uses for Enhanced PSG; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-running = { $state ->
        [on] Running game: On
       *[off] Running game: Off
    }
# Context: Audio tab, global Enhanced PSG menu: each game keeps its own choice. Room: ~24 characters.
settings-enhanced-psg-choice-game = Use game setting
# Context: Audio tab, global Enhanced PSG menu: on for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-on = On for all games
# Context: Audio tab, global Enhanced PSG menu: off for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-off = Off for all games
# Context: Audio tab, help under Enhanced PSG. "Enhanced PSG" is a feature name. Room: two lines.
settings-enhanced-psg-help = Give two tone channels synth voices and a short echo. This sound is not hardware-accurate. Applies at the next game start.

## BIOS rows (UX-B3). Rows not listed here keep their English names.

# Context: BIOS settings, quiet line under the heading. Room: one line.
settings-bios-applies = Changes apply at the next start.
# Context: BIOS settings row and launch-failure text: the Mega Drive TMSS boot ROM file. Room: ~32 characters.
settings-bios-slot-tmss = Mega Drive TMSS boot ROM
# Context: BIOS settings row and launch-failure text: the 32X 68000 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-68000 = 32X 68000 BIOS
# Context: BIOS settings row and launch-failure text: the 32X master SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-master = 32X Master SH-2
# Context: BIOS settings row and launch-failure text: the 32X slave SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-slave = 32X Slave SH-2
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for USA consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-usa = Mega CD BIOS · USA
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for European consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-europe = Mega CD BIOS · Europe
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for Japanese consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-japan = Mega CD BIOS · Japan
# Context: BIOS settings row and launch-failure text: Virtua Racing's SVP internal ROM file. Room: ~32 characters.
settings-bios-slot-svp = SVP internal ROM

## Window, page list and footer. Migrated in UX-B2.

# Context: Settings window, game scope: button at the heading's right that opens the system's emulator-wide settings. $system is a system name (not translated). Room: ~32 characters.
settings-edit-system-defaults = Edit { $system } defaults…
# Context: Settings window, shown when there is nothing to configure. Room: one line.
settings-none = No settings available.
# Context: Settings window, help under "No settings available." The core is the emulation engine. Room: one line.
settings-none-help = Settings appear when the core provides options.
# Context: Settings page list (left rail, ~196 pt wide, may truncate) and page heading: the library page. Room: ~18 characters.
settings-page-library = Library
# Context: Settings page list and page heading: where TopEmu keeps its files. Room: ~18 characters.
settings-page-folders = Folders
# Context: Settings page list and page heading: keyboard shortcuts. Room: ~18 characters.
settings-page-hotkeys = Hotkeys
# Context: Settings page list and page heading: sound for every system. Room: ~18 characters.
settings-page-audio = Audio
# Context: Settings page list and page heading: picture for every system. Room: ~18 characters.
settings-page-video = Video
# Context: Settings page list: the RetroAchievements service's page. A service name: keep it unless the service uses another name in this language. Room: ~18 characters.
settings-page-achievements = RetroAchievements
# Context: Settings, per-system page: accessible name of the General, Controls, Video and Audio tab row. $system is a system name (not translated). Read by screen readers only.
settings-system-tabs = { $system } settings
# Context: Settings, a page or tab with no option to show. Room: one line.
settings-page-empty = No settings on this page.
# Context: Settings, game scope: the game has no setting of its own yet. Room: one line.
settings-game-uses-global = This game uses global settings.
# Context: Settings, General tab: heading over the console options (board, region, firmware). Room: ~20 characters.
settings-console-heading = Console
# Context: Settings, note above options that integrity mode locks (a mode for verified play, such as speedruns). Room: two lines.
settings-integrity-note = Integrity mode is on, so settings that change how the machine is emulated are locked.
# Context: Settings, under a locked option. Room: one line.
settings-locked = Locked by integrity mode.
# Context: Settings, accessible description of a locked option. Read by screen readers only.
settings-locked-why = Locked by integrity mode, which allows no change to how the machine is emulated.
# Context: Settings, under an option whose menu has no choice. Room: one line.
settings-no-choices = No choices are available.
# Context: Settings, under an option whose menu has a single choice. Room: one line.
settings-one-choice = Only one choice is available.
# Context: Settings, game scope: check box beside an option that follows the global setting. Room: ~12 characters.
settings-use-global = Use global
# Context: Settings, accessible name of "Use global"; $option is the option's (translated) name. Read by screen readers only.
settings-use-global-for = Use global for { $option }
# Context: Settings footer, label before the View picker (Player or Developer). Room: ~10 characters.
settings-view-label = View
# Context: Settings footer, View picker: the Player view, for playing games. Room: ~14 characters.
settings-view-player = Player
# Context: Settings footer, View picker: the Developer view, with debugging tools. Room: ~14 characters.
settings-view-developer = Developer
# Context: Settings footer, accessible description of the View picker. Read by screen readers only.
settings-view-help = Developer adds the debugger, frame stepping and the developer tools.

## Folders page.

# Context: Folders page, the top folder that holds TopEmu's files. Room: ~24 characters.
settings-folder-root = User folder
# Context: Folders page, the folder of configuration files. Room: ~24 characters.
settings-folder-config = Configuration
# Context: Folders page, the folder of battery saves. Room: ~24 characters.
settings-folder-saves = Saves
# Context: Folders page, the folder of save states. Room: ~24 characters.
settings-folder-states = States
# Context: Folders page, the folder of screenshots. Room: ~24 characters.
settings-folder-screenshots = Screenshots
# Context: Folders page, the folder of diagnostic logs. Room: ~24 characters.
settings-folder-logs = Logs
# Context: Folders page, the folder of performance captures. Room: ~24 characters.
settings-folder-performance = Performance
# Context: Folders page, the folder of BIOS files. BIOS is a hardware term. Room: ~24 characters.
settings-folder-bios = BIOS
# Context: Folders page, the folder of packs: replacement graphics and changes to a game. Room: ~24 characters.
settings-folder-packs = Packs
# Context: Folders page, the folder the file picker opens for games. Room: ~24 characters.
settings-folder-roms = Default ROM folder
# Context: Folders page, button under a folder's path: pick another folder. Room: ~18 characters.
settings-folder-choose = Choose folder…
# Context: Folders page, accessible name of "Choose folder…". $folder is the folder's name above. Read by screen readers only.
settings-folder-choose-for = Choose { $folder }
# Context: Folders page, button under a folder's path: go back to the default folder. Room: ~18 characters.
settings-folder-reset = Reset to default
# Context: Folders page, accessible name of "Reset to default". $folder is the folder's name above. Read by screen readers only.
settings-folder-reset-for = Reset { $folder } to default
# Context: Folders page, heading of the diagnostics section. Room: ~20 characters.
settings-diagnostics = Diagnostics
# Context: Folders page, Diagnostics: check box that keeps a log file of each game run. Room: ~28 characters.
settings-diagnostic-logs = Save diagnostic logs
# Context: Folders page, help under "Save diagnostic logs". ~ stands for the home folder. Room: two lines.
settings-diagnostic-logs-help = Saves one log per game run in the Logs folder. Paths in your home folder are shown as ~. Attach a log when reporting a problem.
# Context: Folders page, Diagnostics: check box that opens a second window, like a terminal, which lists what the program does. Room: ~28 characters.
settings-console-window = Open the console window
# Context: Folders page, help under "Open the console window". Room: two lines.
settings-console-window-help = A separate window lists everything { -product-name } does, and for how long, from the moment it opens. Use it to find what is slow or what failed.

## Hotkeys page.

# Context: Hotkeys page, heading of the rewind and fast-forward controls. Room: ~28 characters.
settings-playback-heading = Rewind and fast-forward
# Context: Hotkeys page, switch that keeps a rewind history. Room: ~20 characters.
settings-rewind-enable = Enable rewind
# Context: Hotkeys page, slider of the rewind history length in seconds. Room: ~16 characters.
settings-rewind-length = Rewind length
# Context: Hotkeys page, choice of the most memory that the rewind history may take. Also named inside the messages below. Room: ~16 characters.
settings-rewind-memory = Rewind memory
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of MiB. Room: ~8 characters.
settings-rewind-memory-mib = { $size } MiB
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of GiB. Room: ~8 characters.
settings-rewind-memory-gib = { $size } GiB
# Context: Hotkeys page, help under "Rewind memory". Room: two lines.
settings-rewind-memory-help = The most memory that rewind may use. Games with a lot of memory need more to keep the full length.
# Context: Hotkeys page, about the running game. $seconds is the history length, $used and $limit are memory sizes in MiB. Room: one line.
settings-rewind-full = Rewind keeps the last { $seconds ->
        [one] second
       *[other] { $seconds } seconds
    } of this game ({ $used } of { $limit } MiB).
# Context: Hotkeys page, warning about the running game: the memory holds $kept of the $seconds that were asked for. Room: two lines.
settings-rewind-short = Rewind keeps only the last { $kept } of { $seconds } seconds of this game. Raise { settings-rewind-memory } to keep more.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-short-largest = Rewind keeps only the last { $kept } of { $seconds } seconds of this game: the memory limit is reached.
# Context: Hotkeys page, about the running game, when its console starts without rewind. Room: two lines.
settings-rewind-off-by-default = Rewind is off for this console until you turn it on: it may slow the game down.
# Context: Hotkeys page, warning about the running game: the memory does not hold one second. Room: two lines.
settings-rewind-stopped-memory = Rewind stopped: this game needs more memory than { settings-rewind-memory } allows. Raise it to try again.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-stopped-memory-largest = Rewind stopped: this game needs more memory than rewind can use.
# Context: Hotkeys page, warning about the running game: keeping the history took too much time. Room: two lines.
settings-rewind-stopped-time = Rewind stopped: it was slowing this game down. Change a rewind setting to try again.
# Context: Hotkeys page, under the rewind slider while integrity mode is on. Room: one line.
settings-rewind-locked = Rewind is locked by integrity mode.
# Context: Hotkeys page, menu of the fast-forward speed cap. Room: ~20 characters.
settings-fast-forward-speed = Fast-forward speed
# Context: Hotkeys page, fast-forward speed choice with no cap. Room: ~12 characters.
settings-fast-forward-unlimited = Unlimited
# Context: Hotkeys page, help above the shortcut rows. Room: two lines.
settings-hotkeys-help = Hotkeys act on the running game and are the same for every game. Choose a row, then press the new shortcut.
# Context: Hotkeys page, the action name used in the notes below when a row has none. Room: ~16 characters.
settings-hotkey-fallback = The hotkey
# Context: Hotkeys page, note after Escape during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-cancelled = Cancelled. { $action } is unchanged.
# Context: Hotkeys page, note when Tab is pressed during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-tab-refused = Tab moves between controls, so it cannot be a hotkey. { $action } is unchanged.

## Audio page: master volume.

# Context: Audio page, heading of the volume for every system. Room: ~20 characters.
settings-master-volume = Master volume
# Context: Audio page, accessible name of the master volume slider. Room: ~12 characters.
settings-master-volume-slider = Volume
# Context: Audio page, switch that silences every game. Room: ~10 characters.
settings-master-mute = Mute
# Context: Audio page, help under the master volume. Room: two lines.
settings-master-volume-help = 100% uses the default level for each system. Loud peaks are softened to reduce distortion.
# Context: Controls page, label of the solar sensor slider of a game. Room: ~20 characters.
settings-solar-light-slider = Sunlight
# Context: Controls page, help under the solar sensor slider. Room: two lines.
settings-solar-light-help = Light reaching the solar sensor of the running game, from dark to full sun.

## Controls tab: help, reset and the How to use card's notes.

# Context: Controls tab, game scope: help above the rows. Room: two lines.
settings-controls-help-game = This game uses the global controls except where a row says otherwise. Choose a row, then press the key or controller button for it.
# Context: Controls tab: help above the rows. Room: two lines.
settings-controls-help = Choose a row, then press the key or controller button for it. Changes apply at once.
# Context: Controls tab, game scope: button that drops the game's own controls. Room: ~28 characters.
settings-controls-reset-game = Reset this game to global
# Context: How to use card for the Sega Mouse. Ctrl+Shift+M is a shortcut. Room: two lines.
settings-howto-sega-mouse = Ctrl+Shift+M captures or releases the mouse. Use the left and right buttons to play.
# Context: How to use card for the Mega Mouse. Ctrl+Shift+M is a shortcut; Start is a pad button. Room: two lines.
settings-howto-mega-mouse = Ctrl+Shift+M captures or releases the mouse. Use the left, right and middle buttons; Enter presses Start when no pad uses that key.
# Context: How to use card for keyboards. "Keyboard → Type in the game" is a menu path; Ctrl+Alt+Esc a shortcut. Room: two lines.
settings-howto-keyboard = Keyboard → Type in the game sends bound keys to the game. Ctrl+Alt+Esc releases it. Unbound app shortcuts stay live.
# Context: How to use card for light guns. Room: one line.
settings-howto-gun-aim = Aim with the mouse.
# Context: How to use card for the Menacer light gun. A, B, C and Start are gun buttons. Room: two lines.
settings-howto-menacer = Left click = trigger/A; right click = A; middle click = B; Enter = Start; C = C.
# Context: How to use card for the Justifier light gun. Start is a gun button. Room: one line.
settings-howto-justifier = Left click = trigger; Enter or right click = Start.
# Context: How to use card, the reload shortcut when no key is bound to it. Room: ~10 characters.
settings-howto-unbound = Unbound
# Context: How to use card for the Justifier. $key is the reload shortcut or "Unbound"; "Justifier reload" is a Hotkeys row. Room: two lines.
settings-howto-justifier-reload = Reload: { $key } (trigger + offscreen). Rebind Justifier reload in Hotkeys.
# Context: How to use card for light guns. Start and C are gun buttons; Menacer is a product name. Room: one line.
settings-howto-gun-fixed = Mouse buttons are fixed. Keyboard Start and Menacer C yield to hotkeys.
# Context: How to use card for two Justifiers. Room: two lines.
settings-howto-justifiers = The mouse drives gun 1. Gun 2 stays offscreen until a second input is supported.
# Context: How to use card for the Light Phaser. Room: one line.
settings-howto-phaser = Aim with the mouse or touch. Click or tap to pull the trigger.
# Context: How to use card for the Sports Pad. Room: one line.
settings-howto-sports-pad = Move the mouse over the game. Use the left and right buttons to play.
# Context: How to use card for the paddle controller. Room: one line.
settings-howto-paddle = Move across the picture to turn the paddle. Click or tap to fire.

## A game's Cartridge section.

# Context: Game settings, heading of the Cartridge section. Room: ~20 characters.
settings-cartridge-heading = Cartridge
# Context: Cartridge section, Neo Geo games: help above the board menu. MVS MV-1 and AES are hardware names. Room: two lines.
settings-cartridge-help-neogeo = Auto uses the MVS MV-1 world BIOS (or AES for AES-only sets). Unavailable board variants explain why they cannot boot yet.
# Context: Cartridge section, Atari 2600 games: help above the bank-switching scheme menu. Room: two lines.
settings-cartridge-help-a2600 = Auto reads the scheme from the cartridge catalogue, then the file name and the image itself. Choose a scheme when the game does not start or its picture breaks.
# Context: Cartridge section: the board menu choice that detects the board. Room: ~36 characters.
settings-cartridge-auto = Auto
# Context: Cartridge section, Atari 7800 games: help above the board and sound chip menus. POKEY is a chip name. Room: two lines.
settings-cartridge-help-a7800 = Auto reads the board from the file's header or the cartridge database. Choose a board when neither describes it. Sound chip says which POKEY the cartridge carries.
# Context: Cartridge section, Master System family games: help above the board menu. Room: one line.
settings-cartridge-help-sms = Choose a cartridge board if you know which one the game uses.
# Context: Cartridge section: help above the board menu. Room: two lines.
settings-cartridge-help = Auto reads the board from the cartridge's header. Choose a board when the header does not describe it: the game is refused, or its saves are not kept.
# Context: Cartridge section, MD+ music packs. $device is a flash cartridge's product name (not translated). Room: ~40 characters.
settings-mdplus-title = MD+ music ({ $device })
# Context: Cartridge section, MD+ music: button that picks a music pack. Room: ~18 characters.
settings-mdplus-choose = Choose pack…
# Context: Cartridge section, MD+ music: button that turns MD+ music off. Room: ~22 characters.
settings-mdplus-off = Turn off MD+ music
# Context: Cartridge section, MD+ music: ask again at the next start. Room: ~18 characters.
settings-mdplus-ask = Ask next time
# Context: Cartridge section, MD+ music: label before the MegaSD firmware versions. MegaSD is a product name. Room: ~20 characters.
settings-mdplus-firmware = MegaSD firmware
# Context: Cartridge section, accessible name of one firmware version button. $version is such as 1.04. Read by screen readers only.
settings-mdplus-firmware-version = MegaSD firmware { $version }
# Context: Cartridge section, XBAND: the modem cartridge's name. $modem is data. Room: one line.
settings-xband-modem = Modem: { $modem }
# Context: Cartridge section, XBAND: the game in the modem's pass-through slot. $game is a game title. Room: one line.
settings-xband-inserted = Inserted game: { $game }
# Context: Cartridge section, XBAND: button that picks another game for the modem. Room: ~18 characters.
settings-xband-change-game = Change game…
# Context: Cartridge section, 32X CD games: button that goes back to the plain cartridge slot. Room: ~32 characters.
settings-cartridge-standard-slot = Use standard cartridge slot
# Context: Cartridge section, 32X CD games: button that uses a Mega EverDrive PRO. A product name. Room: ~32 characters.
settings-cartridge-everdrive-pro = Use Mega EverDrive PRO
# Context: Cartridge section, the paged RAM cartridge's name. 16MB-PCB-CD32X is a board name. Room: ~32 characters.
settings-pcb-title = 16MB-PCB-CD32X (emulator-only)
# Context: Cartridge section, help under the paged RAM cartridge. Room: one line.
settings-pcb-help = Non-bootable 16 MiB RAM cartridge for homebrew boot stacks.
# Context: Cartridge section, paged RAM cartridge menu: none inserted. Room: ~16 characters.
settings-pcb-none = No cartridge
# Context: Cartridge section, paged RAM cartridge menu: one of nine battery files. $number is 1 to 9. Room: ~12 characters.
settings-pcb-battery = Battery { $number }
# Context: Cartridge section, check box that keeps the battery file read-only. Room: ~16 characters.
settings-pcb-write-protect = Write protect
# Context: Cartridge section, the chosen battery file exists. Room: ~20 characters.
settings-pcb-ready = Battery ready
# Context: Cartridge section, the chosen battery file does not exist yet. Room: ~24 characters.
settings-pcb-empty = Empty — starts erased
# Context: Cartridge section, menu that erases the battery file. Room: ~20 characters.
settings-pcb-clear = Clear battery file…
# Context: Cartridge section, warning inside "Clear battery file…". $number is 1 to 9. Room: one line.
settings-pcb-clear-shared = Battery { $number } is shared by every game using it.
# Context: Cartridge section, confirm button inside "Clear battery file…". $number is 1 to 9. Room: ~28 characters.
settings-pcb-clear-confirm = Erase all data in Battery { $number }
# Context: Cartridge section, button that creates the battery file. Room: ~20 characters.
settings-pcb-create = Create battery file
# Context: Cartridge section, note at its bottom. Room: one line.
settings-pcb-applies = Cartridge and write protection apply at next start.
# Context: Cartridge section, accessible name of the board menu itself (its visible label is the heading beside it). Read by screen readers only.
settings-cartridge-board = Cartridge board

## RetroAchievements page. RetroAchievements, Hardcore, Softcore and Rich Presence are the service's names.

# Context: RetroAchievements page, intro under the heading. Room: one line.
settings-ra-intro = Track achievements, leaderboards, and Rich Presence across supported games.
# Context: RetroAchievements page, main switch. Room: ~28 characters.
settings-ra-enable = Enable RetroAchievements
# Context: RetroAchievements page, heading of the sign-in card. Room: ~16 characters.
settings-ra-sign-in-heading = Sign in
# Context: RetroAchievements sign-in card, label of the user name field. Room: ~16 characters.
settings-ra-username = Username
# Context: RetroAchievements sign-in card, placeholder in the empty user name field. Room: ~28 characters.
settings-ra-username-hint = RetroAchievements username
# Context: RetroAchievements sign-in card, label of the password field. Room: ~16 characters.
settings-ra-password = Password
# Context: RetroAchievements sign-in card, placeholder in the empty password field. Room: ~28 characters.
settings-ra-password-hint = Password (never stored)
# Context: RetroAchievements sign-in card, primary button. Room: ~14 characters.
settings-ra-sign-in = Sign in
# Context: RetroAchievements sign-in card, the button while signing in. Room: ~14 characters.
settings-ra-connecting = Connecting…
# Context: RetroAchievements sign-in card, help under the button. Room: one line.
settings-ra-password-help = Your password is cleared immediately when you sign in and is never saved.
# Context: RetroAchievements page, chip beside the user name once signed in. Room: ~12 characters.
settings-ra-signed-in = Signed in
# Context: RetroAchievements page, the Hardcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-hardcore-points = Hardcore: { $points } pts
# Context: RetroAchievements page, the Softcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-softcore-points = Softcore: { $points } pts
# Context: RetroAchievements page, button that signs out. Room: ~14 characters.
settings-ra-sign-out = Sign out
# Context: RetroAchievements page, heading of the mode switches. Room: ~16 characters.
settings-ra-mode = Mode
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-hardcore = Hardcore mode
# Context: RetroAchievements page, help under "Hardcore mode". Room: one line.
settings-ra-hardcore-help = Disables savestate loading, rewind, cheats, and debugger features.
# Context: RetroAchievements page, warning while a game runs and Hardcore is off. Room: two lines.
settings-ra-hardcore-running = Enabling Hardcore mode while a game is running requires a cold reboot/reset.
# Context: RetroAchievements page, note while a game runs and Hardcore is on. Room: two lines.
settings-ra-hardcore-reenable = Re-enabling Hardcore mode after turning it off mid-game requires a cold reboot/reset.
# Context: RetroAchievements page, switch. Room: ~28 characters.
settings-ra-unofficial = Unofficial achievements
# Context: RetroAchievements page, help under "Unofficial achievements". Room: one line.
settings-ra-unofficial-help = Include unofficial sets for testing and development.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-encore = Encore mode
# Context: RetroAchievements page, help under "Encore mode". Room: one line.
settings-ra-encore-help = Allow previously unlocked achievements to trigger again locally.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-spectator = Spectator mode
# Context: RetroAchievements page, help under "Spectator mode". Room: one line.
settings-ra-spectator-help = Evaluate achievements without submitting unlocks or scores.
# Context: RetroAchievements page, heading of the on-screen overlay switches. HUD is the heads-up display. Room: ~20 characters.
settings-ra-hud = HUD overlays
# Context: RetroAchievements page, help under "HUD overlays". Room: one line.
settings-ra-hud-help = Overlays are automatically hidden while the interface is hidden for capture.
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-notifications = Unlock notifications
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-challenge-indicators = Challenge indicators
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-progress-indicators = Progress indicators
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-leaderboard-trackers = Leaderboard trackers
# Context: RetroAchievements page, overlay switch: shows what the player is doing on their profile. The service's name. Room: ~28 characters.
settings-ra-rich-presence = Rich Presence

## BIOS folder and rows (UX-B2).

# Context: Folders page and per-system General tab: heading of the BIOS section. BIOS is a hardware term. Room: ~16 characters.
settings-bios-heading = BIOS
# Context: BIOS section, button that picks the BIOS folder. Room: ~14 characters.
settings-bios-browse = Browse…
# Context: BIOS section, accessible name of "Browse…". Read by screen readers only.
settings-bios-browse-name = Choose BIOS folder
# Context: BIOS section, accessible name of "Reset to default". Read by screen readers only.
settings-bios-reset-name = Reset BIOS folder to default
# Context: BIOS section, button that looks for BIOS files again. Room: ~12 characters.
settings-bios-rescan = Rescan
# Context: BIOS section, accessible name of "Rescan". Read by screen readers only.
settings-bios-rescan-name = Rescan BIOS files
# Context: BIOS section, shown while the files of the BIOS folder are looked up, before their number is known. Room: one line.
settings-bios-checking = Checking the BIOS files…
# Context: BIOS section, shown while the files of the BIOS folder are read. $done of $total files are read. Room: one line.
settings-bios-checking-count = Checking the BIOS files: { $done } of { $total }
# Context: BIOS section, while the files are read. $count files are in a cloud folder (such as iCloud Drive) and not on this computer, so they must be downloaded. $names lists up to three of them. Room: two lines.
settings-bios-cloud =
    { $count ->
        [one] { $count } file is only in the cloud and is read last: { $names }
       *[other] { $count } files are only in the cloud and are read last: { $names }
    }
# Context: BIOS row, in place of the status of a chosen file that is in a cloud folder and not on this computer yet. $file is its name. Room: ~60 characters.
settings-bios-row-cloud = { $file } · Only in the cloud. It is read last.
# Context: BIOS row, in place of the status until the files of the folder are read. Room: ~30 characters.
settings-bios-row-checking = Checking…
# Context: BIOS row, in place of the status when the check stopped before the file was read. Room: ~30 characters.
settings-bios-row-unchecked = Not checked
# Context: BIOS section, in place of the progress when the check of the BIOS files stopped. "Rescan" is settings-bios-rescan. Room: two lines.
settings-bios-check-failed = The check of the BIOS files did not finish. Choose “{ settings-bios-rescan }” to try again.
# Context: BIOS row button: take the file from the BIOS folder again. Room: ~14 characters; two buttons share 180 pt.
settings-bios-use-folder = Use folder
# Context: BIOS row, accessible name of "Use folder". $slot is the row's name, such as Mega Drive TMSS boot ROM. Read by screen readers only.
settings-bios-use-folder-for = Use BIOS folder for { $slot }
# Context: BIOS row button: pick the file by hand. Room: ~14 characters; two buttons share 180 pt.
settings-bios-choose-file = Choose file…
# Context: BIOS row, accessible name of "Choose file…". $slot is the row's name. Read by screen readers only.
settings-bios-choose-file-for = Choose file for { $slot }
# Context: BIOS row, menu of files that match the slot's size. Room: ~24 characters.
settings-bios-candidate = Choose candidate…
# Context: BIOS row, accessible name of the candidate menu. $slot is the row's name. Read by screen readers only.
settings-bios-candidate-for = Choose BIOS candidate for { $slot }
# Context: TMSS BIOS row button: boot with the emulator's own open boot ROM. Room: ~16 characters.
settings-bios-builtin = Use built-in
# Context: Accessible name of "Use built-in". Read by screen readers only.
settings-bios-builtin-name = Use built-in open boot ROM
# Context: BIOS row button: start the game without a BIOS. Room: ~18 characters.
settings-bios-direct = Use direct boot
# Context: Accessible name of "Use direct boot". $slot is the row's name. Read by screen readers only.
settings-bios-direct-for = Use direct boot for { $slot }

## Library page: folders, game database and pictures (UX-B2).

# Context: Library page, help under the heading. Room: one line.
settings-library-help = The library lists the cartridges in these folders and in their subfolders.
# Context: Library page, when no library folder is set. Room: one line.
settings-library-no-folders = No folders yet.
# Context: Library page, button beside a folder that removes it from the library (files stay). Room: ~10 characters; the button is 80 pt wide.
settings-library-remove = Remove
# Context: Library page, accessible name of "Remove". $path is the folder's path. Read by screen readers only.
settings-library-remove-for = Remove { $path }
# Context: Library page, button that opens the folder picker. Room: ~16 characters.
settings-library-add-folder = Add folder…
# Context: Library page, button that scans the folders again. Room: ~12 characters.
settings-library-rescan = Rescan
# Context: Library page, the Rescan button while a scan runs. Room: ~12 characters.
settings-library-scanning = Scanning…
# Context: Library page, accessible name of the Rescan button while a scan runs. Read by screen readers only.
settings-library-rescan-scanning = Rescan, scanning now
# Context: Library page, check box: look games up in the online games repository. Room: ~28 characters.
settings-library-online-database = Online game database
# Context: Library page, check box: show the name from the game database for the console's region instead of the file name. Room: ~28 characters.
settings-library-database-names = Use database names
# Context: Library page, tooltip of Use database names.
settings-library-database-names-help = Shows the name a game had in the region of the console you chose. Off: the name of the file.
# Context: Library page, label of the field where a folder path can be typed. Room: ~28 characters.
settings-library-typed = Or type a folder's path
# Context: Library page, placeholder of the path field: an example path. Room: ~20 characters.
settings-library-typed-hint = /path/to/games
# Context: Library page, button that adds the typed path. Room: ~8 characters.
settings-library-typed-add = Add
# Context: Library page, accessible name of "Add". Read by screen readers only.
settings-library-typed-add-name = Add typed folder
# Context: Library page, check box: download box art and screenshots for the library. Room: ~36 characters.
settings-library-download-pictures = Download covers and screenshots
# Context: Library page, label of the picture cache size menu. Room: ~24 characters.
settings-library-cache-limit = Picture cache limit
# Context: Library page, button that empties the picture cache. Room: ~10 characters.
settings-library-cache-clear = Clear
# Context: Library page, accessible name of "Clear". Read by screen readers only.
settings-library-cache-clear-name = Clear picture cache
# Context: Library page, picture cache use. $size is such as 12.50 MiB. Room: one line.
settings-library-cache-used = { $size } stored
# Context: Library page, picture cache use when the cache is full. $size is such as 512.00 MiB. Room: one line.
settings-library-cache-full = Cache full · { $size } stored

## Controls tab: binding rows, captures and the Hotkeys rows (UX-B2).

# Context: Controls tab, column title painted over the binding rows: the pad button. Room: ~10 characters; the column is 60 to 100 pt wide.
controls-column-button = Button
# Context: Controls tab, column title over the keys. Room: ~14 characters.
controls-column-keyboard = Keyboard
# Context: Controls tab, column title over the controller buttons. Room: ~14 characters.
controls-column-controller = Controller
# Context: Controls tab, game scope: column title over where a row comes from (Global or the game). Room: ~10 characters; the column is 110 pt wide.
controls-column-from = From
# Context: Controls tab, a binding row's accessible name. $action is the pad button (host data), $port the port's name in lower case, such as "port 1". Read by screen readers only.
controls-row-name = { $action } on { $port }
# Context: Controls tab, accessible name of a cap on a device's clickable key panel. $key is the key legend, $port the port's name in lower case. Read by screen readers only.
controls-key-cap = Key { $key } on { $port }
# Context: Checkbox on the Controls page for a declared keyboard (ADR-0067 H11). Room: ~32 characters.
controls-type-on-start = Type when the game starts
# Context: Label for the keyboard layout selector on the Controls page (ADR-0067 H12–H13). Room: ~20 characters.
controls-key-layout = Keyboard layout
# Context: Choice in the keyboard layout selector: physical key position (ADR-0067 H12). Room: ~18 characters.
controls-key-layout-position = By position
# Context: Choice in the keyboard layout selector: character produced by host layout (ADR-0067 H13). Room: ~18 characters.
controls-key-layout-character = By character
# Context: Controls tab, binding row name for holding a button to open the in-play key picker (ADR-0067 §5.3). Room: ~16 characters.
controls-key-picker = Key picker
# Context: Controls tab and Hotkeys page: no key or button is bound. Room: ~10 characters.
controls-binding-none = None
# Context: Controls tab, a binding row's accessible description. $keyboard and $controller are bindings or "None". Read by screen readers only.
controls-row-description = Keyboard: { $keyboard }. Controller: { $controller }.
# Context: Controls tab, added to the description of a button only the 6-button pad has. Read by screen readers only.
controls-row-six-button = The 6-button pad only.
# Context: Controls tab, game scope: added to the description of a row the game overrides. $global is the global binding. Read by screen readers only.
controls-row-game-own = This game's own. Global: { $global }.
# Context: Controls tab, game scope: added to the description of a row that follows the global settings. Read by screen readers only.
controls-row-from-global = From the global settings.
# Context: Controls tab, painted across a row while it waits for its control. Room: ~40 characters, truncated.
controls-row-waiting = Press a key or a controller button…
# Context: Controls tab, game scope: source column of a row that follows the global settings. Room: ~10 characters.
controls-source-global = Global
# Context: Controls tab, game scope: accessible description of "Use global". $value is the global binding. Read by screen readers only.
controls-global-value = Global: { $value }.
# Context: Controls tab, note while a row waits for its control. Room: one line.
controls-capture-prompt = Press a key or a controller button. Escape cancels, Delete clears.
# Context: Controls tab, note while the SC-3000 keyboard's Reset row waits. SC Reset is a key's name. Room: one line.
controls-capture-prompt-sc3000 = Press a key or controller button. Delete binds SC Reset, Backspace clears, Escape cancels.
# Context: Controls tab, after the capture prompt: which row waits. $action is the pad button, $port the port's name in lower case. Room: one line.
controls-capture-binding = Binding { $action } on { $port }.
# Context: Controls tab, note while a row that also takes a stick or a trigger waits. Room: one line.
controls-capture-prompt-analog = Press a key or a controller button, or move a stick or a trigger. Escape cancels, Delete clears.
# Context: Controls tab, painted across a row that also takes a stick or a trigger while it waits. Room: ~48 characters, truncated.
controls-row-waiting-analog = Press a key or a button, or move a stick…
# Context: Controls tab, name of a row for one direction of a stick, a knob or a pedal. $control is its name, $way the direction. Room: ~24 characters.
controls-way-row = { $control }: { $way }
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-left = left
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-right = right
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-up = up
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-down = down
# Context: Controls tab, a lever or slider moved towards its low end, after its name. Room: ~10 characters.
controls-way-lower = lower
# Context: Controls tab, a lever or slider moved towards its high end, after its name. Room: ~10 characters.
controls-way-higher = higher
# Context: Controls tab, a knob or wheel turned to the right, after its name. Room: ~16 characters.
controls-way-clockwise = clockwise
# Context: Controls tab, a knob or wheel turned to the left, after its name. Room: ~18 characters.
controls-way-counterclockwise = counterclockwise
# Context: Controls tab, a controller's left stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-left-stick = Controller { $number } left stick: { $way }
# Context: Controls tab, a controller's right stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-right-stick = Controller { $number } right stick: { $way }
# Context: Controls tab, a controller's left analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-left-trigger = Controller { $number } left trigger
# Context: Controls tab, a controller's right analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-right-trigger = Controller { $number } right trigger
# Context: Controls tab, the mouse moved in one direction. $way is the direction. Room: ~20 characters.
controls-source-mouse = Mouse: { $way }
# Context: Controls tab, what drives a control: how bright the game's picture is where the mouse pointer aims. Room: ~28 characters.
controls-source-pointer-light = Light under the pointer
# Context: Controls tab, what drives a control: a click with the main mouse button on the game. Room: ~28 characters.
controls-source-pointer-press = Main mouse button
# Context: Controls tab, warning under a row: its key is a hotkey too. $control is the key, $hotkey the action. Room: one line.
controls-also-hotkey = { $control } is also the { $hotkey } hotkey.
# Context: Controls tab, warning under a row: its key or button is on another row too. $control is the key or button, $row the other row. Room: one line.
controls-also-row = { $control } is also on { $row }.
# Context: Controls tab, note when the waiting row is no longer on the page. Room: one line.
controls-row-gone = Nothing changed.
# Context: Controls tab, note after Escape while a row waited. $row is the row's name. Room: one line.
controls-row-cancelled = Cancelled. { $row } is unchanged.
# Context: Controls tab, note after Tab while a row waited. $row is the row's name. Room: one line.
controls-row-tab = Tab moves between controls, so it cannot be bound. { $row } is unchanged.
# Context: Controls tab, note after Delete cleared a row. $row is the row's name. Room: one line.
controls-row-unbound = { $row } is now unbound.
# Context: Controls tab, note after a row got its control. $control is the key, button or stick, $row the row's name. Room: one line.
controls-row-bound = { $control } is now on { $row }.
# Context: Controls tab, button on the row of a stick, trigger or knob: opens its sensitivity, dead zone and direction. Room: ~10 characters.
controls-adjust = Adjust
# Context: Controls tab, accessible name of "Adjust". $row is the row's name. Read by screen readers only.
controls-adjust-for = Adjust { $row }
# Context: Controls tab, slider in percent: how strongly a controller vibrates for the device in the port. Room: ~20 characters.
controls-vibration = Vibration
# Context: Controls tab, slider in percent: how strongly a controller vibrates for a unit plugged into the device. $unit is the unit's name. Room: ~32 characters.
controls-vibration-unit = Vibration, { $unit }
# Context: Controls tab, button beside the vibration slider: the player's controller vibrates for a moment. Room: ~12 characters.
controls-vibration-test = Test
# Context: Controls tab, accessible name of "Test". $row is the name of the slider and its port. Read by screen readers only.
controls-vibration-test-for = Test { $row }
# Context: Controls tab, button that restores a port's default bindings. Room: ~20 characters.
controls-reset = Reset to defaults
# Context: Controls tab, accessible name of "Reset to defaults". $port is the port's name. Read by screen readers only.
controls-reset-for = Reset { $port } to defaults
# Context: Controls tab, note after "Reset to defaults". $port is the port's name. Room: one line.
controls-reset-done = { $port } uses its default bindings.
# Context: Hotkeys page, the rewind button's row: name and accessible name. Room: ~24 characters.
controls-rewind-controller = Rewind (controller)
# Context: Hotkeys page, the rewind button's row while it waits. Room: ~28 characters.
controls-rewind-waiting = Press a controller button…
# Context: Hotkeys page, accessible description of the rewind button's row. $binding is the button or "None". Read by screen readers only.
controls-binding-is = Binding is { $binding }.
# Context: Hotkeys page, note while the rewind button's row waits. Room: one line.
controls-rewind-prompt = Press a controller button. Escape cancels, Delete clears.
# Context: Hotkeys page, a shortcut row while it waits. Room: ~24 characters.
controls-hotkey-waiting = Press the new shortcut…
# Context: Hotkeys page, a shortcut row's accessible description. $key is the shortcut. Read by screen readers only.
controls-hotkey-description = Shortcut: { $key }.
# Context: Hotkeys page, a shortcut row's accessible description when it has no shortcut. Read by screen readers only.
controls-hotkey-description-none = Shortcut: none.
# Context: Hotkeys page, note while a shortcut row waits. $action is the hotkey's name. Room: one line.
controls-hotkey-prompt = Press the new shortcut for { $action }. Escape cancels, Delete clears.

## Game Boy / Game Boy Color boot ROM roles (Settings → BIOS).

# Context: BIOS settings button on a Game Boy boot ROM row to switch back to the open boot ROM. Room: ~24 characters.
settings-bios-open-gb = Use open boot ROM
# Context: Accessible name of "Use open boot ROM"; $slot is the BIOS row's name. Read by screen readers only.
settings-bios-open-gb-for = Use open boot ROM for { $slot }
# Context: BIOS settings row and launch-failure text: early DMG-CPU 0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg0 = Game Boy (DMG-0) boot ROM
# Context: BIOS settings row and launch-failure text: mainline DMG boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg = Game Boy (DMG) boot ROM
# Context: BIOS settings row and launch-failure text: Game Boy Pocket boot ROM. Room: ~32 characters.
settings-bios-slot-gb-mgb = Game Boy Pocket (MGB) boot ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb = Super Game Boy (SGB) boot ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb2 = Super Game Boy 2 (SGB2) boot ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb-bios = Super Game Boy (SGB) SNES program BIOS
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb2-bios = Super Game Boy 2 (SGB2) SNES program BIOS
# Context: BIOS settings row and launch-failure text: early CGB-0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb0 = Game Boy Color (CGB-0) boot ROM
# Context: BIOS settings row and launch-failure text: mainline Game Boy Color boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb = Game Boy Color (CGB) boot ROM
# Context: BIOS settings row and launch-failure text: Game Boy Advance compatibility boot ROM. Room: ~32 characters.
settings-bios-slot-gb-agb = Game Boy Advance (AGB) boot ROM

## Audio buffer target (M-NGCD / #1018).

# Context: Audio settings page, caption of the ring buffer target selector. Room: ~20 characters.
settings-audio-buffer-target = Buffer target
# Context: Audio settings page, default ring buffer target choice; $ms is a number of milliseconds. Room: ~22 characters.
settings-audio-buffer-target-default = { $ms } ms (default)
# Context: Audio settings page, status line showing the active target; $ms is a number of milliseconds. Room: ~28 characters.
settings-audio-buffer-target-active = Active target: { $ms } ms
# Context: Audio settings page, warning when the audio device buffer forces a larger target. Room: one line.
settings-audio-buffer-target-fallback-device = The audio device needs a larger buffer.
# Context: Audio settings page, warning after repeated underruns raise the active target. Room: one line.
settings-audio-buffer-target-fallback-underruns = The target increased after repeated underruns.
# Context: Audio settings page, help text under the buffer target selector. Room: two lines.
settings-audio-buffer-target-help = Lower ring buffer targets reduce queued audio latency. Your operating system and audio device add their own buffering. The active target rises automatically if the device needs more frames or playback repeatedly runs short.

## Neo Geo CD Universe BIOS card preparation (#272).

# Context: Neo Geo CD settings page, button label for the opt-in card setup action. Room: ~44 characters.
settings-ngcd-prepare-card = Prepare card for Universe BIOS on CDZ
# Context: Neo Geo CD settings page, help text while card preparation is running. Room: one line.
settings-ngcd-prepare-card-busy = Preparing memory card…
# Context: Neo Geo CD settings page, help text when disabled because a Neo Geo CD game is running. Room: one line.
settings-ngcd-prepare-card-blocked = Close the running Neo Geo CD game before preparing this card.
# Context: Neo Geo CD settings page, help text under the opt-in card setup button. Room: two lines.
settings-ngcd-prepare-card-help = Starts Universe BIOS in the background to select CDZ and save the blank card. Existing card data is never overwritten.

## Atari Lynx boot ROM (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 512-byte stock Atari Lynx boot ROM. Room: ~28 characters.
settings-bios-slot-lynx-boot = Atari Lynx boot ROM
# Context: BIOS page: name of the Atari 7800 NTSC BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-ntsc-bios = Atari 7800 NTSC BIOS
# Context: BIOS page: name of the Atari 7800 PAL BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-pal-bios = Atari 7800 PAL BIOS
# Context: BIOS page: name of the ROM slot of the Atari 7800 High Score Cartridge, a product name. Room: ~40 characters.
settings-bios-slot-a7800-hsc-rom = Atari 7800 High Score Cartridge ROM

## Famicom Disk System BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 8,192-byte Famicom Disk System BIOS ROM. Room: ~28 characters.
settings-bios-slot-fds-bios = Famicom Disk System BIOS

## Libretro cores page and hosted core options (E3.8-2).

# Context: Settings page list and page heading: external libretro cores. Room: ~18 characters.
settings-page-libretro = Libretro cores
# Context: Libretro cores page, intro under the heading. Room: one line.
settings-libretro-intro = Manage external libretro cores, core folders, and file extension associations.
# Context: Libretro cores page, heading of the core folders section. Room: ~20 characters.
settings-libretro-folders-heading = Core folders
# Context: Libretro cores page, quiet note showing the built-in default core folder; $path is a filesystem path. Room: one line.
settings-libretro-default-dir = Default folder: { $path }
# Context: Libretro cores page, shown when no extra core folders have been added. Room: one line.
settings-libretro-no-folders = No extra core folders added.
# Context: Libretro cores page, button beside a core folder that removes it from the search list. Room: ~10 characters.
settings-libretro-remove-folder = Remove
# Context: Libretro cores page, accessible name of Remove beside a core folder; $path is the folder path. Read by screen readers only.
settings-libretro-remove-folder-for = Remove { $path }
# Context: Libretro cores page, button that opens the folder picker to add a cores folder. Room: ~16 characters.
settings-libretro-add-folder = Add folder…
# Context: Libretro cores page, button that rescans core folders for libretro cores. Room: ~12 characters.
settings-libretro-rescan = Rescan
# Context: Libretro cores page, Rescan button label and live status note while a scan runs. Room: ~12 characters.
settings-libretro-scanning = Scanning…
# Context: Libretro cores page, accessible name of Rescan while scanning. Read by screen readers only.
settings-libretro-rescan-scanning = Rescan, scanning now
# Context: Libretro cores page, heading of the discovered cores list. Room: ~20 characters.
settings-libretro-cores-heading = Installed cores
# Context: Libretro cores page, empty state when no cores were found. Room: two lines.
settings-libretro-no-cores = No libretro cores found. Add a core folder or place cores in the default folder, then choose Rescan.
# Context: Libretro cores page, small chip on a core card when a matching .info file was loaded. Room: ~8 characters.
settings-libretro-info-badge = Info
# Context: Libretro cores page, small warning chip on a core card when no .info file was found. Room: ~12 characters.
settings-libretro-no-info-badge = No .info
# Context: Libretro cores page, line listing supported ROM file extensions; $extensions is a comma-separated list like ".nes, .unf". Room: one line.
settings-libretro-extensions = Extensions: { $extensions }
# Context: Libretro cores page, line summarizing required firmware for a core; $summary is host-provided text. Room: one line.
settings-libretro-firmware = Firmware: { $summary }
# Context: Libretro cores page, button that starts a core without a ROM (when the core supports contentless launch). Room: ~10 characters.
settings-libretro-launch = Launch
# Context: Libretro cores page, accessible name of Launch; $core is the core's display name. Read by screen readers only.
settings-libretro-launch-for = Launch { $core } without a game
# Context: Libretro cores page, button that picks a ROM file to open with this core. Room: ~14 characters.
settings-libretro-open-rom = Open ROM…
# Context: Libretro cores page, accessible name of Open ROM…; $core is the core's display name. Read by screen readers only.
settings-libretro-open-rom-for = Open ROM with { $core }
# Context: Libretro cores page, heading of the file extension associations table. Room: ~28 characters.
settings-libretro-assoc-heading = Extension associations
# Context: Libretro cores page, help line under Extension associations. Room: one line.
settings-libretro-assoc-help = Choose the default libretro core for each file extension, or leave it on Auto / Ask.
# Context: Libretro cores page, empty state when no extension associations exist. Room: one line.
settings-libretro-no-assoc = No extension associations configured.
# Context: Libretro cores page, dropdown choice meaning no fixed core is pinned for an extension. Room: ~14 characters.
settings-libretro-assoc-auto = Auto / Ask
# Context: Libretro cores page, accessible name of an extension's core dropdown; $extension is such as ".nes". Read by screen readers only.
settings-libretro-assoc-for = Default libretro core for { $extension } files
# Context: Game settings window for a hosted libretro core: page heading. Room: ~20 characters.
settings-libretro-options-heading = Core options
# Context: Game settings window for a hosted libretro core: heading for uncategorized options. Room: ~16 characters.
settings-libretro-options-general = General
# Context: Game settings window for a hosted libretro core: quiet line showing an option's default choice; $value is the choice label. Room: one line.
settings-libretro-option-default = Default: { $value }
# Context: Game settings window for a hosted libretro core: button that clears a per-game override back to the default. Room: ~10 characters.
settings-libretro-option-reset = Reset
# Context: Game settings window for a hosted libretro core: accessible name of Reset; $option is the option's label. Read by screen readers only.
settings-libretro-option-reset-for = Reset { $option } to default

# 3DO desktop settings and profile saves.
# Context: 3DO system settings section heading.
tdo-console = 3DO console
# Context: 3DO system settings help text under the console heading.
tdo-console-help = The selected model determines the region and video standard. The drive runs at native speed (up to 2×).
# Context: 3DO system settings label for the console model selector.
tdo-model = Console model
# Context: 3DO system settings help text for the console model selector.
tdo-model-help = Choose a model or let the selected System ROM1 identify it. Auto defaults to Panasonic FZ-1 USA.
# Context: 3DO system settings choice that detects the console model automatically.
tdo-auto = Auto
# Context: 3DO system settings label for the ARM CPU clock multiplier selector.
tdo-clock = ARM clock multiplier
# Context: 3DO system settings warning under the ARM clock multiplier selector.
tdo-clock-help = Multipliers above 1× change emulated timing and disable Hardcore, Ranked and Verify.
# Context: 3DO system settings label for choosing where BIOS firmware is loaded from.
tdo-firmware-source = Firmware source
# Context: 3DO system settings help text for the firmware source selector.
tdo-firmware-source-help = Use the firmware configured in BIOS settings or look for the model’s stock files in the BIOS folder. Files are identified by content.
# Context: 3DO firmware source option that uses the files chosen in BIOS settings.
tdo-firmware-configured = BIOS settings
# Context: 3DO firmware source option that scans the BIOS folder and identifies files by content.
tdo-firmware-folder = BIOS folder
# Context: 3DO BIOS settings validation error when an unsupported file is chosen; $role is the firmware slot name.
tdo-firmware-invalid = Choose a supported stock file for { $role }.
# Context: 3DO BIOS settings status label when a required firmware file has not been provided.
tdo-firmware-missing = File needed
# Context: 3DO BIOS settings note for firmware only needed by Japanese models.
tdo-firmware-optional = Used by Japanese models
# Context: 3DO refusal message pointing the user to Settings → BIOS.
tdo-firmware-setup = Review the 3DO firmware in Settings → BIOS.
# Context: 3DO refusal detail for missing firmware; $role is the firmware slot and $model is the console model.
tdo-firmware-required = Choose { $role } for the { $model } in Settings → BIOS or put it in the BIOS folder. The file can have any name.
# Context: 3DO refusal detail when no compatible stock firmware is known; $model is the selected console model.
tdo-firmware-unqualified = Choose another console model. No compatible stock firmware is catalogued for { $model }.
# Context: 3DO controls page heading for a physical daisy-chained control port; $number is the port number.
tdo-port = Control Port { $number }
# Context: 3DO controls page help text explaining mouse, light gun, Flightstick, and Arcade Pod mappings.
tdo-port-help = Use Controls to change bindings. The mouse and light gun follow the pointer. On the Flightstick, X fires and Select + X switches from axes to hat and throttle. On the Arcade Pod, X inserts a coin and Select shifts the coin and start controls to player 2.
# Context: 3DO control port device choice for an empty port.
tdo-device-none = Disconnected
# Context: 3DO control port device choice for the standard controller.
tdo-device-pad = Standard Pad
# Context: 3DO control port device choice for the 3DO mouse.
tdo-device-mouse = Mouse
# Context: 3DO control port device choice for the light gun.
tdo-device-gun = Light Gun
# Context: 3DO control port device choice for the Flightstick.
tdo-device-flightstick = Flightstick
# Context: 3DO control port device choice for the Arcade Stick.
tdo-device-arcade-stick = Arcade Stick
# Context: 3DO control port device choice for the Extended Arcade Pod.
tdo-device-arcade-pod = Extended Arcade Pod
# Context: Game menu item that boots a 3DO console without a disc inserted.
tdo-start-console = 3DO (no disc)
# Context: Dialog and button title for managing saved files inside a 3DO NVRAM volume.
tdo-nvram = Manage 3DO saves
# Context: Button in the 3DO save manager that reloads the NVRAM directory.
tdo-nvram-reload = Refresh saves
# Context: Notice in the 3DO save manager when the console profile is running and cannot delete saves.
tdo-nvram-in-use = Close the game using this console profile before deleting saves.
# Context: Empty-state text in the 3DO save manager when no NVRAM volume exists yet.
tdo-nvram-empty = This console profile has no saved volume yet.
# Context: Error text in the 3DO save manager when the NVRAM volume cannot be parsed.
tdo-nvram-invalid = The saved volume is unformatted or damaged.
# Context: Free-space readout in the 3DO save manager; $bytes is the free byte count.
tdo-nvram-free = { $bytes } bytes free
# Context: Row label for one file inside 3DO NVRAM; $name is the save name and $bytes is its size in bytes.
tdo-nvram-file = { $name } · { $bytes } bytes
# Context: Button in the 3DO save manager to export one save file.
tdo-nvram-export = Export save
# Context: Button in the 3DO save manager to delete one save file.
tdo-nvram-delete = Delete save
# Context: Confirmation button in the 3DO save manager before permanently deleting a save.
tdo-nvram-confirm = Confirm deletion
# Context: Button that exports the running session's working 3DO NVRAM image.
tdo-nvram-working-export = Export working 3DO NVRAM
# Context: Confirmation message after exporting 3DO NVRAM.
tdo-nvram-exported = 3DO NVRAM exported.
# Context: Validation error when the chosen NVRAM export path overwrites the console profile file.
tdo-nvram-export-profile = Choose a different destination for the working copy. This path belongs to the console profile.
# Context: Control binding label for the 3DO Fire action (light gun / Flightstick).
tdo-control-fire = Fire
# Context: Control binding label for the 3DO Arcade Pod coin action.
tdo-control-coin = Coin

## PC Engine CD.

# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard1 = CD-ROM² System Card 1.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2 = CD-ROM² System Card 2.x
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2-us = TurboGrafx CD System Card 2.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3 = Super CD-ROM² System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3-us = Super System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-blue = Games Express blue card
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-green = Games Express green card
# Context: BIOS list status of a PC Engine CD boot card with no file. Room: ~16 characters.
pce-bios-missing = Not found
# Context: BIOS list status: the file has the wrong size; $expected is in KiB, $actual in bytes. Room: one line.
pce-bios-size = Wrong size: { $actual } bytes instead of { $expected } KiB
# Context: BIOS list status: the file is no known boot card. Room: one line.
pce-bios-unknown = Unknown dump
# Context: BIOS list status: the file is another card; $found is that card's name. Room: one line.
pce-bios-mismatch = This is { $found }

# Context: BIOS settings row: firmware of the NEC module for the Pioneer LaserActive. Product name. Room: ~44 characters.
settings-bios-slot-pce-nec-pac = LaserActive NEC PAC
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-missing = No NEC PAC firmware found.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-invalid = Choose a verified 512 KiB NEC PAC firmware image.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-region = The selected firmware ({ $found }) belongs to another region.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-required = LD-ROM² requires NEC PAC firmware for this region.
# Context: Launch failure: the LaserDisc image cannot be used. Room: one line.
pce-ld-media-invalid = The LD-ROM² image could not be opened.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Cartridge section, Atari 5200 games: help above the cartridge type menu. Auto is the menu choice. Room: two lines.
settings-cartridge-help-a5200 = Auto uses what is known about the file. Choose a type when the game does not start or looks wrong.
# Context: BIOS settings row and launch-failure text: the Atari 5200 BIOS file. Room: ~32 characters.
settings-bios-slot-a5200-stock-bios = Atari 5200 stock BIOS
# Context: BIOS settings, detail text of the Atari 5200 stock BIOS row. "Stock BIOS" is the choice of the Boot BIOS option. Room: one or two lines.
settings-bios-detail-a5200-stock-bios = Required for Stock BIOS mode and integrity claims.

## Game Boy Advance BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: the Game Boy Advance BIOS. Room: ~32 characters.
settings-bios-slot-gba-bios = Game Boy Advance BIOS

## Atari Jaguar and Jaguar CD (issue #718).

# Context: BIOS settings row and launch-failure text: the Jaguar console boot ROM. Room: ~32 characters.
settings-bios-slot-jag-boot = Jaguar boot ROM
# Context: BIOS settings row and launch-failure text: the Jaguar DSP wave table ROM. Room: ~32 characters.
settings-bios-slot-jag-wave = Jaguar DSP wave ROM
# Context: BIOS settings row and launch-failure text: the retail Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios = Jaguar CD BIOS · Retail
# Context: BIOS settings row and launch-failure text: the developer Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios-developer = Jaguar CD BIOS · Developer
# Context: BIOS settings row and launch-failure text: the Memory Track save cartridge image. Room: ~32 characters.
settings-bios-slot-jag-memory-track = Memory Track cartridge
# Context: Title of the Jaguar save manager window. Room: ~28 characters.
jag-saves-title = Jaguar saves
# Context: Settings button that opens the Jaguar save manager. Room: ~32 characters.
jag-saves-open = Manage Jaguar saves
# Context: Button in the Jaguar save manager that reads the files again. Room: ~24 characters.
jag-saves-reload = Refresh saves
# Context: Help line under the Jaguar save images. Room: two lines.
jag-saves-backup-note = Import and delete keep the previous file beside it, with .bak added to its name.
# Context: Jaguar save manager: this save has no file yet. Room: ~40 characters.
jag-saves-empty = Nothing saved yet.
# Context: Jaguar save manager: file size; $bytes is a byte count. Room: ~24 characters.
jag-saves-size = { $bytes } bytes
# Context: Jaguar save manager: a running game holds this save. Room: two lines.
jag-saves-in-use = Close the running game before importing or deleting this save.
# Context: Button: copy one Jaguar save to a chosen file. Room: ~20 characters.
jag-saves-export = Export save
# Context: Button: replace one Jaguar save with a chosen file. Room: ~20 characters.
jag-saves-import = Import save
# Context: Button: delete one Jaguar save. Room: ~20 characters.
jag-saves-delete = Delete save
# Context: Second press that confirms deleting a Jaguar save. Room: ~24 characters.
jag-saves-confirm-delete = Confirm deletion
# Context: Name of the save memory inside the Jaguar CD unit. Room: one line.
jag-saves-cd-eeprom = CD unit EEPROM (all discs)
# Context: Name of the Memory Track save cartridge memory. Room: one line.
jag-saves-memory-track = Memory Track (all discs)
# Context: Name of the save memory on a Jaguar cartridge. Room: one line.
jag-saves-cartridge = Cartridge EEPROM
# Context: Jaguar save manager: the cartridge has no save memory. Room: one line.
jag-saves-none = This cartridge has no save memory.
# Context: Jaguar save manager for a disc game without the Memory Track save cartridge. Room: two lines.
jag-saves-no-memory-track = No Memory Track is fitted. Choose its cartridge image in Settings → BIOS, and check the Memory Track setting.
# Context: Jaguar save manager opened without a game. Room: two lines.
jag-saves-choose-game = Open a game's settings to manage its cartridge save.
# Context: Import error: the chosen file has the wrong size; $expected and $found are byte counts. Room: two lines.
jag-saves-wrong-size = The file has { $found } bytes, but this save needs { $expected }.
# Context: Confirmation after exporting a Jaguar save. Room: one line.
jag-saves-exported = Save exported.
# Context: Confirmation after importing a Jaguar save. Room: one line.
jag-saves-imported = Save imported.
# Context: Confirmation after deleting a Jaguar save. Room: one line.
jag-saves-deleted = Save deleted.

# Context: Global General settings toggle for loading game media into host memory.
settings-preload-game = Preload game into RAM

# Context: Help below the game preload toggle. The budget is shared across discs.
settings-preload-game-help = Starting with the next launch, load the whole game into RAM to avoid pauses on slow networks or hard drives. Loading may take longer. Data beyond 2 GiB streams during play.

# Context: Game data notice when the preload budget runs out.
settings-preload-limit = This game exceeds the 2 GiB preload limit. Some data will stream during play.

# Context: Game data notice after a preload read or allocation failure.
settings-preload-unavailable = TopEmu could not read or allocate memory for the whole game. Some data will stream during play.
