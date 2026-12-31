# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/errors.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Dialog line when a game file cannot be opened; $detail is the system's error text. Room: a paragraph.
error-open-game = Das Spiel konnte nicht geöffnet werden. { $detail }
# Context: Dialog line when the settings file cannot be saved; $detail is the system's error text. Room: a paragraph.
error-save-settings = Die Einstellungen konnten nicht gespeichert werden. { $detail }

## Launch-failure dialog (UX-B3): its title, buttons and notes. The lines
## below come from typed failures and are worded again on every frame, so
## a language switch reaches an open dialog.

# Context: Launch-failure dialog title; $game is the game's title. Room: one line.
error-launch-title = „{ $game }“ wurde nicht gestartet
# Context: Launch-failure dialog title when the library entry no longer names a game. Room: one line.
error-launch-title-unknown = Das Spiel wurde nicht gestartet
# Context: Launch-failure dialog, note under the reason when the disc can be started as Mega CD instead. Room: one line.
error-mega-cd-retry-note = Ein Start als Mega CD speichert es auch als System für diese Disc oder Playlist.
# Context: Launch-failure dialog button: start the refused disc as a Mega CD disc. Room: ~20 characters.
error-action-start-mega-cd = Als Mega CD starten
# Context: Launch-failure dialog button: open the game's settings at its cartridge board menu. Room: ~28 characters.
error-action-choose-board = Modulplatine wählen…
# Context: Launch-failure dialog button: open the game's settings at its cartridge system menu. Room: ~28 characters.
error-action-choose-system = Modulsystem wählen…
# Context: Launch-failure dialog button: open the BIOS settings page. Room: ~24 characters.
error-action-open-bios = BIOS-Einstellungen öffnen
# Context: Launch-failure line for one Game Gear of a linked pair; $seat is "Game Gear A" or "Game Gear B", $message the reason (already translated). Room: a paragraph.
error-seat-could-not-start = { $seat } konnte nicht starten. { $message }

## Why a game did not start: the library, the loader's preparation and the
## desktop's bookkeeping.

# Context: Launch-failure reason: the library entry has no file any more. Room: a paragraph.
error-not-in-library = Dieses Spiel ist nicht mehr in der Bibliothek. Wähle Bibliothek aktualisieren und öffne es erneut.
# Context: Launch-failure reason: the background loader could not be started. Room: a paragraph.
error-queue-failed = { -product-name } konnte das Laden dieses Spiels nicht starten. Öffne es erneut; passiert das immer wieder, starte { -product-name } neu.
# Context: Launch-failure reason: the background loader crashed. Room: a paragraph.
error-worker-stopped = Diese Datei konnte nicht geladen werden: { -product-name } hatte beim Lesen einen internen Fehler. Bitte melde ihn mit dem Diagnoseprotokoll.
# Context: Launch-failure reason: a step before the start failed. $step selects it; $path is the disc description file for attach-disc. Room: a paragraph.
error-launch-setup = { -product-name } konnte { $step ->
        [mega-cd-system] Mega CD nicht als System dieser Disc speichern
        [mega-cd-pairing] die Zuordnung zum Mega CD nicht speichern
        [attach-disc] { $path } nicht einlegen
        [megasd-firmware] die MegaSD-Firmware-Einstellung dieses Spiels nicht verwenden
       *[mdplus-pack] die MD+-Paketwahl nicht speichern
    }, daher wurde das Spiel nicht gestartet. Prüfe, ob die Spieldateien lesbar sind und der Einstellungsordner von { -product-name } beschreibbar ist, und versuche es erneut.
# Context: Launch-failure reason: settings changed during loading. Room: a paragraph.
error-settings-changed = Die Einstellungen haben sich geändert, während dieses Spiel geladen wurde, daher wurde es nicht gestartet. Öffne es erneut, um es mit den neuen Einstellungen zu starten.
# Context: Launch-failure reason: a data folder moved during loading. Room: a paragraph.
error-data-folders-changed = Ein Datenordner hat sich geändert, während dieses Spiel geladen wurde, daher wurde es nicht gestartet. Öffne es erneut.
# Context: Launch-failure reason when nothing more specific is known. Room: a paragraph.
error-could-not-start = { -product-name } konnte dieses Spiel nicht starten.
# Context: Launch-failure reason: the running game's save could not be written, so the new file was not opened; $folder is the save folder. Room: a paragraph.
error-save-kept = Der Fortschritt des laufenden Spiels konnte nicht gespeichert werden, daher läuft dieses Spiel weiter und die Datei wurde nicht geöffnet. Prüfe, ob dieser Ordner beschreibbar ist, und öffne die Datei dann erneut: { $folder }

## The file itself.

# Context: Launch-failure reason: the file is gone (the dialog offers Locate file… and Remove from library). Room: a paragraph.
error-file-missing = Die Datei ist nicht mehr vorhanden. Sie wurde vielleicht verschoben oder umbenannt.
# Context: Launch-failure reason: the system refuses to let the app read the file. Room: a paragraph.
error-permission-denied = { -product-name } darf diese Datei nicht lesen. Prüfe ihre Berechtigungen.
# Context: Launch-failure reason: a folder was opened as a game. Room: a paragraph.
error-folder = Das ist ein Ordner. Füge ihn unter Einstellungen → Spieleliste zur Bibliothek hinzu.
# Context: Launch-failure reason: any other read failure. Room: a paragraph.
error-unreadable = Die Datei konnte nicht gelesen werden.
# Context: Launch-failure reason: the file has no bytes. Room: a paragraph.
error-empty-file = Die Datei ist leer. Vielleicht wurde sie nicht fertig kopiert: Kopiere sie erneut.
# Context: Launch-failure reason: the file is not a Mega Drive cartridge. Room: a paragraph.
error-not-cartridge = Diese Datei ist kein Modul für das Mega Drive.
# Context: Launch-failure reason: the file is a console's firmware (BIOS), not a game. Room: a paragraph.
error-firmware-file = Diese Datei ist Konsolen-Firmware.
# Context: Launch-failure reason: an archive; $format is its format's name, such as ZIP or 7z. Room: a paragraph.
error-archive = Das ist ein { $format }-Archiv. { -product-name } kann dieses Format nicht öffnen: Entpacke das Modul daraus und öffne dann diese Datei.
# Context: Launch-failure reason: a Mega CD disc opened alone. Room: a paragraph.
error-mega-cd-disc = Das ist eine Disc für das Mega CD. Ein eigenständiger Start des Mega CD wird nicht unterstützt. Öffne das Begleitmodul, um einen Soundtrack zu nutzen.
# Context: Launch-failure reason: a disc description file; $format is its type, such as cue or CHD. Room: a paragraph.
error-disc-file = Das ist eine Disc-Datei ({ $format }). Ein eigenständiger Start des Mega CD wird nicht unterstützt. Öffne das Begleitmodul, um einen Soundtrack zu nutzen.
# Context: Launch-failure reason: a 32X cartridge opened as a Mega Drive one. Room: a paragraph.
error-needs-32x = Dieses Modul benötigt den 32X-Adapter. Wähle die automatische Erkennung des Modulsystems.
# Context: Launch-failure reason: another console's image; $system is that console's name. Room: a paragraph.
error-other-system = Das ist ein { $system }-Image. Diese Version führt Module für Mega Drive, 32X, Master System, Game Gear, SG-1000 und SC-3000 aus.
# Context: Launch-failure reason: the cartridge fits two systems; $first and $second are their names. Room: a paragraph.
error-ambiguous-family = Das Modul könnte für { $first } oder { $second } sein. Wähle sein Modulsystem und öffne es erneut.
# Context: Launch-failure reason: no system recognises the cartridge. Room: a paragraph.
error-unidentified = { -product-name } konnte dieses Modul nicht erkennen. Wenn du weißt, für welches System es ist, wähle sein Modulsystem und öffne es erneut.
# Context: Launch-failure reason: the battery save file is the wrong size; $path is that file. Room: a paragraph.
error-battery-size = Der Batteriespeicher passt nicht zu diesem Modul. Verschiebe { $path }, um ohne ihn zu starten.
# Context: Launch-failure reason: the game's save file is the wrong size; $path is that file. Button: error-action-start-without. Room: a paragraph.
error-unfit-save = Die Speicherdatei { $path } hat die falsche Größe für dieses Spiel, daher wurde das Spiel nicht gestartet. Ohne sie startet das Spiel ohne Speicherdaten, und die Datei bleibt, wie sie ist.
# Context: Launch-failure reason: the SVP internal ROM file chosen cannot be used; $path is that file. Room: a paragraph.
error-svp-irom-file = Das 2.048 Byte große interne SVP-ROM unter { $path } konnte nicht verwendet werden. Wähle die Datei unter Einstellungen → BIOS.

