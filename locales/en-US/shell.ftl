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
