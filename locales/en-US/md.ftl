# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = Region
    .help = The console the game runs on. Automatic reads it from the game and prefers USA, then Japan, then Europe when the game allows several. Europe runs at 50 Hz, the others at 60 Hz.
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = Automatic
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = Automatic (Japan)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = Automatic (USA)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = Automatic (Europe)
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = Japan
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = USA
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = Europe

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = Console board
    .help = Whether games see a Japanese or an export console. Change it only for a combination Region does not offer, such as a Japanese console at 50 Hz, which has no Mega CD.
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = Match the region
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = Export
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = Japanese

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = Slot { $slot } was saved on a different console. Choose the Region and console settings it was saved with, then start the game again.
