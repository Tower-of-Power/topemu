# Mega Drive region

Mega Drive, 32X, Mega CD and 32X CD games share one **Region** option, on the
**General** tab of the Mega Drive settings. It decides which console the game
runs on.

| Region | Console | Picture rate |
|---|---|---|
| Automatic (default) | The one the game declares | Follows the region |
| Japan | Japanese | 60 Hz |
| USA | Export | 60 Hz |
| Europe | Export | 50 Hz |

The global choice applies to every game, and a game's own settings can replace
it. In a game's settings, **Automatic** reads the region from the game, even when
the global choice is another one. **Use global** follows the global choice again.
A change applies the next time the game starts.

## How Automatic chooses

- A cartridge is read by the territories in its header.
- A disc is read by its security block, the part a console of one region
  checks before it starts the disc. When the block is not recognised, the
  territories in the disc header decide.
- When a game allows several regions, the order is USA, Japan, Europe.
- When a game declares nothing usable, the console is the USA one.
- A set of several discs follows the disc in the tray at power-on.

The settings name the region found for the running game, such as
"Automatic (Europe)".

A Mega CD or 32X CD game needs a BIOS of the same region. If it is missing, the
game does not start and the message names the region. A cartridge that uses the
CD unit for its music is more flexible. Under Automatic it stays in its own
region when that region has a BIOS. When it has none, the whole console moves to
a region that does, in the order above. A region you choose yourself
never moves.

## Mega CD BIOS

The BIOS page of the Mega Drive settings has one BIOS row for each region, with
a menu of the images that region can use:

- **Automatic** (default) takes the best verified image in the BIOS folder:
  Model 1 first, then Model 2. The menu names the image it takes.
- Every other image the program recognises has its region, version and model.
  CDX, Multi-Mega, WonderMega, X'Eye and beta images are used only when chosen.
- A file of the right size that the program does not recognise is listed as
  **Unverified**, with its name and the start of its SHA-1. It is also used only
  when chosen.

A Mega CD or 32X CD game shows the same choice in its own settings, below
**Region**, for the region it would run on. It replaces the choice made for all
games, and choosing **Automatic** there applies the rule again. The game keeps
the choice by the content of the file, so renaming the file is safe. If the file
is gone, the game does not start and the message says so.

A change applies the next time the game starts. LaserActive modules have their
own BIOS rows and are not part of this choice.

## Console board

**Console board**, under the advanced options, covers combinations that Region
does not offer, such as a Japanese console at 50 Hz. That one has no Mega CD.
Leave it at **Match the region** otherwise.

## Saved states and settings from earlier versions

A saved state belongs to the console that made it. If a game now runs on
another one, loading the state is refused. Choose the region the state was
saved with, and start the game again.

Settings files with the former NTSC and PAL values keep their meaning: NTSC is
USA, PAL is Europe, and NTSC with the Japanese board is Japan. Headless scripts
without a settings file use the USA console, whatever the game declares. A
Master System game run directly has its own **Video standard** option. In the Power
Base Converter it follows Region.
