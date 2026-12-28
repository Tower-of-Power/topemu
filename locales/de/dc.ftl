# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = Dreamcast-Boot-ROM
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = Diese Disc benötigt das Boot-ROM der Konsole, das nicht gefunden wurde: { $slot }, { $size } Bytes, mit einem dieser SHA-1-Prüfsummen: { $sha1 }. Unter Einstellungen → BIOS hinzufügen.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = Die für { $slot } gewählte Datei kann nicht verwendet werden. Sie muss { $size } Bytes und eine dieser SHA-1-Prüfsummen haben: { $sha1 }. Die richtige Datei unter Einstellungen → BIOS wählen. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = Die Dreamcast startet mit einer Disc. Öffne ein Disc-Abbild.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = Eine Disc in diesem Satz gehört zu einem anderen System.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Konsolenregion
    .help = Automatisch verwendet die Region der Disc, falls bekannt, sonst Nordamerika. Änderungen gelten ab dem nächsten Spielstart.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automatisch
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japan
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = Nordamerika
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europa
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Videokabel
    .help = Das an der Konsole angeschlossene Videokabel. VGA wählt 480p-Vollbild; einige Titel erfordern Composite oder RGB. Wirkt beim nächsten Spielstart.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Composite
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Konsolen-Flash
# Context: Dreamcast switch for the default VMU in the first socket of controller A. Room: ~30 characters.
option-dc-vmu-a1 = Speicherkarte in A1
    .help = Alle Spiele nutzen dieselbe Speicherkarte im ersten Steckplatz von Controller A. Schalte sie aus, um Spielstände zu laden, die mit leerem Steckplatz gespeichert wurden. Die Änderung gilt ab dem nächsten Spielstart.
