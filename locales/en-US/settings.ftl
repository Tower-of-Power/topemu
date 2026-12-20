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
# Context: Video settings page, note under VSync while a shader preset or compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = A timer paces the picture while a shader preset or compare is on.
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = This display driver did not accept VSync, so a timer paces the picture.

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

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed in the Player view. Room: ~28 characters.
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