## The cartridge loader's refusals. $feature names what the header leaves
## open: serial-eeprom, extended-mapper, known-unresolved or another board.

# Context: Launch-failure reason: a ROM too large for the widest supported mapper. Room: a paragraph.
error-board-wide-ssf-capacity = Dieses ROM überschreitet die Kapazität von 128 MiB des Wide-SSF-Kompatibilitätsmappers.
# Context: Launch-failure reason: a ROM larger than any board this build has. Room: a paragraph.
error-board-large-image = Dieses Modul nutzt mehr als 32 MiB ROM, mehr als die Standardmapper abdecken. Diese Version hat keine passende Modulplatine und kann dieses Spiel daher nicht starten. So große Images sind meist für den eigenen Mapper eines Flash-Moduls gedacht. Bitte melde die Datei, damit dieser Mapper ergänzt werden kann.
# Context: Launch-failure reason: the cartridge needs a board this build lacks; $feature selects what it uses. Room: a paragraph.
error-board-unsupported = Dieses Modul nutzt { $feature ->
        [serial-eeprom] einen seriellen EEPROM-Speicherchip (eine T-5740-Platine)
        [extended-mapper] einen erweiterten Bank-Switching-Mapper (SSF)
        [large-image] mehr als 32 MiB ROM, mehr als die Standardmapper abdecken
        [wide-ssf] mehr als 128 MiB ROM
       *[known-unresolved] eine bekannte, ungelöste Platine
    }. Diese Version hat keine passende Modulplatine und kann dieses Spiel daher nicht starten.
# Context: Launch-failure reason: the player must choose a board in the game's settings (a button opens them); $feature selects what the cartridge uses. Room: a paragraph.
error-board-needs-profile = Dieses Modul nutzt { $feature ->
        [serial-eeprom] einen seriellen EEPROM-Speicherchip (eine T-5740-Platine)
        [large-image] mehr als 32 MiB ROM, mehr als die Standardmapper abdecken
        [wide-ssf] mehr als 128 MiB ROM
        [known-unresolved] eine bekannte, ungelöste Platine
       *[extended-mapper] einen erweiterten Bank-Switching-Mapper (SSF)
    }, den sein Header nicht vollständig beschreibt, und der Lader braucht ein Platinenprofil. Wähle eine Modulplatine in den Einstellungen dieses Spiels.
