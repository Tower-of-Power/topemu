# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = ROM de arranque de Dreamcast
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = Este disco necesita la ROM de arranque de la consola, que no se encontró: { $slot }, { $size } bytes, con uno de estos resúmenes SHA-1: { $sha1 }. Añádela en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = El archivo elegido para { $slot } no se puede usar. Debe tener { $size } bytes y uno de estos resúmenes SHA-1: { $sha1 }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = Dreamcast arranca con un disco. Abre una imagen de disco.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = Un disco de este conjunto pertenece a otro sistema.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Región de la consola
    .help = La opción automática usa la región del disco si está disponible. Si no, usa Norteamérica. Los cambios se aplican al volver a iniciar el juego.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automática
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japón
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = Norteamérica
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europa
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Cable de vídeo
    .help = El cable de vídeo conectado a la consola. VGA selecciona barrido progresivo 480p; algunos títulos requieren compuesto o RGB. Se aplica la próxima vez que inicie el juego.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Compuesto
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Flash de la consola
# Context: Dreamcast switch for the default VMU in the first socket of controller A. Room: ~30 characters.
option-dc-vmu-a1 = Unidad de memoria en A1
    .help = Todos los juegos comparten una unidad de memoria en la primera ranura del mando A. Desactívala para cargar estados guardados con la ranura vacía. Reinicia el juego para aplicar los cambios.
