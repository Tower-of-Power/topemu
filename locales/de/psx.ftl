# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/psx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Japan. Room: ~40 characters.
settings-bios-slot-psx-bios-japan = PlayStation-BIOS · Japan
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in North America. Room: ~40 characters.
settings-bios-slot-psx-bios-usa = PlayStation-BIOS · Nordamerika
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Europe. Room: ~40 characters.
settings-bios-slot-psx-bios-europe = PlayStation-BIOS · Europa
# Context: Launch-failure reason: the system ROM of the console's region was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-psx-firmware-missing = Diese Disc braucht das BIOS der Konsole, das nicht gefunden wurde: { $slot }, { $size } Bytes, mit einem dieser SHA-1-Werte: { $sha1 }. Füge es unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the file chosen for the PlayStation system ROM cannot be used; $slot, $size and $sha1 as in error-psx-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-psx-firmware-unusable = Die für { $slot } gewählte Datei kann nicht verwendet werden. Sie muss { $size } Bytes und einen dieser SHA-1-Werte haben: { $sha1 }. Wähle die richtige unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-psx-no-disc = Die PlayStation startet mit einer Disc. Öffne ein Disc-Image.
# Context: Launch-failure reason: a numbered set or a playlist of PlayStation discs has a disc of another console. Room: a paragraph.
error-psx-disc-foreign = Eine Disc in diesem Satz gehört zu einem anderen System.
# Context: PlayStation setting: the sales region of the console. Room: ~28 characters.
option-psx-region = Region der Konsole
    .help = Die Region der Konsole. Eine Konsole spielt nur Discs ihrer eigenen Region. Jede Region braucht ihr eigenes BIOS. Die Änderung gilt ab dem nächsten Start des Spiels.
# Context: PlayStation console region choice: the region that the disc names. Room: ~28 characters.
option-psx-region-auto = Automatisch
# Context: PlayStation console region choice. Room: ~28 characters.
option-psx-region-japan = Japan
# Context: PlayStation console region choice: the United States and Canada. Room: ~28 characters.
option-psx-region-usa = Nordamerika
# Context: PlayStation console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-psx-region-europe = Europa
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-1 = Speicherkarten-Steckplatz 1
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-2 = Speicherkarten-Steckplatz 2
# Context: PlayStation Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-psx-interlace = Interlace-Darstellung
    .help = Weave setzt zwei Halbbilder zu einem schärferen Bild zusammen und zeigt bei Bewegung Kammeffekte. Bob und „Ein Halbbild“ zeigen jedes Halbbild für sich.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-single = Ein Halbbild

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-psx = PlayStation
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-psx-retail = Serienmodell
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-north-america = Nordamerika
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-europe = Europa
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-japan = das System-BIOS
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-usa = das System-BIOS
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-europe = das System-BIOS
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-0 = Version 1.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-1 = Version 1.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-0 = Version 2.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-1 = Version 2.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-2 = Version 2.2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-3-0 = Version 3.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-0 = Version 4.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-1 = Version 4.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-3 = Version 4.3
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-4 = Version 4.4
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-5 = Version 4.5