# Context: Launch-failure reason: Virtua Racing's SVP internal ROM is needed. Room: a paragraph.
error-svp-irom = Mit den aktuellen Einstellungen braucht dieses Modul sein 2.048 Byte großes internes SVP-ROM. Wähle die Datei unter Einstellungen → BIOS.
# Context: Launch-failure reason: a damaged SMD or MDX copier image. Room: a paragraph.
error-image-container = Die Datei sieht wie ein Kopierer-Image (SMD oder MDX) aus, ihr Inhalt ist aber beschädigt. Versuche eine andere Kopie des Spiels.
# Context: Launch-failure reason: one part of a split copier image. Room: a paragraph.
error-image-part-chain = Das ist ein Teil eines aufgeteilten Kopierer-Images. Diese Version öffnet ein Spiel nur aus einer einzelnen Datei und kann aufgeteilte Images daher nicht starten: Nutze eine Kopie des Spiels in einer Datei.
# Context: Launch-failure reason: out of memory. Room: a paragraph.
error-image-allocation = Es war nicht genug Speicher frei, um diese Datei zu laden.
# Context: Launch-failure reason: the saved game does not fit the cartridge's save memory; $path is the save file. Room: a paragraph.
error-save-length = Der Spielstand dieses Moduls passt nicht in seinen Speicher, daher wurde das Spiel nicht gestartet. Um ohne ihn zu starten, verschiebe diese Datei an einen anderen Ort: { $path }
# Context: Message when the game's own saves stop reaching their file, because the player loaded a state with other save data. Room: a paragraph.
save-detached-loaded = Der geladene Zustand enthält andere Speicherdaten. Was du im Spiel selbst speicherst, kommt daher nicht mehr in die Speicherdatei. Die Datei behält, was vor dem Laden gespeichert wurde. Um die jetzigen Speicherdaten in die Datei zu schreiben, wähle „Diese Speicherdaten behalten“ im Menü „Spiel“. Um zur Datei zurückzukehren, starte das Spiel neu.
# Context: Message when the game's own saves stop reaching their file, because another running game has the save file open. Room: a paragraph.
save-detached-locked = Ein anderes laufendes Spiel benutzt diese Speicherdatei. Was du im Spiel selbst speicherst, kommt daher nicht mehr hinein. Speichere einen Zustand, um neuen Fortschritt zu behalten. Um die Datei zu benutzen, schließe das andere Spiel und starte dieses neu.
# Context: Message when the game's own saves stop reaching their file, because another program changed the save file during the game. Room: a paragraph.
save-detached-replaced = Ein anderes Programm hat die Speicherdatei geändert. Was du im Spiel selbst speicherst, kommt daher nicht mehr hinein. Um die jetzigen Speicherdaten in die Datei zu schreiben, wähle „Diese Speicherdaten behalten“ im Menü „Spiel“. Um die geänderte Datei zu benutzen, starte das Spiel neu.
# Context: Message when the game's own saves stop reaching their file, because the game started without a save file of the wrong size or format. Room: a paragraph.
save-detached-unfit = Die Speicherdatei hat die falsche Größe oder das falsche Format für dieses Spiel. Sie bleibt, wie sie war, und was du im Spiel selbst speicherst, kommt nicht hinein. Um die jetzigen Speicherdaten in die Datei zu schreiben, wähle „Diese Speicherdaten behalten“ im Menü „Spiel“. Eine Kopie der alten Datei bleibt erhalten.
# Context: Message after the player chose “Keep these saves” (shell-menu-keep-saves). Room: one line.
save-keep-done = Die Speicherdaten des Spiels kommen wieder in ihre Datei
# Context: Message: “Keep these saves” (shell-menu-keep-saves) was not possible, for example while a movie plays. Room: a paragraph.
save-keep-refused = Diese Speicherdaten konnten nicht in ihre Datei übernommen werden. Speichere einen Zustand, um neuen Fortschritt zu behalten.
# Context: Launch-failure reason: the chosen board is too small; $bytes and $capacity are byte counts written as plain digits. Room: a paragraph.
error-image-too-large = Dieses Modul hat { $bytes } Byte, die gewählte Platine kann aber nur { $capacity } Byte adressieren. Wähle in den Einstellungen dieses Spiels eine größere Platine.
# Context: Launch-failure reason: the chosen board needs a header that declares SRAM. The quoted text is the board's name in the board menu. Room: a paragraph.
error-board-mismatch = Die Modulplatine passt nicht zu diesem Modul: "SRAM at the header's range" braucht einen Header, der SRAM angibt. Wähle in den Einstellungen dieses Spiels eine andere Platine.
# Context: Launch-failure reason: the console profile has no cartridge slot. Room: a paragraph.
error-no-native-interface = Dieses Konsolenprofil hat keine native Modulschnittstelle für das Mega Drive.
# Context: Launch-failure reason: the XBAND modem image is not the USA one. Room: a paragraph.
error-xband-modem-image = Das Modem-Image muss XBAND (USA) sein.
# Context: Launch-failure reason: the game paired with XBAND uses an unsupported board. Room: a paragraph.
error-xband-game-board = Das am XBAND eingesteckte Spiel muss eine unterstützte lineare Platine für das Mega Drive nutzen.
# Context: Launch-failure reason: the emulated console could not be built from the settings. Room: a paragraph.
error-machine-setup = Die Konsole konnte mit den aktuellen Einstellungen nicht eingerichtet werden. Prüfe Einstellungen → Maschine und Eingabe oder setze sie auf die Standardwerte zurück.

## 32X CD firmware. $slot is a BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: a 32X CD firmware file is missing; $slot names it. Room: a paragraph.
error-x32cd-firmware-missing = Wähle { $slot } unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen 32X CD firmware file is unusable; $slot names it. Room: a paragraph.
error-x32cd-firmware-invalid = 32X CD konnte das gewählte { $slot } nicht verwenden. Prüfe die Datei unter Einstellungen → BIOS.
# Context: Launch-failure reason: a Japanese console board at 50 Hz has no Mega CD. Names the options Region and Console board and its choice Match the region. Room: a paragraph.
error-x32cd-unsupported-board = Für die japanische Platine mit 50 Hz gibt es kein Mega CD, daher kann 32X CD nicht starten. Wähle unter Einstellungen → Allgemein eine andere Region oder stelle Konsolenplatine auf Wie die Region.
# Context: Launch-failure reason: the Mega CD BIOS is for another region. $actual is the BIOS's region and $expected the console's: japan, usa or europe. Room: a paragraph.
error-x32cd-region-mismatch = Das BIOS des Mega CD ist für { $actual ->
        [japan] Japan
        [usa] die USA
       *[europe] Europa
    }. Wähle unter Einstellungen → BIOS ein BIOS für { $expected ->
        [japan] Japan
        [usa] die USA
       *[europe] Europa
    }.

## Game Boy / Game Boy Color firmware.

# Context: Launch-failure reason: Official boot ROM mode is selected, and the official boot ROM for $role was not found. $fallback is open or handover. Room: a paragraph.
error-gb-firmware-missing = { $fallback ->
        [open] { $role } wurde nicht gefunden. Füge das offizielle Abbild unter Einstellungen → BIOS hinzu oder stelle Boot-ROM auf Automatisch für das offene Boot-ROM.
       *[handover] { $role } wurde nicht gefunden. Füge das offizielle Abbild unter Einstellungen → BIOS hinzu oder stelle Boot-ROM auf Automatisch, um ohne Abbild zu spielen.
    }
# Context: Launch-failure reason: chosen Game Boy boot ROM has the wrong byte count; $role names it, $expected and $found are plain numbers. Room: a paragraph.
error-gb-firmware-wrong-length = Die für { $role } gewählte Datei hat { $found } Bytes, benötigt werden { $expected } Bytes. Wähle das passende Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Game Boy boot ROM SHA-1 is not in the catalogue; $role names it. Room: a paragraph.
error-gb-firmware-unknown = Die für { $role } gewählte Datei stimmt mit keinem bekannten SHA-1 überein. Wähle ein geprüftes Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen file belongs to another Game Boy boot ROM role; $role is expected, $found is actual. Room: a paragraph.
error-gb-firmware-wrong-role = Diese Datei ist { $found }, nicht { $role }. Wähle das passende Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: user chose Official boot ROM mode, but the selected file is the project open boot ROM; $role names it. Room: a paragraph.
error-gb-firmware-open-not-official = Die für { $role } gewählte Datei ist das offene Boot-ROM, aber der offizielle Modus ist aktiv. Wähle ein offizielles Abbild unter Einstellungen → BIOS oder stelle auf Automatisch.
# Context: Launch-failure reason: chosen Game Boy boot ROM file could not be read; $role names it, $detail is the OS error. Room: a paragraph.
error-gb-firmware-unreadable = { -product-name } konnte { $role } nicht lesen. Prüfe die Datei unter Einstellungen → BIOS. { $detail }

## Atari Lynx boot ROM firmware.

# Context: Launch-failure reason: stock Atari Lynx cartridge opened without a verified 512-byte boot ROM; $slot names it. Room: a paragraph.
error-lynx-firmware-missing = { $slot } wurde nicht gefunden. Wählen Sie das verifizierte 512-Byte-Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-lynx-firmware-wrong-length = Die für { $slot } gewählte Datei hat { $found } Bytes, aber { $expected } Bytes sind erforderlich. Wählen Sie das passende Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM SHA-1 is not in the catalogue; $slot names it. Room: a paragraph.
error-lynx-firmware-unknown = Die für { $slot } gewählte Datei stimmt mit keinem bekannten SHA-1-Digest überein. Wählen Sie ein verifiziertes Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-lynx-firmware-unreadable = { -product-name } konnte { $slot } nicht lesen. Prüfen Sie die Datei unter Einstellungen → BIOS. { $detail }

