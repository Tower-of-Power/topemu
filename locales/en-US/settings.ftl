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
