# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/pcfx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Game menu item and Home button that boot a PC-FX console without a disc inserted. Room: ~24 characters.
pcfx-start-console = PC-FX (ohne Disc)
# Context: BIOS settings row and launch-failure text: the PC-FX console BIOS. Room: ~28 characters.
settings-bios-slot-pcfx-bios = PC-FX-BIOS
# Context: BIOS settings status when no PC-FX BIOS file is chosen or found. Room: ~20 characters.
pcfx-bios-needed = Datei fehlt
# Context: BIOS settings note under the PC-FX BIOS row; says which files are accepted.
pcfx-bios-accepted = PC-FX-BIOS 1.00, 1 MiB.
# Context: BIOS settings note and launch refusal for the 1.01 PC-FX BIOS, which cannot boot yet.
pcfx-bios-unqualified = Das PC-FX-BIOS 1.01 wird noch nicht unterstützt. Wähle BIOS 1.00.
# Context: BIOS settings note and launch refusal when there is no PC-FX BIOS.
pcfx-bios-missing = Wähle unter Einstellungen → BIOS ein PC-FX-BIOS.
# Context: The chosen PC-FX BIOS file has the wrong size; $bytes is its size.
pcfx-bios-size = Diese Datei hat { $bytes } Bytes. Ein PC-FX-BIOS ist 1 MiB groß.
# Context: The chosen PC-FX BIOS file is not one of the recognised dumps.
pcfx-bios-unknown = Diese Datei ist kein bekanntes PC-FX-BIOS.
# Context: The chosen console BIOS file is the ROM of the PC-FXGA expansion card for PCs, which has its own row.
pcfx-bios-fxga = Dies ist das ROM der PC-FXGA-Karte. Wähle es in der Zeile PC-FXGA-BIOS.
# Context: The chosen file is the ROM of the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-bios-scsi = Dies ist das FX-SCSI-ROM, nicht das Konsolen-BIOS.
# Context: The chosen PC-FX BIOS file cannot be read; $error is the system's message.
pcfx-bios-unreadable = Die BIOS-Datei konnte nicht gelesen werden: { $error }
# Context: Launch refusal for a disc set that mixes PC-FX discs with another console's.
pcfx-disc-foreign = Eine Disc dieses Sets gehört zu einem anderen System.
# Context: BIOS settings row: the PC-FXGA card ROM. Room: ~28 characters.
settings-bios-slot-pcfx-fxga = PC-FXGA-BIOS
# Context: BIOS settings status when no PC-FXGA card ROM is chosen; the file is optional. Room: ~20 characters.
pcfx-fxga-optional = Nicht angegeben
# Context: BIOS settings note under the PC-FXGA BIOS row; says which files are accepted and when they are needed.
pcfx-fxga-accepted = ROM der PC-FXGA-Karte, 1 MiB. Nötig für PC-FXGA-Discs und -Programme.
# Context: BIOS settings note and launch refusal when there is no PC-FXGA card ROM.
pcfx-fxga-missing = Wähle unter Einstellungen → BIOS ein PC-FXGA-BIOS.
# Context: The chosen PC-FXGA card ROM file has the wrong size; $bytes is its size.
pcfx-fxga-size = Diese Datei hat { $bytes } Bytes. Das PC-FXGA-BIOS ist 1 MiB groß.
# Context: The chosen file is not the recognised PC-FXGA card ROM.
pcfx-fxga-unknown = Diese Datei ist kein bekanntes PC-FXGA-BIOS.
# Context: The chosen PC-FXGA card ROM file is a console BIOS.
pcfx-fxga-console = Dies ist das Konsolen-BIOS, nicht das ROM der PC-FXGA-Karte.
# Context: The file chosen as PC-FXGA card ROM belongs to the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-fxga-scsi = Dies ist das FX-SCSI-ROM, nicht das ROM der PC-FXGA-Karte.
# Context: Launch refusal for a PC-FXGA program (.ex or .huexe) that cannot be loaded; $error is the technical reason.
pcfx-exe-invalid = Das PC-FXGA-Programm konnte nicht geladen werden: { $error }
# Context: Refusal to export PC-FX backup memory onto the file the console is saving to.
pcfx-export-live = Wähle eine andere Datei. In diese speichert die Konsole ihr Backup-RAM.
# Context: BIOS settings, the file picker refused a PC-FX or PC-FXGA image. $file is its name and $reason is the diagnosis.
pcfx-bios-rejected = { $file } abgelehnt. { $reason }
# Context: Soundtrack tab of a standalone PC-FXGA program, launched without a CD.
pcfx-program-no-disc = Dieses PC-FXGA-Programm enthält keine CD-Audiospuren.
# Context: Game menu item to export the 32 KiB of internal PC-FX backup RAM. Room: ~30 characters.
pcfx-export-internal = Internen Speicher exportieren…
# Context: Game menu item, PC-FX only: writes the external backup card to a file; FX-BMP is its product name. Room: ~24 characters.
shell-menu-export-pcfx-card = FX-BMP exportieren…
# Context: Confirmation after exporting the internal PC-FX backup RAM.
pcfx-exported-internal = Interner Speicher exportiert
# Context: Confirmation after exporting the external FX-BMP card.
pcfx-exported-card = FX-BMP-Karte exportiert

## PC-FX settings and Controls tab.

# Context: PC-FX setting: the optional external backup memory card; FX-BMP is its product name. Room: ~32 characters.
option-pcfx-fxbmp = FX-BMP-Speicherkarte
    .help = Setze die Backup-Speicherkarte mit 128 KiB ein.

# Context: PC-FX Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-pcfx-port1 = Controller-Port 1
    .help = Wähle, was an diesem Anschluss steckt.
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-none = Nicht verbunden
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-pad = PC-FX-Pad
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-mouse = PC-FX-Maus

# Context: PC-FX Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-pcfx-port2 = Controller-Port 2
    .help = Wähle, was an diesem Anschluss steckt.
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-none = Nicht verbunden
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-pad = PC-FX-Pad
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-mouse = PC-FX-Maus
# Context: PC-FX setting, no FX-BMP card in the console.
option-pcfx-fxbmp-off = Ohne Karte
# Context: PC-FX setting, the FX-BMP card is plugged in.
option-pcfx-fxbmp-on = Eingesetzt