## Famicom Disk System BIOS firmware. $slot is the BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: Famicom Disk System disk opened without a verified 8,192-byte BIOS ROM; $slot names it. Room: a paragraph.
error-fds-firmware-missing = { $slot } wurde nicht gefunden. Wählen Sie das verifizierte 8.192-Byte-Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-fds-firmware-wrong-size = Die für { $slot } gewählte Datei hat { $found } Bytes, aber { $expected } Bytes sind erforderlich. Wählen Sie das passende Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM SHA-256 is not verified; $slot names it. Room: a paragraph.
error-fds-firmware-unverified = Die für { $slot } gewählte Datei stimmt mit keinem verifizierten SHA-256-Digest überein. Wählen Sie ein verifiziertes Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-fds-firmware-unreadable = { -product-name } konnte { $slot } nicht lesen. Prüfen Sie die Datei unter Einstellungen → BIOS. { $detail }

## Hosted libretro cores (E3.8-2).

# Context: Error dialog when a hosted libretro core binary could not be loaded; $detail is the technical error text. Room: a paragraph.
error-libretro-load-core = { -product-name } konnte den libretro-Kern nicht laden. { $detail }
# Context: Error dialog when a hosted libretro core rejected a ROM file; $detail is the technical error text. Room: a paragraph.
error-libretro-load-game = Der libretro-Kern konnte diese Datei nicht laden. { $detail }
# Context: Error dialog when no installed libretro core supports a file's extension; $extension is without leading dot. Room: a paragraph.
error-libretro-no-core = Kein installierter libretro-Kern unterstützt .{ $extension }-Dateien. Füge einen Kern unter Einstellungen → Libretro-Kerne hinzu.
# Context: Error dialog when a hosted libretro core fails ABI or capability checks; $detail is the technical error text. Room: a paragraph.
error-libretro-core-incompatible = Dieser libretro-Kern ist nicht mit { -product-name } kompatibel. { $detail }

## Atari 7800 launch and run failures.

# Context: Launch-failure reason: an Atari 7800 game opened without the console BIOS of its TV standard; $slot names it. Room: a paragraph.
error-a7800-bios-missing = { $slot } wurde nicht gefunden. Wähle die Datei unter Einstellungen → BIOS.
# Context: Launch-failure reason: the file chosen for an Atari 7800 firmware slot is not that image; $slot names it. Room: a paragraph.
error-a7800-bios-wrong = Die für { $slot } gewählte Datei ist nicht das erwartete Abbild. Wähle unter Einstellungen → BIOS ein geprüftes.
# Context: Launch-failure reason: several files could be an Atari 7800 BIOS; $slot names the slot. Room: a paragraph.
error-a7800-bios-ambiguous = Mehrere Dateien im BIOS-Ordner könnten { $slot } sein. Wähle eine unter Einstellungen → BIOS.
# Context: Launch-failure reason: the High Score Cartridge is plugged in and its ROM is missing; $slot names the ROM. Room: a paragraph.
error-a7800-hsc-missing = { $slot } wurde nicht gefunden. Wähle die Datei unter Einstellungen → BIOS, oder stelle High Score Cartridge in den Einstellungen auf Aus.
# Context: Launch-failure reason: the file opened as an Atari 7800 game is a BIOS or High Score Cartridge ROM. Room: a paragraph.
error-a7800-firmware-image = Diese Datei ist ein Konsolen-BIOS oder das ROM des High Score Cartridge, kein Spiel.
# Context: Launch-failure reason: an Atari 7800 cartridge header is damaged or names unknown hardware. Room: a paragraph.
error-a7800-header = Der Modul-Header ist beschädigt oder nennt Hardware, die { -product-name } nicht kennt.
# Context: Launch-failure reason: an Atari 7800 cartridge uses hardware that is not emulated yet. Room: a paragraph.
error-a7800-unsupported = Dieses Modul nutzt Hardware, die { -product-name } noch nicht unterstützt.
# Context: Launch-failure reason: an Atari 7800 file has a size no supported cartridge board can hold. Room: a paragraph.
error-a7800-no-layout = Keine von { -product-name } unterstützte Modulplatine passt zu einer Datei dieser Größe.
# Context: Launch-failure reason: an Atari 7800 file's header and the cartridge database name different boards. Room: a paragraph.
error-a7800-conflict = Der Header der Datei und die Modul-Datenbank nennen verschiedene Platinen. Wähle eine im Abschnitt Modul der Spieleinstellungen.
# Context: Error shown when the Atari 7800's own BIOS rejects the cartridge and locks Atari 2600 mode. Room: a paragraph.
error-a7800-signature-refused = Das BIOS der Konsole hat dieses Modul abgelehnt und in den Modus der Atari 2600 gewechselt, daher läuft das Spiel nicht. Die Datei kann beschädigt oder unsigniert sein; nur das NTSC-BIOS prüft eine Signatur.
# Context: Error shown when a running Atari 7800 game switches the console to Atari 2600 video. Room: a paragraph.
error-a7800-2600-video = Das Spiel hat die Konsole auf das Video der Atari 2600 umgeschaltet und kann nicht als Spiel der Atari 7800 weiterlaufen.
# Context: Message when foreign code changed the floating-point mode and the session refused to go on. Room: a paragraph.
error-float-mode = Ein anderes Programm oder ein Treiber hat geändert, wie diese App rechnet. Das Spiel wurde angehalten, bevor Fehler entstehen. Du kannst zurückspulen oder einen Spielstand laden. Wenn es wieder passiert, starte { -product-name } neu.

## PC Engine CD.

# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-japan-only = Diese CD-Ausstattung gibt es nur für die japanische PC Engine. Stelle die Konsole auf PC Engine oder Auto.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-super-japan-only = Das Super-CD-ROM²-Gerät gab es nur für die japanische PC Engine. Wähle für eine TurboGrafx-16 das Laufwerk Duo oder TurboGrafx-CD.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-lt-japan-only = Die PC Engine LT ist eine japanische Konsole. Stelle die Konsole auf PC Engine oder Auto.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-duo-supergrafx = Es gibt keine Duo mit SuperGrafx-Hardware. Wähle ein anderes Laufwerk oder eine andere Konsole.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-duo-needs-super-cd = Die Arcade Card Duo braucht ein Super-CD-ROM²-Gerät oder eine Duo. Ändere das Laufwerk oder nutze die Arcade Card Pro.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-turbografx = Die Games-Express-Karten funktionieren nicht mit dem TurboGrafx-CD. Nutze Super CD-ROM² oder eine Duo.
# Context: Launch-failure reason: the needed PC Engine CD boot card has no file; $card names it. Room: a paragraph.
pce-cd-card-missing = { $card } ist nicht unter deinen BIOS-Dateien. Füge sie unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the chosen boot card file cannot be used; $card names the card, $reason says what is wrong. Room: a paragraph.
pce-cd-card-invalid = Die für { $card } gewählte Datei kann nicht verwendet werden. { $reason }
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-slot-occupied = Die Arcade Card braucht den Kartenschacht, der schon belegt ist.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-start-failed = Die PC-Engine-CD konnte mit dieser Ausstattung nicht gestartet werden.
# Context: Launch-failure reason: a Games Express card was chosen for a disc of another publisher. Room: a paragraph.
pce-cd-gex-other-disc = Diese Disc ist keine Games-Express-Disc. Stelle die CD-System Card auf Auto.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-conflicting-disc = Diese Disc enthält Games-Express- und lizenzierte Startdaten, deshalb kann keine Games-Express-Karte dafür gewählt werden.
# Context: Note in the hardware summary of a started PC Engine CD when the Tennokoe 2 setting is ignored. Room: one line.
pce-cd-tennokoe-unplugged = Tennokoe 2 ist abgesteckt: Das CD-Gerät belegt seinen Anschluss.
# Context: Short notice after a PC Engine save memory was written to a file.
pce-save-exported = Speicherstand exportiert
# Context: Short notice after a PC Engine save memory was replaced by a file.
pce-save-imported = Speicherstand importiert
# Context: Error when a PC Engine save memory cannot take an imported file. Room: a paragraph.
pce-save-import-refused = Der Speicher wurde nicht ersetzt. Nach dem Laden eines Spielstands oder wenn ein anderes Programm die Datei geändert hat, starte zuerst das Spiel neu.
# Context: Error when a save memory import is refused because Hardcore or integrity mode is on.
pce-save-import-integrity = Im Hardcore-Modus kann kein Speicher importiert werden.
# Context: Error when a save memory is exported over the file the running game writes.
pce-save-export-live = In diese Datei speichert das laufende Spiel. Wähle einen anderen Namen oder Ordner.
# Context: Error when an imported save file has the wrong length; $expected and $actual are byte counts.
pce-save-wrong-size = Die Datei hat { $actual } Bytes; dieser Speicher hat { $expected } Bytes.
# Context: Short notice after card strips were sent to the e-Reader; $count is the number of strips.
ereader-card-queued = { $count ->
    [one] Kartenstreifen bereit. Lies ihn im e-Reader ein.
   *[other] { $count } Kartenstreifen bereit. Lies sie im e-Reader der Reihe nach ein.
    }
# Context: Error when the chosen file is not an e-Reader card image.
ereader-card-invalid = Das ist keine verwendbare e-Reader-Kartendatei.
# Context: Error when the running session does not accept a card.
ereader-card-refused = Die Karte wurde nicht eingelesen. Im Hardcore-Modus und während eines Films können keine Karten eingelesen werden.
# Context: Error when the e-Reader has no room for more card strips.
ereader-card-queue-full = Im e-Reader warten schon so viele Streifen wie möglich. Lies zuerst einige davon ein.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Launch-failure reason: an Atari 5200 game needs the console's BIOS and none was found; $slot names it. Room: a paragraph.
error-a5200-bios-missing = { $slot } wurde nicht gefunden. Wähle deine Kopie unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen Atari 5200 BIOS file cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-a5200-bios-unusable = { -product-name } konnte { $slot } nicht verwenden. Prüfe die Datei unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: an incomplete Atari 5200 .car file. Room: a paragraph.
error-a5200-cart-truncated = Diese Datei ist unvollständig. Besorge eine vollständige Kopie des Spiels.
# Context: Launch-failure reason: the cartridge type saved for this game does not match the file. Auto is the menu choice. Room: a paragraph.
error-a5200-cart-wrong-choice = Der für dieses Spiel gewählte Modultyp passt nicht zur Datei. Stelle in den Einstellungen des Spiels den Modultyp auf Auto.
# Context: Launch-failure reason: the file is not the size of any Atari 5200 cartridge; $bytes is the size in bytes as plain digits. Room: a paragraph.
error-a5200-cart-size = Diese Datei ist { $bytes } Byte groß. Das ist keine Größe eines Atari 5200-Moduls.
# Context: Cartridge page status: the file fits two kinds of cartridge and none is chosen yet. Room: a paragraph.
error-a5200-cart-ambiguous = Diese Datei passt zu zwei Modultypen. Wähle den Modultyp in den Einstellungen des Spiels.

## Game Boy Advance BIOS failures.

# Context: Launch failure: the Game Boy Advance BIOS dump was asked for but not found; $slot is the BIOS slot name. Room: two lines.
error-gba-bios-missing = { $slot } wurde nicht gefunden. Wählen Sie Ihren 16-KiB-Dump unter Einstellungen → BIOS oder stellen Sie BIOS auf Automatisch oder Offenes BIOS.
# Context: Launch failure: the BIOS file has the wrong size; $slot is the slot name, $found and $expected are byte counts. Room: two lines.
error-gba-bios-wrong-length = Die für { $slot } gewählte Datei hat { $found } Bytes, aber { $expected } Bytes sind erforderlich. Wählen Sie das passende Abbild unter Einstellungen → BIOS.
# Context: Launch failure: the BIOS file is not a known dump; $slot is the slot name. Room: two lines.
error-gba-bios-unknown = Die für { $slot } gewählte Datei stimmt mit keinem bekannten SHA-1-Digest überein. Wählen Sie ein verifiziertes Abbild unter Einstellungen → BIOS.
# Context: Launch failure: the BIOS file could not be read; $slot is the slot name, $detail the system's error text. Room: two lines.
error-gba-bios-unreadable = { -product-name } konnte { $slot } nicht lesen. Prüfen Sie die Datei unter Einstellungen → BIOS. { $detail }
# Context: Under a GBA cheat in the cheats panel: how many code lines it has.
cheats-gba-lines = { $count ->
    [one] { $count } Zeile
   *[other] { $count } Zeilen
    }
