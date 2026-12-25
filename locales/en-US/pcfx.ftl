# SPDX-License-Identifier: MPL-2.0
### Text specific to the PC-FX.

# Context: Game menu item and Home button that boot a PC-FX console without a disc inserted. Room: ~24 characters.
pcfx-start-console = PC-FX (no disc)
# Context: BIOS settings row and launch-failure text: the PC-FX console BIOS. Room: ~28 characters.
settings-bios-slot-pcfx-bios = PC-FX BIOS
# Context: BIOS settings status when no PC-FX BIOS file is chosen or found. Room: ~20 characters.
pcfx-bios-needed = File needed
# Context: BIOS settings note under the PC-FX BIOS row; says which files are accepted.
pcfx-bios-accepted = PC-FX BIOS 1.00, 1 MiB.
# Context: BIOS settings note and launch refusal for the 1.01 PC-FX BIOS, which cannot boot yet.
pcfx-bios-unqualified = PC-FX BIOS 1.01 is not supported yet. Choose BIOS 1.00.
# Context: BIOS settings note and launch refusal when there is no PC-FX BIOS.
pcfx-bios-missing = Choose a PC-FX BIOS in Settings → BIOS.
# Context: The chosen PC-FX BIOS file has the wrong size; $bytes is its size.
pcfx-bios-size = This file has { $bytes } bytes. A PC-FX BIOS is 1 MiB.
# Context: The chosen PC-FX BIOS file is not one of the recognised dumps.
pcfx-bios-unknown = This file is not a known PC-FX BIOS.
# Context: The chosen console BIOS file is the ROM of the PC-FXGA expansion card for PCs, which has its own row.
pcfx-bios-fxga = This is the PC-FXGA card ROM. Choose it in the PC-FXGA BIOS row.
# Context: The chosen file is the ROM of the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-bios-scsi = This is the FX-SCSI ROM, not the console BIOS.
# Context: The chosen PC-FX BIOS file cannot be read; $error is the system's message.
pcfx-bios-unreadable = The BIOS file could not be read: { $error }
# Context: Launch refusal for a disc set that mixes PC-FX discs with another console's.
pcfx-disc-foreign = A disc in this set belongs to another system.
# Context: BIOS settings row: the PC-FXGA card ROM. Room: ~28 characters.
settings-bios-slot-pcfx-fxga = PC-FXGA BIOS
# Context: BIOS settings status when no PC-FXGA card ROM is chosen; the file is optional. Room: ~20 characters.
pcfx-fxga-optional = Not provided
# Context: BIOS settings note under the PC-FXGA BIOS row; says which files are accepted and when they are needed.
pcfx-fxga-accepted = PC-FXGA card ROM, 1 MiB. Needed for PC-FXGA discs and programs.
# Context: BIOS settings note and launch refusal when there is no PC-FXGA card ROM.
pcfx-fxga-missing = Choose a PC-FXGA BIOS in Settings → BIOS.
# Context: The chosen PC-FXGA card ROM file has the wrong size; $bytes is its size.
pcfx-fxga-size = This file has { $bytes } bytes. The PC-FXGA BIOS is 1 MiB.
# Context: The chosen file is not the recognised PC-FXGA card ROM.
pcfx-fxga-unknown = This file is not a known PC-FXGA BIOS.
# Context: The chosen PC-FXGA card ROM file is a console BIOS.
pcfx-fxga-console = This is the console BIOS, not the PC-FXGA card ROM.
# Context: The file chosen as PC-FXGA card ROM belongs to the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-fxga-scsi = This is the FX-SCSI ROM, not the PC-FXGA card ROM.
# Context: Launch refusal for a PC-FXGA program (.ex or .huexe) that cannot be loaded; $error is the technical reason.
pcfx-exe-invalid = The PC-FXGA program could not be loaded: { $error }
# Context: Refusal to export PC-FX backup memory onto the file the console is saving to.
pcfx-export-live = Choose another file. The console is saving its backup memory to this one.
