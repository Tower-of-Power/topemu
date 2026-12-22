# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/dialogs.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the About dialog. Room: one line.
dialog-about-title = Über { -product-name }
# Context: Default button that dismisses a message dialog. Room: ~10 characters.
dialog-ok = OK
# Context: Button that dismisses a dialog without acting. Room: ~10 characters.
dialog-cancel = Abbrechen

## Launch-failure dialog for a file that is gone. Added in UX-A5.

# Context: Launch-failure dialog, primary button when the game's file is missing: opens a file picker to find where it is now. Room: ~20 characters.
dialog-locate-file = Datei suchen…
# Context: Launch-failure dialog, secondary button when the game's file is missing: drops the entry from the library or Recently played. Room: ~24 characters.
dialog-remove-from-library = Aus der Bibliothek entfernen
# Context: Default button that closes a notice or error dialog. Room: ~10 characters.
dialog-done = Fertig
# Context: Error dialogs, quiet line under the reason; $detail is the error as the program reports it, never translated. Room: a paragraph.
dialog-technical-detail = Technisches Detail: { $detail }

## Shell dialogs. Migrated in UX-B1.

# Context: About dialog line under the version: what the product name means. "Tower of Power" is the nickname, kept in English inside the quotes. Room: a paragraph.
dialog-about-name = { -product-name } steht für Tower of Power Emulator, nach dem Spitznamen „Tower of Power“ für ein Mega Drive mit Mega CD und 32X übereinander.
# Context: Title of the dialog shown while a companion disc is prepared before a game starts. Room: one line.
dialog-preparing-companion-disc = Begleit-Disc wird vorbereitet
# Context: Title of the dialog shown while an MD+ music pack is prepared. MD+ is a product name. Room: one line.
dialog-preparing-mdplus = MD+-Musik wird vorbereitet
# Context: Button of the preparing dialogs: stops the launch and keeps the current game. Room: ~16 characters.
dialog-cancel-launch = Start abbrechen
# Context: Title of the dialog that links two Game Gears. Room: one line.
dialog-link-game-gears-title = Zwei Game Gears verbinden
# Context: Line of the link dialog; $title is the first Game Gear's game. Room: one line.
dialog-link-game-gears-first = Game Gear A · { $title }
# Context: Line of the link dialog under the first game. Room: one line.
dialog-link-game-gears-choose = Wähle ein Modul für Game Gear B.
# Context: Link dialog button: the second Game Gear plays the same cartridge. Room: ~24 characters.
dialog-link-game-gears-same = Gleiches Modul verwenden
# Context: Link dialog button: opens a file picker for the second cartridge. Room: ~24 characters.
dialog-link-game-gears-other = Modul wählen…
# Context: Title of the MD+ consent dialog; $game is the game's title. MD+ is a product name. Room: one line.
dialog-mdplus-title = { $game } mit MD+-Musik spielen?
# Context: Body of the MD+ consent dialog; $cue is the music pack's file name. MegaSD is a product name; Game settings → Cartridge names the settings page. Room: a paragraph.
dialog-mdplus-body = { $cue } liegt neben dem Spiel. Seine Titel laufen über ein emuliertes MegaSD-Modul. Du kannst das später unter Spieleinstellungen → Modul ändern.
# Context: MD+ consent dialog, primary button. Room: ~24 characters.
dialog-mdplus-yes = Mit MD+-Musik spielen
# Context: MD+ consent dialog, secondary button: plays the game without the pack. Room: ~16 characters.
dialog-mdplus-no = Ohne spielen
# Context: MD+ consent dialog button: opens a picker for another pack. Room: ~24 characters.
dialog-mdplus-choose = Anderes Paket wählen…
# Context: Title of the dialog asking which console a disc belongs to; $title is the disc's title. Room: one line.
dialog-choose-system-title = System für { $title } wählen

# Context: Title of the dialog asking which bank layout an unlisted raw Atari Lynx .lyx file uses; $title is the game's title. Room: one line.
dialog-lynx-geometry-title = Modulgeometrie für { $title } wählen
# Context: Body of the Atari Lynx raw geometry dialog; $bytes is the file size in bytes as plain digits. Room: two lines.
dialog-lynx-geometry-body = Dieses { $bytes } Byte große rohe .lyx-Abbild passt zu mehr als einem Modullayout. Wählen Sie sein Layout zum Starten.

## Hosted libretro core picker dialog (E3.8-2).

