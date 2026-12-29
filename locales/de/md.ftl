# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = Region
    .help = Die Konsole, auf der das Spiel läuft. Automatisch liest sie aus dem Spiel und bevorzugt USA, dann Japan, dann Europa, wenn das Spiel mehrere erlaubt. Europa läuft mit 50 Hz, die anderen mit 60 Hz.
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = Automatisch
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = Automatisch (Japan)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = Automatisch (USA)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = Automatisch (Europa)
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = Japan
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = USA
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = Europa

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = Konsolenplatine
    .help = Legt fest, ob Spiele eine japanische oder eine Exportkonsole sehen. Nur für eine Kombination ändern, die Region nicht bietet, etwa eine japanische Konsole mit 50 Hz, die kein Mega CD hat.
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = Wie die Region
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = Export
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = Japanisch

# Context: Mega Drive General tab, the clock of the main processor (an enhancement). "Strict video" is the option of that name. Room: ~24 characters.
option-md-m68k-clock = 68000-Taktfaktor
    .help = Lässt den Hauptprozessor des Mega Drive schneller laufen als echte Hardware. Kann Ruckler in vollen Szenen beseitigen. Bild und Ton behalten ihr echtes Tempo. Nicht originalgetreu; manche Spiele können sich falsch verhalten. Nur für Mega-Drive-Module: ohne Wirkung bei „Strenges Video“ sowie bei Spielen für Mega CD und 32X.
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-100 = 100 % (Hardware)
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-150 = 150 %
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-200 = 200 %

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = Slot { $slot } wurde auf einer anderen Konsole gespeichert. Wähle die Region und die Konsoleneinstellungen, mit denen er gespeichert wurde, und starte das Spiel neu.

## Mega CD BIOS.

# Context: Game settings, General tab: the BIOS of a Mega CD game on an American console. Room: ~32 characters.
option-mega-cd-usa = BIOS des Mega CD · USA
    .help = Das BIOS, mit dem dieses Spiel startet. Solange keines gewählt ist, gilt das aus den Mega CD-Einstellungen für alle Spiele.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a European console. Room: ~32 characters.
option-mega-cd-europe = BIOS des Mega CD · Europa
    .help = Das BIOS, mit dem dieses Spiel startet. Solange keines gewählt ist, gilt das aus den Mega CD-Einstellungen für alle Spiele.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a Japanese console. Room: ~32 characters.
option-mega-cd-japan = BIOS des Mega CD · Japan
    .help = Das BIOS, mit dem dieses Spiel startet. Solange keines gewählt ist, gilt das aus den Mega CD-Einstellungen für alle Spiele.
# Context: BIOS settings, quiet line under the first Mega CD BIOS menu: how the choice Automatic works. Room: two lines.
md-bios-rule = Automatisch nimmt für jede Region das beste verifizierte BIOS im Ordner: zuerst Model 1, dann Model 2. Andere Modelle und nicht verifizierte Dateien werden nur auf Wunsch verwendet.
# Context: Mega CD BIOS menu, the automatic choice. $image names the BIOS it picks, such as Sega CD (USA) (Rev B) · Model 1. Room: ~48 characters.
md-bios-automatic = Automatisch ({ $image })
# Context: Mega CD BIOS menu, the automatic choice when the BIOS folder has no BIOS it can pick. Room: ~48 characters.
md-bios-automatic-none = Automatisch (keines gefunden)
# Context: Mega CD BIOS menu, a file of the right size that TopEmu does not recognise. $file is its name, $hash the start of its SHA-1. Room: ~48 characters.
md-bios-unverified = Nicht verifiziert · { $file } · SHA-1 { $hash }
# Context: Mega CD BIOS menu, a game's chosen BIOS that is no longer in the folder. $hash is the start of its SHA-1. Room: ~48 characters.
md-bios-missing = Fehlt · SHA-1 { $hash }
# Context: Mega CD BIOS menu of a game: the file chosen for all games cannot be used. $file is its name. Room: ~48 characters.
md-bios-unusable = Nicht verfügbar · { $file }
# Context: Launch error when the BIOS chosen for one game is gone. $hash is the start of its SHA-1.
md-bios-missing-for-game = Das für dieses Spiel gewählte BIOS des Mega CD (SHA-1 { $hash }) wurde nicht gefunden. Lege es wieder in den BIOS-Ordner oder wähle in den Einstellungen des Spiels ein anderes.
# Context: BIOS settings row status: files were found, but none that is picked automatically. Room: one line.
md-bios-choose = BIOS wählen · Keines kann automatisch gewählt werden
# Context: BIOS settings, accessible name of the menu of Mega CD BIOS images. $slot is the row's name. Read by screen readers only.
settings-bios-image-for = { $slot }: Version

## Moved Mega CD disc.