# Context: Under a GBA cheat: a line of its code list that does nothing; $note is English text from the decoder.
cheats-gba-note = Zeile { $line }: { $note }
# Context: Error when a GBA cheat list cannot be installed; $reason completes the sentence.
cheats-gba-refused = Die Codes wurden nicht angewendet: { $reason }
# Context: Reason completing cheats-gba-refused.
cheats-gba-too-many = zu viele Codes sind aktiviert.
# Context: Reason completing cheats-gba-refused.
cheats-gba-session = die laufende Sitzung nimmt keine Cheats an (Hardcore-Modus oder ein Film).

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Launch-failure reason: no Jaguar boot ROM. Room: a paragraph.
jaguar-need-boot = Das Jaguar-Boot-ROM wurde nicht gefunden. Wähle es unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen boot ROM file does not match the Boot ROM setting. Room: a paragraph.
jaguar-wrong-boot = Die unter Einstellungen → BIOS für das Jaguar-Boot-ROM gewählte Datei passt nicht zur Einstellung Boot-ROM. Wähle dort ein passendes geprüftes Abbild oder drücke Ordner nutzen, damit automatisch eines gesucht wird.
# Context: Launch-failure reason: no Jaguar DSP wave table ROM. Room: a paragraph.
jaguar-need-wave = Das Wellenform-ROM des Jaguar-DSP wurde nicht gefunden. Wähle es unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen DSP wave ROM file is another image. Room: a paragraph.
jaguar-wrong-wave = Die für das Wellenform-ROM des Jaguar-DSP gewählte Datei ist nicht das erwartete Abbild. Wähle unter Einstellungen → BIOS ein geprüftes.
# Context: Launch-failure reason: no Jaguar CD BIOS. Room: a paragraph.
jaguar-need-cd-bios = Das BIOS des Jaguar CD wurde nicht gefunden. Wähle es unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen Jaguar CD BIOS file does not match the CD BIOS setting. Room: a paragraph.
jaguar-wrong-cd-bios = Die für das BIOS des Jaguar CD gewählte Datei passt nicht zur Einstellung CD-BIOS. Wähle unter Einstellungen → BIOS ein geprüftes Abbild.
# Context: Launch-failure reason: a developer boot ROM was combined with the retail CD BIOS. Room: a paragraph.
jaguar-need-developer-bios = Das gewählte Boot-ROM braucht das Entwickler-CD-BIOS. Stelle in den Einstellungen dieses Spiels CD-BIOS auf Entwickler oder wähle ein anderes Boot-ROM.
# Context: Status line naming the running console: console name, TV standard, boot ROM. Room: one line.
jaguar-board-full = { $console } · { $region } · { $boot }
# Context: Launch-failure reason and settings line: the file is not a Jaguar cartridge image. Room: a paragraph.
jaguar-cartridge-invalid = Diese Datei ist kein verwendbares Jaguar-Modulabbild.
# Context: Game settings, cartridge line; $size is a whole number of megabytes. Room: ~32 characters.
jaguar-cartridge-size = { $size }-MB-Modul
# Context: Error when a file is chosen for a Jaguar BIOS slot it does not fit; $role is the slot name. Room: a paragraph.
jaguar-bios-invalid = Diese Datei kann nicht als { $role } verwendet werden.
# Context: Launch-failure reason: a firmware file could not be read; $role is the slot name. Room: a paragraph.
jaguar-bios-unreadable = { -product-name } konnte { $role } nicht lesen. Prüfe die Datei unter Einstellungen → BIOS.
# Context: Error: the chosen path is a folder or a device, not a file. Room: a paragraph.
jaguar-bios-not-a-file = Der gewählte Pfad ist keine Datei.
# Context: BIOS settings row, description of the console boot ROM. Room: one line.
jaguar-bios-boot-detail = Boot-ROM der Konsole, 128 KiB: Series K, Model M oder ein Stubulator. Steht Boot-ROM auf Automatisch und ist keine Datei gewählt oder gefunden, starten Module mit dem Boot-ROM von TopEmu, außer im Hardcore-Modus.
# Context: BIOS settings row, description of the DSP wave table ROM. Room: one line.
jaguar-bios-wave-detail = Wellenform-ROM des DSP, 4 KiB, zum Start jedes Jaguar-Spiels nötig.
# Context: BIOS settings row, description of the retail Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-detail = BIOS des Serien-CD-Laufwerks, 256 KiB, für Jaguar-CD-Spiele nötig.
# Context: BIOS settings row, description of the developer Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-developer-detail = BIOS des Entwickler-CD-Laufwerks, 256 KiB; genutzt, wenn CD-BIOS auf Entwickler steht.
# Context: BIOS settings row, description of the Memory Track cartridge image. Room: one line.
jaguar-bios-memory-track-detail = Programm des Speichermoduls Memory Track. Optional, vom Jaguar CD genutzt.
# Context: BIOS settings row status: an optional file that was not chosen. Room: ~28 characters.
jaguar-bios-optional = Optional · keine gewählt
# Context: BIOS settings row status: a required file that was not found. Room: ~28 characters.
jaguar-bios-not-found = Fehlt
# Context: Launch-failure reason: the disc image lost its session layout. Room: a paragraph.
jaguar-disc-flattened = Dieses Abbild enthält die zwei Sitzungen einer Jaguar-CD nicht, daher kann die Konsole es nicht starten. Bei einem abgeflachten CHD passiert das; nutze den CUE/BIN-Dump, aus dem es erstellt wurde.
# Context: Launch-failure reason: the session layout of the disc image is ambiguous. Room: a paragraph.
jaguar-disc-ambiguous = Die Sitzungsaufteilung dieses Abbilds ist mehrdeutig. Nutze einen CUE/BIN-Dump, der die Sitzungen kennzeichnet.
# Context: Launch-failure reason: the session layout of the disc image contradicts its tracks. Room: a paragraph.
jaguar-disc-contradictory = Die Sitzungsaufteilung dieses Abbilds widerspricht seinen Tracks. Nutze einen geprüften Dump der Disc.
# Context: Appended to the launch failure of a disc that looks like a plain audio CD. Room: a paragraph.
jaguar-disc-flattened-hint = Falls dies ein Jaguar-CD-Spiel ist, hat das Abbild seine Sitzungsaufteilung verloren (abgeflachtes CHD); nutze den CUE/BIN-Dump.
# Context: System name in launch messages, saved games and the library. A product name.
jaguar-console = Jaguar
# Context: System name for a Jaguar with the CD unit. A product name.
jaguar-cd-console = Jaguar CD
# Context: Name of the console's own controller in the controller settings.
jaguar-standard-pad = Jaguar-Controller
# Context: Jaguar controller port device list: nothing is plugged in. Room: one line.
jaguar-port-empty = Nichts angeschlossen
# Context: Jaguar controller port device list: four-player adapter. Room: one line.
jaguar-team-tap = Team Tap
# Context: Jaguar controller port device list: spinner controller. Room: one line.
jaguar-rotary = Drehregler-Controller
# Context: Jaguar controller port device list: spinner controller that games can detect. Room: one line.
jaguar-rotary-identified = Drehregler-Controller (erkennbar)
# Context: Jaguar controller port device list: Atari ST computer mouse with its adapter. Room: one line.
jaguar-mouse-st = Atari-ST-Maus
# Context: Jaguar controller port device list: Amiga computer mouse with its adapter. Room: one line.
jaguar-mouse-amiga = Amiga-Maus
# Context: Jaguar controller port device list: Amiga computer mouse plugged into an Atari ST mouse adapter. Room: one line.
jaguar-mouse-amiga-st-adapter = Amiga-Maus am ST-Adapter
# Context: Command-line usage printed when the Jaguar options are wrong. Keep every option name as it is.
-jaguar-launch-options = topemu --jaguar --console DATEI --wave DATEI [--cart DATEI] [--boot k|m|stub93|stub94|open|topemu] [--cd DATEI] [--cd-eeprom DATEI] [--memory-track atmel|amd] [--cd-boot retail|developer] [--region ntsc|pal] [--cd-speed native|1x|2x] [--clock-scale 1/1|5/4] [--idle-loop-skip off|on] [--sideload DATEI --sideload-ready 0xPC]
# Context: Jaguar cartridge and CD command-line help. Keep the profile keys literal. The exact-only form is for builds without Fastest.
jaguar-launch-usage = { -jaguar-launch-options } [--execution-profile exact|fast]
    .exact-only = { -jaguar-launch-options } [--execution-profile exact]