# Context: Title of the modal dialog asking which libretro core to launch a ROM with; $title is the ROM title. Room: one line.
dialog-libretro-picker-title = libretro-Kern für { $title } wählen
# Context: Subtitle under the picker title when the file has an extension; $extension is without leading dot (e.g. "nes"). Room: one line.
dialog-libretro-picker-subtitle = Wähle einen libretro-Kern für diese .{ $extension }-Datei.
# Context: Subtitle under the picker title when the file has no extension. Room: one line.
dialog-libretro-picker-subtitle-generic = Wähle einen libretro-Kern für diese Datei.
# Context: Empty state in the core picker when no installed core matches the file. Room: two lines.
dialog-libretro-picker-empty = Keine passenden libretro-Kerne gefunden. Wähle Kern suchen…, um eine Kerndatei auszuwählen.
# Context: Checkbox in the core picker to save the selected core as default for this extension; $extension is without leading dot. Room: one line.
dialog-libretro-picker-remember = Diesen Kern für .{ $extension }-Dateien merken
# Context: Secondary button in the core picker that opens a file dialog for a core binary. Room: ~20 characters.
dialog-libretro-picker-browse = Kern suchen…
# Context: Primary button in the core picker that starts the ROM with the chosen core. Room: ~12 characters.
dialog-libretro-picker-launch = Starten

## NES / Famicom board ambiguity dialog (#690).

# Context: Title of the dialog asking which board wiring an ambiguous legacy iNES 1.0 cartridge uses; $title is the game's title. Room: one line.
dialog-nes-board-title = Modulplatine für { $title } wählen
# Context: Body of the NES / Famicom board ambiguity dialog; $reason explains why the header is ambiguous. Room: two lines.
dialog-nes-board-body = Dieses ältere Modulabbild passt zu mehr als einer Platinenverdrahtung ({ $reason }). Wähle die Platine zum Starten.
# Context: Title of the dialog asking which cartridge board an Atari 7800 image uses; $title is the game's title. Room: one line.
dialog-a7800-board-title = Modulplatine für { $title } wählen
# Context: Body of the Atari 7800 board dialog for a file that does not say which board it uses; $size is the file's size as a plain number. Room: two lines.
dialog-a7800-board-body = Nichts in dieser Datei ({ $size } KiB) sagt, welche Platine sie nutzt. Wähle eine, um das Spiel zu starten. Die Wahl bleibt für dieses Spiel gespeichert.
# Context: Body of the Atari 7800 board dialog when the file's header and the cartridge database name different boards. Room: two lines.
dialog-a7800-board-conflict-body = Der Header der Datei und die Modul-Datenbank nennen verschiedene Platinen. Wähle, welche gelten soll. Die Wahl bleibt für dieses Spiel gespeichert.
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-header = Dem Header der Datei folgen
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-catalogue = Der Modul-Datenbank folgen
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear = Einfaches ROM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-ram16 = Einfaches ROM mit 16 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame = SuperGame-Bänke
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram16 = SuperGame mit 16 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram32 = SuperGame mit 32 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-exrom = SuperGame mit zusätzlicher ROM-Bank
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-bankset = Bankset mit einfachem ROM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-bankset = Bankset SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-activision = Activision-Bänke
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-absolute = Absolute-Bänke

## PC Engine card file order dialog (#542).

# Context: Title of the dialog asking which way round a PC Engine game file was copied; $title is the game's title. Room: one line.
dialog-pce-order-title = Welche Reihenfolge hat die Datei von { $title }?
# Context: Body of that dialog, in plain words for a player. Room: four lines.
dialog-pce-order-body = Diese Spieldatei kann auf zwei Arten von ihrer Karte kopiert worden sein, und die Datei sagt nicht, welche. Wähle eine, um das Spiel zu starten. Bei schwarzem Bildschirm oder Bildsalat ändere die Dateireihenfolge in den Spieleinstellungen.
# Context: Primary button of that dialog, the usual file order. Room: ~28 characters.
dialog-pce-order-standard = Standard (die meisten)
# Context: Second button of that dialog, the flipped file order. Room: ~36 characters.
dialog-pce-order-flipped = Gespiegelt (manche US-Kopien)

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Title of the dialog asking which kind of Atari 5200 cartridge a file is; $title is the game's title. Room: one line.
dialog-a5200-type-title = Modultyp für { $title } wählen
# Context: Body of the Atari 5200 cartridge type dialog. Room: three lines.
dialog-a5200-type-body = Diese Datei passt zu zwei Modultypen. Wenn das Spiel nicht startet oder falsch aussieht, ändere den Typ in seinen Einstellungen.
# Context: Atari 5200 cartridge type; $size is in KB. Room: ~32 characters.
dialog-a5200-type-plain = { $size } KB
# Context: Atari 5200 cartridge type: a board with one memory chip; $size is in KB. Room: ~32 characters.
dialog-a5200-type-one-chip = { $size } KB, ein Chip
# Context: Atari 5200 cartridge type: a board with two memory chips; $size is in KB. Room: ~32 characters.
dialog-a5200-type-two-chip = { $size } KB, zwei Chips
# Context: Atari 5200 cartridge type made for the game Bounty Bob (a game name, not translated). Room: ~32 characters.
dialog-a5200-type-bounty-bob = Bounty Bob
# Context: The second arrangement of the Bounty Bob cartridge type. Room: ~32 characters.
dialog-a5200-type-bounty-bob-alt = Bounty Bob (andere Reihenfolge)
# Context: Atari 5200 cartridge type for large modern cartridges; Super Cart is a product name, $size is in KB. Room: ~32 characters.
dialog-a5200-type-super-cart = Super Cart { $size } KB
