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

# Context: Mega Drive General tab, the clock of the main processor (an enhancement). "Strict video" is the option of that name. Room: ~24 characters.
option-md-m68k-clock = 68000 clock multiplier
    .help = Runs the Mega Drive's main processor faster than real hardware. It can remove slowdown in busy scenes. Video and sound keep their real speed. Not accurate; some games may misbehave. Mega Drive cartridges only: no effect with Strict video or on Mega CD and 32X games.
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-100 = 100% (hardware)
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-150 = 150%
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-200 = 200%

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = Slot { $slot } was saved on a different console. Choose the Region and console settings it was saved with, then start the game again.

## Mega CD BIOS.

# Context: Game settings, General tab: the BIOS of a Mega CD game on an American console. Room: ~32 characters.
option-mega-cd-usa = Mega CD BIOS · USA
    .help = The BIOS this game starts with. Until you choose one, it follows the Mega CD settings for all games.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a European console. Room: ~32 characters.
option-mega-cd-europe = Mega CD BIOS · Europe
    .help = The BIOS this game starts with. Until you choose one, it follows the Mega CD settings for all games.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a Japanese console. Room: ~32 characters.
option-mega-cd-japan = Mega CD BIOS · Japan
    .help = The BIOS this game starts with. Until you choose one, it follows the Mega CD settings for all games.
# Context: BIOS settings, quiet line under the first Mega CD BIOS menu: how the choice Automatic works. Room: two lines.
md-bios-rule = Automatic takes the best verified BIOS in the folder for each region: Model 1 first, then Model 2. Other models and unverified files are used only when chosen.
# Context: Mega CD BIOS menu, the automatic choice. $image names the BIOS it picks, such as Sega CD (USA) (Rev B) · Model 1. Room: ~48 characters.
md-bios-automatic = Automatic ({ $image })
# Context: Mega CD BIOS menu, the automatic choice when the BIOS folder has no BIOS it can pick. Room: ~48 characters.
md-bios-automatic-none = Automatic (none found)
# Context: Mega CD BIOS menu, a file of the right size that TopEmu does not recognise. $file is its name, $hash the start of its SHA-1. Room: ~48 characters.
md-bios-unverified = Unverified · { $file } · SHA-1 { $hash }
# Context: Mega CD BIOS menu, a game's chosen BIOS that is no longer in the folder. $hash is the start of its SHA-1. Room: ~48 characters.
md-bios-missing = Missing · SHA-1 { $hash }
# Context: Mega CD BIOS menu of a game: the file chosen for all games cannot be used. $file is its name. Room: ~48 characters.
md-bios-unusable = Unavailable · { $file }
# Context: Launch error when the BIOS chosen for one game is gone. $hash is the start of its SHA-1.
md-bios-missing-for-game = The Mega CD BIOS chosen for this game (SHA-1 { $hash }) was not found. Put it back in the BIOS folder, or choose another one in this game's settings.
# Context: BIOS settings row status: files were found, but none that is picked automatically. Room: one line.
md-bios-choose = Choose a BIOS · None can be picked automatically
# Context: BIOS settings, accessible name of the menu of Mega CD BIOS images. $slot is the row's name. Read by screen readers only.
settings-bios-image-for = { $slot }: version

## Moved Mega CD disc.

# Context: Launch-failure dialog, primary button when the Mega CD disc paired with a 32X cartridge is gone: looks for the disc in the library by its content. Room: ~20 characters.
md-find-disc = Search for it
# Context: Dialog title while the library is searched for a moved Mega CD disc.
md-find-disc-title = Searching for the Mega CD disc
# Context: Progress of the search for a moved Mega CD disc. $title is the game, $image the number of the disc image being read, $images how many there are, $percent how much of this one is read. Room: one line.
md-find-disc-progress = { $title } · Disc image { $image } of { $images } · { $percent }%
# Context: Notice after a moved Mega CD disc is found. $files are the paths now used.
md-find-disc-found = Mega CD disc found: { $files }

## A disc on a Mega CD whose program looks for a 32X.

# Context: Notice, the disc starts again on the 32X CD, or a dialog names the missing firmware. Mega CD, 32X and 32X CD are system names. Room: one line, ~70 characters.
md-disc-x32-detected = This disc looks for a 32X. From now on it starts on the 32X CD.
# Context: Notice well into a game on the Mega CD. The quoted names are library-disc-system and library-disc-use-32x-cd. Room: two lines.
md-disc-x32-late = This disc also looks for a 32X. To play it with one, choose “Use 32X CD” as its disc system in the game details.

## Mega EverDrive PRO.

# Context: Game settings, disc-first 32X CD. Label for a shared battery slot.
md-pro-battery = Shared battery (16 MiB)
# Context: Why the battery is shared and what write protection covers.
md-pro-battery-help = Games using the same slot share saves. Write protection blocks changes by this game.
# Context: Game settings, heading above the virtual card folder.
md-pro-sd = Mega EverDrive PRO virtual SD card
# Context: Button to open the system folder picker.
md-pro-sd-choose = Choose folder…
# Context: Button to remove this game’s override without deleting files.
md-pro-sd-clear = Clear folder choice
# Context: TOP_PRO_SD is the literal name of an environment variable.
md-pro-sd-fallback = Without a game folder, TOP_PRO_SD supplies the card if set.
# Context: Virtual card limits and saved state compatibility.
md-pro-sd-help = Choose a folder with up to 64 files totaling 16 MiB or less. Saved states require the same file names and contents.
# Context: Dialog title above the path and technical error.
md-pro-sd-error = Could not set the virtual SD folder
# Context: Saved state refused. $slot is the saved state slot number.
md-pro-state-mismatch = Slot { $slot } needs the same Mega EverDrive PRO virtual SD card. Restore the original folder contents, check the folder in Game settings and restart the game.
# Context: An invalid battery slot in the game settings file. Also shown in the slot menu.
md-pro-slot-invalid = Invalid battery slot. Choose a slot from 1 to 9.

# Context: Notice when opening the 32X CD debugger with a lighter profile.
md-32xcd-debugger-profile = The 32X CD debugger requires Accurate. Choose Accurate in Game settings and reopen the disc.
# Context: Detail explaining the 32X CD launch refusal.
md-32xcd-strict-profile = Strict video requires the Accurate profile.
# Context: Launch refusal detail for a CartFX-HUR board that needs the Fastest schedule.
md-cartfx-requires-play = CartFX-HUR needs a build that supports the Fastest profile with Strict video off.
# Context: Launch refusal for a Mega EverDrive PRO graphics accelerator.
md-pro-requires-play = The PRO graphics accelerator needs a build that supports the Fastest profile with Strict video off.
# Context: Launch refusal for the live Irem M92 board on 32X.
md-m92-requires-play = Live Irem M92 needs a build that supports the 32X Fastest profile with Strict video off.

# Context: Mega Drive Audio tab, the on/off switch for the console output filter. Room: ~24 characters.
option-md-board-filter = Board filter
    .help = Use the low-pass filter measured on the selected console. Turn it off to hear the unfiltered mix.
# Context: Mega Drive Audio tab, console model used by the Custom mix. Room: ~24 characters.
option-md-custom-board = Filter model
    .help = Custom starts with the filter of the previous mix profile. Changing the model keeps your volume settings.
