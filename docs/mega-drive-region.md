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
it. To go back, choose **Automatic** again or remove the game's override.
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
CD unit for its music is more flexible: under Automatic, the whole console moves
to a region that has a BIOS, in the order above. A region you choose yourself
never moves.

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