# Context: Launch error. $role is the file's purpose, $path its location and $error the system's reason.
jaguar-launch-read = { $role } konnte nicht aus { $path } gelesen werden. { $error }
# Context: Launch error when the chosen console and expansion ROMs do not belong together. All three values are names.
jaguar-firmware-pairing = { $profile } kann die Konsolen-Firmware { $console } nicht mit der Erweiterung { $expansion } verwenden.
# Context: First sentence of the two firmware errors below. $role is the ROM's purpose, $image its name, $length its size.
jaguar-firmware-expected = { $profile } benötigt { $role } ({ $image }, { $length } Bytes)
# Context: Launch error when a required ROM was not chosen. $expected is the sentence above.
jaguar-firmware-missing = { $expected }. Das Abbild wurde nicht angegeben.
# Context: Launch error when a ROM file is not the expected one. $expected is the sentence above, $hash a SHA-1.
jaguar-firmware-mismatch = { $expected }. Das angegebene Abbild hat { $length } Bytes und SHA-1 { $hash }.
# Context: Launch error for every other reason. $error is a technical text in English.
jaguar-start-failed = Jaguar konnte nicht gestartet werden. { $error }
# Context: Launch error when the CD unit's EEPROM file has the wrong size.
jaguar-cd-eeprom-size = Das EEPROM-Abbild des Jaguar CD muss genau 128 Bytes groß sein.
# Context: Launch error for a fixed CD speed. Names the option CD data speed and its value Guest-controlled.
jaguar-cd-speed-unqualified = Eine feste CD-Geschwindigkeit setzt eine dafür geprüfte Jaguar-CD-Firmware voraus. Stelle CD-Datenrate auf Vom Spiel gesteuert, um fortzufahren.
# Context: Message when a saved state does not fit the running game, on any system without its own message. $slot is the slot number. Room: a sentence.
state-machine-mismatch = Slot { $slot } passt nicht zu diesem Spiel, wie es jetzt läuft. Er wurde mit einer anderen Spielversion, anderen Maschineneinstellungen oder einer früheren Version von TopEmu gespeichert.
# Context: Message when a saved state belongs to another machine setup. $slot is the slot number.
jaguar-state-machine-mismatch = Slot { $slot } braucht Jaguar-Platine, Firmware, Medium und Maschineneinstellungen wie beim Speichern.
# Context: Message when a saved state needs other save files. EEPROM and Memory Track are save devices.
jaguar-state-save-mismatch = Slot { $slot } braucht die EEPROM- und Memory-Track-Abbilder vom Beginn der ursprünglichen Sitzung.
# Context: Message when a saved state cannot be read. $slot is the slot number.
jaguar-state-invalid = Slot { $slot } konnte nicht geladen werden: Der Jaguar-Zustand ist ungültig oder beschädigt.
# Context: Reason why a verified run cannot start: the CD data speed option is changed.
jaguar-claim-cd-speed = Integritätsnachweise setzen voraus, dass das Spiel die CD-Datenrate steuert.
# Context: Reason why a verified run cannot start: the console clock option is changed.
jaguar-claim-clock-scale = Integritätsnachweise setzen den Originaltakt des Jaguar voraus.
# Context: Reason why a verified run cannot start: the idle-loop skip option is on.
jaguar-claim-idle-loop = Integritätsnachweise setzen voraus, dass das Überspringen der Leerlaufschleife beim Jaguar aus ist.
# Context: Reason why a verified run cannot start with this firmware and game.
jaguar-claim-unqualified = Diese Kombination aus Jaguar-Firmware und Disc oder Modul ist für Integritätsnachweise noch nicht geprüft.

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Window and library label of a session running an uploaded homebrew program; $console is the console name. Room: one line.
jaguar-sideload-session = { $console } · Entwicklungsprogramm
# Context: Launch-failure reason: RetroAchievements Hardcore mode is on. "Hardcore" is that service's mode name. Room: a paragraph.
jaguar-sideload-integrity = Ein Entwicklungsprogramm kann im Hardcore-Modus von RetroAchievements nicht laufen. Schalte Hardcore aus, um es zu nutzen.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-too-large = Die ausführbare Datei ist zu groß.
# Context: Launch-failure reason. ABS, COFF and JagServer are file format names. Room: a paragraph.
jaguar-sideload-unrecognized = Die Datei ist kein ABS-, COFF- oder JagServer-Programm.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-truncated = Die ausführbare Datei ist kürzer, als ihr Header angibt.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-layout = Das Programm verwendet einen Aufbau, der nicht unterstützt wird.
# Context: Launch-failure reason. DRAM is the console's main memory. Room: a paragraph.
jaguar-sideload-range = Das Programm passt weder in die 2 MiB DRAM der Konsole noch in den Modulbereich hinter dem Boot-Header.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-entry = Die Startadresse des Programms ist ungerade oder liegt außerhalb des geladenen Programms.
# Context: Launch-failure reason. stub93, stub94 and open are command-line values, never translated. Room: a paragraph.
jaguar-sideload-firmware = Ein Entwicklungsprogramm braucht ein Entwickler-Boot-ROM: --boot stub93, stub94 oder open.
# Context: Launch-failure reason. --sideload-ready is a command-line flag, never translated. Room: a paragraph.
jaguar-sideload-ready-pc = Die Adresse bei --sideload-ready muss eine gerade 24-Bit-Adresse sein.

## Patches and ROM overlays (ADR-0043). A ROM overlay is a pack that changes
## a cartridge image. Names between ` marks are keys of the pack's manifest.

# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not a patch of a known format. Room: one line.
error-patch-format = Das Patch-Format wird nicht unterstützt.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not of the format it was listed as. Room: one line.
error-patch-other-format = Der Patch entspricht nicht dem angegebenen Format.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is cut short. Room: one line.
error-patch-incomplete = Der Patch ist unvollständig.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: damaged data; $reason is a technical detail in English. Room: two lines.
error-patch-invalid = Der Patch enthält ungültige Daten ({ $reason }).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: $feature is a technical feature name in English. Room: two lines.
error-patch-unsupported = Der Patch nutzt eine nicht unterstützte Funktion: { $feature }.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch points outside the ROM. Room: one line.
error-patch-offset = Der Patch verweist auf eine ungültige Position.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is over the size limit. Room: one line.
error-patch-too-large = Das gepatchte ROM ist zu groß.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: out of memory. Room: one line.
error-patch-memory = Der Speicher reicht nicht aus, um diesen Patch anzuwenden.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the ROM has another size than the patch expects. Room: one line.
error-patch-size = Die ROM-Größe passt nicht zum Patch.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is damaged; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-patch = Der Patch hat die { $algorithm }-Prüfung nicht bestanden.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the player's ROM is not the one the patch was made for; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-base = Dein ROM ist nicht das, das dieser Patch braucht ({ $algorithm }-Prüfung).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is wrong; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-result = Das gepatchte ROM hat die { $algorithm }-Prüfung nicht bestanden.
# Context: ROM overlay failure, after the pack's name and a colon: it is a graphics pack. Room: one line.
error-overlay-graphics = Dies ist ein Grafikpaket. Es ändert das ROM nicht.
# Context: ROM overlay failure, after the pack's name and a colon: it changes a disc. Room: one line.
error-overlay-needs-disc = Dieses Overlay ist für eine Disc, nicht für ein ROM.
# Context: ROM overlay failure, after the pack's name and a colon: $found is the SHA-1 of the player's ROM, $listed the SHA-1s and titles it accepts, separated by commas. Room: a paragraph.
error-overlay-other-rom = Dieses Overlay ist für ein anderes ROM. Deines ist { $found }. Aufgeführt sind: { $listed }.
# Context: ROM overlay failure, after the pack's name and a colon: a change is past the end of the ROM. $path is a file, $line a line of pack.toml, $end and $length hexadecimal positions. Room: a paragraph.
error-overlay-past-end = { $path } (Zeile { $line }) endet bei { $end }, hinter dem Ende des ROMs ({ $length }). Setze `grow = true` in `[overlay]`, um das ROM zu verlängern.
# Context: ROM overlay failure, after the pack's name and a colon: one patch file of the pack failed. $path is the file, $reason one of the patch failures above. Room: a paragraph.
error-overlay-patch = { $path } kann nicht angewendet werden. { $reason }
# Context: ROM overlay failure, after the pack's name and a colon: $system is a console's name. Room: two lines.
error-overlay-not-mega-drive = `md-checksum` ist für Module des Mega Drive. Dieses ROM startet als { $system }.
# Context: ROM overlay failure, after the pack's name and a colon: the ROM file is in a format of a copier. Room: two lines.
error-overlay-not-plain = `md-checksum` braucht ein einfaches ROM-Abbild. Dieses ist verschachtelt, hat vertauschte Bytes oder einen Kopierer-Header.
# Context: ROM overlay failure, after the pack's name and a colon: $length is the size of the result in bytes. Room: two lines.
error-overlay-no-checksum = `md-checksum` braucht eine gerade Länge und Platz für den Modul-Header. Das Ergebnis hat { $length } Bytes.
# Context: ROM overlay failure, after the pack's name and a colon: $expected and $found are SHA-1 checksums. Room: a paragraph.
error-overlay-other-result = Das Ergebnis ist nicht das, was dieses Overlay erwartet. Das ROM oder die Dateien des Pakets haben sich geändert. Erwartet: { $expected }, erhalten: { $found }.

## Media attached to a game (ADR-0066).

# Context: Launch-failure reason: media attached to this game were not found; $media lists them, each on its own line as error-attached-medium. Buttons: error-action-choose-attached and error-action-start-without. Room: a paragraph and the list.
error-attached-missing =
    Dieses Spiel wurde mit Medien eingerichtet, die nicht in der Bibliothek sind:
    { $media }
    Wählen Sie die Datei oder starten Sie ohne sie. Der Start ohne sie leert den Schacht.
# Context: One medium in error-attached-missing; $slot is the slot's name, $size a plain number, $digest hexadecimal, $scheme tells a SHA-256 of the whole file from a fingerprint of a disc. Room: two lines.
error-attached-medium = { $slot }, { $size } Bytes, { $scheme ->
        [fingerprint] Fingerabdruck
       *[sha256] SHA-256
    } { $digest }
# Context: Launch-failure reason: the stored setting that says what is in this slot cannot be read; $slot is the slot's name. Room: a paragraph.
error-attached-unreadable = Die Einstellung für „{ $slot }“ ist nicht lesbar. Wählen Sie auf der Seite des Spiels erneut, was darin steckt.
# Context: Launch-failure dialog button: open a file dialog for the missing medium. Room: ~20 characters.
error-action-choose-attached = Datei wählen…
# Context: Launch-failure dialog button: empty the slot and start the game. Room: ~20 characters.
error-action-start-without = Ohne sie starten

## Firmware catalogue (ADR-0091). A family's machine, model, role and revision names are in its own file.

# Context: A console in the firmware messages below: $machine is a brand such as “Pippin”, $model a model such as “Atmark”, $region a place such as “Japan”. Room: ~40 characters.
error-firmware-catalogue-board = { $machine } { $model } ({ $region })
# Context: Takes the place of $revision in the firmware messages below when no revision was chosen. Room: ~30 characters.
error-firmware-catalogue-any-revision = eine bekannte Revision
# Context: Launch-failure reason: a firmware file is missing; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-missing = { $board } benötigt für { $revision } noch { $role }. Füge die fehlende Datei unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the firmware files belong to different revisions; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”, $other the revision of the file that was found. Room: a paragraph.
error-firmware-catalogue-conflict = { $board } benötigt für { $revision } noch { $role }, aber die gefundene Datei gehört zu { $other }. Dateien verschiedener Revisionen lassen sich nicht mischen. Füge die passende Datei unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the file chosen for a part of the firmware is another one; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-mismatch = { $board } kann die für { $role } gewählte Datei nicht verwenden: Sie gehört nicht zu { $revision }. Wähle die passende Datei unter Einstellungen → BIOS.
# Context: Launch-failure reason: a file was chosen for a part that this revision does not have; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unknown-role = { $board } hat mit { $revision } keinen Platz für { $role }. Entferne diese Datei unter Einstellungen → BIOS.
# Context: Launch-failure reason: the console cannot use the chosen firmware; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unsupported = { $board } kann nicht mit dieser Firmware starten: { $revision }. Wähle eine andere Revision und prüfe ihre Dateien unter Einstellungen → BIOS.
# Context: Launch-failure reason: the program's own firmware list is wrong, not the player's files; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-invalid = { -product-name } hat einen falschen Firmware-Eintrag für { $board }, { $revision }. Deine Dateien unter Einstellungen → BIOS sind nicht die Ursache. Kopiere die Details und melde das Problem.
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-japan = Japan
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-usa = USA
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-europe-canada = Europa und Kanada
