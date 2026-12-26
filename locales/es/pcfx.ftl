# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/pcfx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Game menu item and Home button that boot a PC-FX console without a disc inserted. Room: ~24 characters.
pcfx-start-console = PC-FX (sin disco)
# Context: BIOS settings row and launch-failure text: the PC-FX console BIOS. Room: ~28 characters.
settings-bios-slot-pcfx-bios = BIOS de PC-FX
# Context: BIOS settings status when no PC-FX BIOS file is chosen or found. Room: ~20 characters.
pcfx-bios-needed = Falta archivo
# Context: BIOS settings note under the PC-FX BIOS row; says which files are accepted.
pcfx-bios-accepted = BIOS de PC-FX 1.00, 1 MiB.
# Context: BIOS settings note and launch refusal for the 1.01 PC-FX BIOS, which cannot boot yet.
pcfx-bios-unqualified = La BIOS de PC-FX 1.01 aún no es compatible. Elige la BIOS 1.00.
# Context: BIOS settings note and launch refusal when there is no PC-FX BIOS.
pcfx-bios-missing = Elige una BIOS de PC-FX en Ajustes → BIOS.
# Context: The chosen PC-FX BIOS file has the wrong size; $bytes is its size.
pcfx-bios-size = Este archivo tiene { $bytes } bytes. Una BIOS de PC-FX ocupa 1 MiB.
# Context: The chosen PC-FX BIOS file is not one of the recognised dumps.
pcfx-bios-unknown = Este archivo no es una BIOS de PC-FX conocida.
# Context: The chosen console BIOS file is the ROM of the PC-FXGA expansion card for PCs, which has its own row.
pcfx-bios-fxga = Es la ROM de la tarjeta PC-FXGA. Elígela en la fila BIOS de PC-FXGA.
# Context: The chosen file is the ROM of the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-bios-scsi = Es la ROM de FX-SCSI, no la BIOS de la consola.
# Context: The chosen PC-FX BIOS file cannot be read; $error is the system's message.
pcfx-bios-unreadable = No se pudo leer el archivo de BIOS: { $error }
# Context: Launch refusal for a disc set that mixes PC-FX discs with another console's.
pcfx-disc-foreign = Un disco de este conjunto es de otro sistema.
# Context: BIOS settings row: the PC-FXGA card ROM. Room: ~28 characters.
settings-bios-slot-pcfx-fxga = BIOS de PC-FXGA
# Context: BIOS settings status when no PC-FXGA card ROM is chosen; the file is optional. Room: ~20 characters.
pcfx-fxga-optional = Sin archivo
# Context: BIOS settings note under the PC-FXGA BIOS row; says which files are accepted and when they are needed.
pcfx-fxga-accepted = ROM de la tarjeta PC-FXGA, 1 MiB. Necesaria para discos y programas de PC-FXGA.
# Context: BIOS settings note and launch refusal when there is no PC-FXGA card ROM.
pcfx-fxga-missing = Elige una BIOS de PC-FXGA en Ajustes → BIOS.
# Context: The chosen PC-FXGA card ROM file has the wrong size; $bytes is its size.
pcfx-fxga-size = Este archivo tiene { $bytes } bytes. La BIOS de PC-FXGA ocupa 1 MiB.
# Context: The chosen file is not the recognised PC-FXGA card ROM.
pcfx-fxga-unknown = Este archivo no es una BIOS de PC-FXGA conocida.
# Context: The chosen PC-FXGA card ROM file is a console BIOS.
pcfx-fxga-console = Es la BIOS de la consola, no la ROM de la tarjeta PC-FXGA.
# Context: The file chosen as PC-FXGA card ROM belongs to the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-fxga-scsi = Es la ROM de FX-SCSI, no la ROM de la tarjeta PC-FXGA.
# Context: Launch refusal for a PC-FXGA program (.ex or .huexe) that cannot be loaded; $error is the technical reason.
pcfx-exe-invalid = No se pudo cargar el programa de PC-FXGA: { $error }
# Context: Refusal to export PC-FX backup memory onto the file the console is saving to.
pcfx-export-live = Elige otro archivo. La consola guarda en este su memoria de respaldo.
# Context: BIOS settings, the file picker refused a PC-FX or PC-FXGA image. $file is its name and $reason is the diagnosis.
pcfx-bios-rejected = No se pudo usar { $file }. { $reason }
# Context: Soundtrack tab of a standalone PC-FXGA program, launched without a CD.
pcfx-program-no-disc = Este programa de PC-FXGA no tiene audio de CD.
# Context: Game menu item to export the 32 KiB of internal PC-FX backup RAM. Room: ~30 characters.
pcfx-export-internal = Exportar memoria interna…
# Context: Game menu item, PC-FX only: writes the external backup card to a file; FX-BMP is its product name. Room: ~24 characters.
shell-menu-export-pcfx-card = Exportar FX-BMP…
# Context: Confirmation after exporting the internal PC-FX backup RAM.
pcfx-exported-internal = Memoria interna exportada
# Context: Confirmation after exporting the external FX-BMP card.
pcfx-exported-card = Tarjeta FX-BMP exportada

## PC-FX settings and Controls tab.

# Context: PC-FX setting: the optional external backup memory card; FX-BMP is its product name. Room: ~32 characters.
option-pcfx-fxbmp = Tarjeta de memoria FX-BMP
    .help = Instala la tarjeta de respaldo de 128 KiB.

# Context: PC-FX Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-pcfx-port1 = Puerto de mando 1
    .help = Elige qué está conectado a este puerto.
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-none = Desconectado
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-pad = Mando PC-FX
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-mouse = Ratón de PC-FX

# Context: PC-FX Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-pcfx-port2 = Puerto de mando 2
    .help = Elige qué está conectado a este puerto.
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-none = Desconectado
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-pad = Mando PC-FX
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-mouse = Ratón de PC-FX
# Context: PC-FX setting, no FX-BMP card in the console.
option-pcfx-fxbmp-off = Sin tarjeta
# Context: PC-FX setting, the FX-BMP card is plugged in.
option-pcfx-fxbmp-on = Con tarjeta
