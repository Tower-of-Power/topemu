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

## Soundtrack player and the library's Now playing bar. Added in UX-C4.

# Context: Soundtrack tab and Now playing bar: a track without a name in the games repository. $number is its two-digit track number, such as 02. Room: ~24 characters.
library-soundtrack-track = Track { $number }
# Context: Soundtrack tab and Now playing bar: a cartridge track without a name. $number is its two-digit track number, $command its sound command, such as $05. Room: ~24 characters.
library-soundtrack-track-command = Track { $number } ({ $command })
# Context: Soundtrack tab, under the album's title: how many tracks and how long the album plays. $duration is a time such as 48:12 or 1:02:05. Room: ~28 characters.
library-soundtrack-summary = { $count ->
        [one] 1 track · { $duration }
       *[other] { $count } tracks · { $duration }
    }
# Context: Soundtrack tab, under the album's title: where the music of a disc comes from. Room: ~16 characters.
library-soundtrack-source-cd = CD audio
# Context: Soundtrack tab, shown instead of the player when the game's file is missing. Room: one line.
library-soundtrack-missing = The game file is missing.
# Context: Soundtrack tab, shown before the host answers with the game's tracks. Room: one line.
library-soundtrack-looking = Looking for audio tracks…
# Context: Soundtrack tab: accessible name of the seek line under the current track. Read by screen readers only.
library-soundtrack-position = Track position
# Context: Soundtrack tab: what a screen reader says for the seek line's value. $elapsed and $total are times such as 0:18 and 2:30. Read by screen readers only.
library-soundtrack-position-value = { $elapsed } of { $total }
# Context: Soundtrack tab, right of the seek line and on the playing track's row: the time left in the track. $time is a time such as 1:12. Room: ~8 characters.
library-soundtrack-remaining = -{ $time }
# Context: Soundtrack tab: accessible name of the large round Play button, which plays or resumes the selected track. Read by screen readers only.
library-soundtrack-play = Play track
# Context: Soundtrack tab: accessible name of the large round Pause button. Read by screen readers only.
library-soundtrack-pause = Pause track
# Context: Soundtrack tab: accessible name of the Previous track button. Read by screen readers only.
library-soundtrack-previous = Previous track
# Context: Soundtrack tab: accessible name of the Next track button. Read by screen readers only.
library-soundtrack-next = Next track
# Context: Soundtrack tab: accessible name of the Shuffle toggle, which plays the album's tracks in a random order. Read by screen readers only, with its on or off state.
library-soundtrack-shuffle = Shuffle
# Context: Soundtrack tab: accessible name of the Repeat toggle, which plays the current track again and again. Read by screen readers only, with its on or off state.
library-soundtrack-repeat = Repeat track
# Context: Soundtrack tab: label of the volume slider. Room: ~12 characters.
library-soundtrack-volume = Volume
# Context: Soundtrack tab: accessible name of one track's row. $number is its two-digit number, $title its name, $time its length such as 2:30. Read by screen readers only.
library-soundtrack-row = { $number }. { $title }, { $time }
# Context: Soundtrack tab: accessible name of the row of the track playing or paused. $time is the time left in it, such as 1:12. Read by screen readers only.
library-soundtrack-row-current = { $number }. { $title }, now playing, { $time } left
# Context: Soundtrack tab, when Play is refused because a game is running in front of the library. Room: two lines.
library-soundtrack-blocked-game = The game is using the sound. Pause it and go back to the library to listen here.
# Context: Soundtrack tab, when Play is refused because the music editor is open. Room: two lines.
library-soundtrack-blocked-music = Close the music editor to listen here.
# Context: Accessible name of the Now playing bar at the bottom of the library, which keeps playing a game's soundtrack while the player browses. $title is that game's title. Read by screen readers only.
library-now-playing-region = Soundtrack: { $title }
# Context: Now playing bar: accessible name of the album area (cover and titles), which shows the game and its Soundtrack tab. $track is the track's title, $title the game's. Read by screen readers only.
library-now-playing-show = { $track }, from { $title }. Show the soundtrack
# Context: Now playing bar: accessible name of the round Close button, which stops the music and hides the bar. Read by screen readers only.
library-now-playing-close = Stop and close the player
# Context: Now playing bar: accessible name of the round Play button, which resumes the paused soundtrack. Read by screen readers only.
library-now-playing-play = Play soundtrack
# Context: Now playing bar: accessible name of the round Pause button. Read by screen readers only.
library-now-playing-pause = Pause soundtrack
# Context: Now playing bar: accessible name of the Next button, which skips to the album's next track. Read by screen readers only.
library-now-playing-next = Next soundtrack track
