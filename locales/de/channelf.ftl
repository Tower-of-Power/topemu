# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/channelf.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the first of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-1 = Erstes Firmware-ROM des Channel F
# Context: BIOS page and launch-failure text: name of the second of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-2 = Zweites Firmware-ROM des Channel F
# Context: One ROM chip in error-channelf-firmware-missing and error-channelf-firmware-unusable; $slot is the slot's name, $size is a plain number, $images holds chip names with their SHA-1, separated by slashes: any one of them will do. Room: a line.
error-channelf-firmware-image = { $slot }, { $size } Bytes: { $images }
# Context: Launch-failure reason: one or both of the Channel F's ROM images were not found; $images lists them, each as error-channelf-firmware-image. Room: a paragraph.
error-channelf-firmware-missing = Channel-F-Spiele brauchen die beiden ROM-Abbilder der Konsole. Nicht gefunden: { $images }. Fügen Sie sie unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the file chosen for a Channel F ROM slot cannot be used; $image is error-channelf-firmware-image and $detail a technical sentence. Room: a paragraph.
error-channelf-firmware-unusable = Die für dieses Channel-F-ROM-Abbild gewählte Datei ist nicht verwendbar: { $image }. Wählen Sie die richtige unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: the cartridge file holds no program. Room: a paragraph.
error-channelf-cart-empty = Diese Datei enthält kein Modulprogramm.
# Context: Launch-failure reason: the cartridge file is longer than any Channel F cartridge can be. Room: a paragraph.
error-channelf-cart-size = Diese Datei ist zu groß für ein Channel-F-Modul.
# Context: Launch-failure reason: a cartridge file in the .chf container ends too early or contradicts itself. Room: a paragraph.
error-channelf-cart-damaged = Diese Moduldatei ist beschädigt oder unvollständig.
# Context: Launch-failure reason: the .chf file asks for a cartridge board, a chip or a format version that TopEmu does not know. Room: a paragraph.
error-channelf-cart-board = Diese Moduldatei verlangt eine Modulplatine, die nicht emuliert wird.
# Context: Library, title of the Fairchild Channel F with no cartridge in it: the two games in its firmware. The names are those of the games: keep them. Room: ~60 characters, cut at the end if longer.
game-channelf-empty = Eingebaute Spiele: Tennis, Hockey

# Context: Channel F General tab, board and television standard. Room: ~24 characters.
option-channelf-model = Konsole
    .help = System II benötigt SL90025.
# Context: Original console, product name. Room: ~32 characters.
option-channelf-model-ntsc = Channel F (NTSC)
# Context: Second console, product name. Room: ~32 characters.
option-channelf-model-system2 = Channel F System II (NTSC)
# Context: First PAL model. Room: ~32 characters.
option-channelf-model-pal = Erste Generation (PAL)
# Context: Second PAL model. Room: ~32 characters.
option-channelf-model-pal2 = Zweite Generation (PAL)
# Context: BIOS page, accepted first firmware chip. Room: a line.
settings-bios-detail-channelf-1 = SL31253 oder SL90025 verwenden. System II benötigt SL90025.
# Context: BIOS page, shared second firmware chip. Room: a line.
settings-bios-detail-channelf-2 = Alle Modelle benötigen SL31254.
# Context: BIOS page, incompatible first chip selected. Room: a line.
settings-bios-channelf-system2 = System II benötigt SL90025.
# Context: Reason a RAM cheat cannot be enabled on this Channel F cartridge. Room: two lines.
cheats-channelf-unmounted = An dieser Adresse hat das Modul keinen beschreibbaren RAM.
