# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/intv.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the system ROM (called the Executive) of the first Intellivision. Room: ~40 characters.
settings-bios-slot-intv-exec = ROM Executive de Intellivision
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision that Sears sold. Room: ~40 characters.
settings-bios-slot-intv-exec-sears = ROM Executive del modelo de Sears
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision II. Room: ~40 characters.
settings-bios-slot-intv-exec-2 = ROM Executive de Intellivision II
# Context: BIOS page and launch-failure text: name of the ROM that holds the Intellivision's letters and shapes. Room: ~40 characters.
settings-bios-slot-intv-grom = ROM de gráficos de Intellivision
# Context: One firmware image in error-intv-firmware-missing and error-intv-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-intv-firmware-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the ROM images of the chosen Intellivision model were not found; $images lists them, each as error-intv-firmware-image. Room: a paragraph.
error-intv-firmware-missing = Los juegos de Intellivision necesitan las imágenes de ROM de la consola. No encontradas: { $images }. Añádelas en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for an Intellivision ROM slot cannot be used; $image is error-intv-firmware-image and $detail a technical sentence. Room: a paragraph.
error-intv-firmware-unusable = El archivo elegido para esta imagen de ROM de Intellivision no se puede usar: { $image }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the file is empty, too large or an odd number of bytes; $size is the size in bytes as plain digits. Room: a paragraph.
error-intv-cart-size = Este archivo tiene { $size } bytes, que no es el tamaño de un cartucho de Intellivision.
# Context: Launch-failure reason: a cartridge file in the Intellicart container (.rom, or .bin) ends too early or fails its checksum. Room: a paragraph.
error-intv-cart-damaged = Este archivo de cartucho está dañado o incompleto.
# Context: Launch-failure reason: the .cfg text file next to the cartridge file, which says where its parts go in memory, has a mistake or asks for something unsupported. Room: a paragraph.
error-intv-cart-description = El archivo .cfg que acompaña a este cartucho no se puede usar. Corrígelo o muévelo a otro lugar para iniciar el juego sin él.
# Context: Launch-failure reason: the memory layout of the cartridge asks for more than the file has or uses addresses of the console. Room: a paragraph.
error-intv-cart-map = El mapa de memoria de este cartucho no encaja con su archivo o con la consola.
# Context: Launch-failure reason: the cartridge is made for JLP, a modern cartridge board with extra memory. JLP is its name. Room: a paragraph.
error-intv-cart-jlp = Este cartucho necesita la placa JLP, que todavía no se emula.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = Consola
    .help = La consola que ejecuta el juego. Cada una necesita su propia ROM Executive. Cambia la próxima vez que se inicie el juego.
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II
