# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/pcfx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Game menu item and Home button that boot a PC-FX console without a disc inserted. Room: ~24 characters.
pcfx-start-console = PC-FX (sem disco)
# Context: BIOS settings row and launch-failure text: the PC-FX console BIOS. Room: ~28 characters.
settings-bios-slot-pcfx-bios = BIOS do PC-FX
# Context: BIOS settings status when no PC-FX BIOS file is chosen or found. Room: ~20 characters.
pcfx-bios-needed = Falta o arquivo
# Context: BIOS settings note under the PC-FX BIOS row; says which files are accepted.
pcfx-bios-accepted = BIOS do PC-FX 1.00, 1 MiB.
# Context: BIOS settings note and launch refusal for the 1.01 PC-FX BIOS, which cannot boot yet.
pcfx-bios-unqualified = O BIOS 1.01 do PC-FX ainda não é compatível. Escolha o BIOS 1.00.
# Context: BIOS settings note and launch refusal when there is no PC-FX BIOS.
pcfx-bios-missing = Escolha um BIOS do PC-FX em Configurações → BIOS.
# Context: The chosen PC-FX BIOS file has the wrong size; $bytes is its size.
pcfx-bios-size = Este arquivo tem { $bytes } bytes. Um BIOS do PC-FX tem 1 MiB.
# Context: The chosen PC-FX BIOS file is not one of the recognised dumps.
pcfx-bios-unknown = Este arquivo não é um BIOS do PC-FX conhecido.
# Context: The chosen console BIOS file is the ROM of the PC-FXGA expansion card for PCs, which has its own row.
pcfx-bios-fxga = Este é o ROM da placa PC-FXGA. Escolha-o na linha BIOS do PC-FXGA.
# Context: The chosen file is the ROM of the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-bios-scsi = Este é o ROM do FX-SCSI, não o BIOS do console.
# Context: The chosen PC-FX BIOS file cannot be read; $error is the system's message.
pcfx-bios-unreadable = Não foi possível ler o arquivo do BIOS: { $error }
# Context: Launch refusal for a disc set that mixes PC-FX discs with another console's.
pcfx-disc-foreign = Um disco deste conjunto pertence a outro sistema.
# Context: BIOS settings row: the PC-FXGA card ROM. Room: ~28 characters.
settings-bios-slot-pcfx-fxga = BIOS do PC-FXGA
# Context: BIOS settings status when no PC-FXGA card ROM is chosen; the file is optional. Room: ~20 characters.
pcfx-fxga-optional = Não informado
# Context: BIOS settings note under the PC-FXGA BIOS row; says which files are accepted and when they are needed.
pcfx-fxga-accepted = ROM da placa PC-FXGA, 1 MiB. Necessário para discos e programas de PC-FXGA.
# Context: BIOS settings note and launch refusal when there is no PC-FXGA card ROM.
pcfx-fxga-missing = Escolha um BIOS do PC-FXGA em Configurações → BIOS.
# Context: The chosen PC-FXGA card ROM file has the wrong size; $bytes is its size.
pcfx-fxga-size = Este arquivo tem { $bytes } bytes. O BIOS do PC-FXGA tem 1 MiB.
# Context: The chosen file is not the recognised PC-FXGA card ROM.
pcfx-fxga-unknown = Este arquivo não é um BIOS do PC-FXGA conhecido.
# Context: The chosen PC-FXGA card ROM file is a console BIOS.
pcfx-fxga-console = Este é o BIOS do console, não o ROM da placa PC-FXGA.
# Context: The file chosen as PC-FXGA card ROM belongs to the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-fxga-scsi = Este é o ROM do FX-SCSI, não o ROM da placa PC-FXGA.
# Context: Launch refusal for a PC-FXGA program (.ex or .huexe) that cannot be loaded; $error is the technical reason.
pcfx-exe-invalid = Não foi possível carregar o programa de PC-FXGA: { $error }
# Context: Refusal to export PC-FX backup memory onto the file the console is saving to.
pcfx-export-live = Escolha outro arquivo. O console grava a memória de backup neste.
