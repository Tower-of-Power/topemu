# SPDX-License-Identifier: MPL-2.0
### Library: the game list, its sidebar and the first-run screen.

## First-run screen, shown in place of the game list before any folder.

# Context: First-run screen heading. Room: one line, ~40 characters.
library-first-run-heading = Add a folder with your games
# Context: First-run screen, help text under the heading. Room: two lines at the default width.
library-first-run-help = The library lists the games in it and in its subfolders. You can add more folders, or remove them, in Settings.
# Context: First-run screen, primary button that opens the folder picker. Room: ~20 characters.
library-first-run-add-folder = Add folder…
# Context: Accessible name of the game list, also when it is empty. Read by screen readers only.
library-collection = Game collection

## Library controls. Migrated in UX-B2.

# Context: Library toolbar button that rescans every library folder. Room: ~12 characters.
library-refresh = Refresh

## ROM hacks: fan-made versions of a game. Never the emulator's own
## approximations, which are Accuracy workarounds (UX-A2).

# Context: Library game details (Overview) and the game's context menu: looks up ROM hacks for this game. Room: ~24 characters.
library-find-rom-hacks = Find ROM hacks…
# Context: Title of the ROM hacks browser window. Room: ~24 characters.
library-rom-hacks-title = ROM hacks

## Game details sidebar and library controls. Added in UX-A5.

# Context: Game details sidebar, Details tab: fold header over the code, header name, file path, CRC32, SHA-1, board and Copy hashes. Closed in the Player view. Room: ~16 characters.
library-details-technical = Technical
# Context: Systems sidebar entry under All Games that lists the games played most recently. Also its accessible name. Room: ~20 characters.
library-recently-played = Recently played
# Context: Library controls, icon-only button that rescans every library folder: its accessible name. Read by screen readers.
library-refresh-library = Refresh library
    .tooltip = Rescan the library folders