# Context: Launch-failure dialog, primary button when the Mega CD disc paired with a 32X cartridge is gone: looks for the disc in the library by its content. Room: ~20 characters.
md-find-disc = Danach suchen
# Context: Dialog title while the library is searched for a moved Mega CD disc.
md-find-disc-title = Disc für Mega CD wird gesucht
# Context: Progress of the search for a moved Mega CD disc. $title is the game, $image the number of the disc image being read, $images how many there are, $percent how much of this one is read. Room: one line.
md-find-disc-progress = { $title } · Disc-Image { $image } von { $images } · { $percent } %
# Context: Notice after a moved Mega CD disc is found. $files are the paths now used.
md-find-disc-found = Disc für Mega CD gefunden: { $files }

## A disc on a Mega CD whose program looks for a 32X.

# Context: Notice, the disc starts again on the 32X CD, or a dialog names the missing firmware. Mega CD, 32X and 32X CD are system names. Room: one line, ~70 characters.
md-disc-x32-detected = Diese Disc sucht ein 32X. Ab jetzt startet sie auf dem 32X CD.
# Context: Notice well into a game on the Mega CD. The quoted names are library-disc-system and library-disc-use-32x-cd. Room: two lines.
md-disc-x32-late = Diese Disc sucht auch ein 32X. Um sie damit zu spielen, wähle „32X CD nutzen“ unter „Disc-System“ in den Spieldetails.

## Mega EverDrive PRO.

# Context: Game settings, disc-first 32X CD. Label for a shared battery slot.
md-pro-battery = Gemeinsame Batterie (16 MiB)
# Context: Why the battery is shared and what write protection covers.
md-pro-battery-help = Spiele im selben Steckplatz teilen sich Spielstände. Der Schreibschutz sperrt Änderungen durch dieses Spiel.
# Context: Game settings, heading above the virtual card folder.
md-pro-sd = Virtuelle SD-Karte für Mega EverDrive PRO
# Context: Button to open the system folder picker.
md-pro-sd-choose = Ordner auswählen…
# Context: Button to remove this game’s override without deleting files.
md-pro-sd-clear = Ordnerauswahl aufheben
# Context: TOP_PRO_SD is the literal name of an environment variable.
md-pro-sd-fallback = Ohne eigene Auswahl gilt TOP_PRO_SD, sofern gesetzt.
# Context: Virtual card limits and saved state compatibility.
md-pro-sd-help = Wähle einen Ordner mit höchstens 64 Dateien und insgesamt maximal 16 MiB. Gespeicherte Zustände erfordern dieselben Dateinamen und Inhalte.
# Context: Dialog title above the path and technical error.
md-pro-sd-error = SD-Ordner konnte nicht festgelegt werden
# Context: Saved state refused. $slot is the saved state slot number.
md-pro-state-mismatch = Platz { $slot } benötigt dieselbe virtuelle SD-Karte für Mega EverDrive PRO. Stelle den ursprünglichen Ordnerinhalt wieder her, prüfe den Ordner in den Spieleinstellungen und starte das Spiel neu.
# Context: An invalid battery slot in the game settings file. Also shown in the slot menu.
md-pro-slot-invalid = Ungültiger Batterieplatz. Wähle Platz 1 bis 9.

# Context: Notice when opening the 32X CD debugger with a lighter profile.
md-32xcd-debugger-profile = Der Debugger für 32X CD erfordert das Profil „Präzise“. Wähle „Präzise“ in den Spieleinstellungen und öffne die Disc erneut.
# Context: Detail explaining the 32X CD launch refusal.
md-32xcd-strict-profile = „Strenges Video“ erfordert das Profil „Präzise“.
# Context: Launch refusal detail for a CartFX-HUR board that needs the Fastest schedule.
md-cartfx-requires-play = CartFX-HUR braucht eine Version mit dem Profil „Am schnellsten“. „Strenges Video“ muss ausgeschaltet sein.
# Context: Launch refusal for a Mega EverDrive PRO graphics accelerator.
md-pro-requires-play = Der PRO-Grafikbeschleuniger braucht eine Version mit dem Profil „Am schnellsten“. „Strenges Video“ muss ausgeschaltet sein.
# Context: Launch refusal for the live Irem M92 board on 32X.
md-m92-requires-play = Irem M92 in Echtzeit braucht eine Version mit dem 32X-Profil „Am schnellsten“. „Strenges Video“ muss ausgeschaltet sein.

# Context: Mega Drive Audio tab, the on/off switch for the console output filter. Room: ~24 characters.
option-md-board-filter = Platinenfilter
    .help = Verwendet den an der gewählten Konsole gemessenen Tiefpassfilter. Schalte ihn aus, um die ungefilterte Mischung zu hören.
# Context: Mega Drive Audio tab, console model used by the Custom mix. Room: ~24 characters.
option-md-custom-board = Filtermodell
    .help = Das benutzerdefinierte Profil übernimmt den Filter des vorherigen Mix-Profils. Beim Modellwechsel bleiben die Einstellungen für die Lautstärke erhalten.
