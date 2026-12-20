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

## Continue playing shelf at the top of All Games in the Grid. Added in UX-C2.

# Context: Library, Grid view, All Games: heading of the shelf of the games played last, above the grid. Room: one line, ~24 characters.
library-continue-playing = Continue playing
# Context: Library, Continue playing shelf: accessible name of one game's card, which starts the game. Read by screen readers only. $title is the game's title.
library-continue-card = Continue { $title }
# Context: Library, Continue playing shelf: one line under a card's title giving when its latest save state was written. $time is a date or time formatted by the app. Room: ~24 characters, elided.
library-continue-saved = Saved { $time }
# Context: Library, Continue playing shelf: one line under a card's title when the game has no save state, so its cover is shown instead of a save picture. Room: ~24 characters, elided.
library-continue-no-save = No save state yet

## Game details hero, picture filmstrip and picture viewer. Added in UX-C3.

# Context: Game details sidebar, label above the horizontal strip of game pictures. Room: ~20 characters.
library-pictures = Pictures
# Context: Caption of the front of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-front = Front cover
# Context: Caption of the back of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-back = Box back
# Context: Caption of the game's title screen picture, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-title = Title screen
# Context: Caption of a screenshot, in the picture strip (accessible name) and the picture viewer. $index is the screenshot's number, 1 to 5. Room: ~24 characters.
library-picture-screenshot = Screenshot { $index }
# Context: Picture viewer, bottom bar: which picture is shown out of how many. $index is the picture's position, $total the number of pictures. Room: ~8 characters.
library-viewer-counter = { $index } / { $total }
# Context: Accessible name of the full-screen picture viewer. Read by screen readers only.
library-viewer = Game picture viewer
# Context: Picture viewer, round arrow button over the left edge of the picture. Accessible name only. Read by screen readers.
library-viewer-previous = Previous picture
# Context: Picture viewer, round arrow button over the right edge of the picture. Accessible name only. Read by screen readers.
library-viewer-next = Next picture
# Context: Picture viewer, bottom bar button that closes the viewer. Room: ~16 characters.
library-viewer-close = Close picture
# Context: Picture viewer, bottom bar toggle button for title screens and screenshots: show the picture at a whole-number scale, with sharp pixels. Room: ~16 characters.
library-viewer-integer-scale = Integer scale
    .tooltip = Show the picture at a whole-number scale, with sharp pixels
# Context: Picture viewer, bottom bar button that makes the shown picture the game's backdrop at the top of its details. Room: ~20 characters.
library-viewer-set-backdrop = Set as backdrop
# Context: Picture viewer, bottom bar tag shown instead of "Set as backdrop" when the shown picture is already the game's backdrop. Also read by screen readers on that picture in the strip. Room: ~20 characters.
library-viewer-current-backdrop = Current backdrop
# Context: Picture viewer, shown in place of the picture while it downloads. Room: ~24 characters.
library-viewer-loading = Loading…
# Context: Picture viewer, shown in place of the picture when it cannot be downloaded or read. Room: ~24 characters.
library-viewer-unavailable = Picture unavailable
