# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/vb.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Launch-failure reason: no Virtual Boy cartridge has this size; $size is the size in bytes as plain digits. Room: a paragraph.
error-vb-cart-size = Este archivo tiene { $size } bytes, que no es el tamaño de un cartucho de Virtual Boy.
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed up. Room: ~28 characters.
control-vb-pad-left-up = Cruceta izquierda: arriba
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed down. Room: ~28 characters.
control-vb-pad-left-down = Cruceta izquierda: abajo
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed left. Room: ~28 characters.
control-vb-pad-left-left = Cruceta izquierda: izquierda
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed right. Room: ~28 characters.
control-vb-pad-left-right = Cruceta izquierda: derecha
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed up. Room: ~28 characters.
control-vb-pad-right-up = Cruceta derecha: arriba
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed down. Room: ~28 characters.
control-vb-pad-right-down = Cruceta derecha: abajo
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed left. Room: ~28 characters.
control-vb-pad-right-left = Cruceta derecha: izquierda
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed right. Room: ~28 characters.
control-vb-pad-right-right = Cruceta derecha: derecha
# Context: Virtual Boy setting: how the two pictures of the console, one for each eye, are shown. Room: ~28 characters.
option-vb-3d = Imagen 3-D
    .help = Cómo se muestra la imagen de cada ojo. En las gafas, la lente roja o verde va delante del ojo izquierdo.
# Context: Virtual Boy 3-D picture choice: only the picture for the left eye. Room: ~28 characters.
option-vb-3d-left = Solo el ojo izquierdo
# Context: Virtual Boy 3-D picture choice: only the picture for the right eye. Room: ~28 characters.
option-vb-3d-right = Solo el ojo derecho
# Context: Virtual Boy 3-D picture choice: both pictures next to each other. Room: ~28 characters.
option-vb-3d-side-by-side = Lado a lado
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a blue lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-blue = Gafas rojo/azul
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a cyan lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-cyan = Gafas rojo/cian
# Context: Virtual Boy 3-D picture choice: for glasses with a green and a magenta lens. Room: ~28 characters.
option-vb-3d-anaglyph-green-magenta = Gafas verde/magenta
# Context: Virtual Boy setting, on or off: exchange the pictures of the two eyes. Room: ~28 characters.
option-vb-swap-eyes = Intercambiar ojos
    .help = Muestra la imagen del ojo izquierdo al derecho y al revés.
# Context: Virtual Boy setting: the colors the picture is shown in. Room: ~28 characters.
option-vb-tint = Color de la imagen
    .help = Los colores de la imagen. Las imágenes para gafas de colores no usan el rojo ni el blanco.
# Context: Virtual Boy picture color: red, as on the console. Room: ~28 characters.
option-vb-tint-red = Rojo
# Context: Virtual Boy picture color: white and grays. Room: ~28 characters.
option-vb-tint-white = Blanco
# Context: Virtual Boy picture color: three colors on dark blue, one for each brightness level. Room: ~28 characters.
option-vb-tint-blue-pink-yellow = Azul, rosa y amarillo
# Context: Virtual Boy picture color: three colors on dark green, one for each brightness level. Room: ~28 characters.
option-vb-tint-green-orange-cream = Verde, naranja y crema
# Context: Virtual Boy picture color: three colors on dark purple, one for each brightness level. Room: ~28 characters.
option-vb-tint-purple-teal-gold = Morado, turquesa y dorado
# Context: Virtual Boy picture color: from dark to light blue, by brightness. Room: ~28 characters.
option-vb-tint-shades-blue = Tonos de azul
# Context: Virtual Boy picture color: from dark to light green, by brightness. Room: ~28 characters.
option-vb-tint-shades-green = Tonos de verde
# Context: Virtual Boy picture color: from dark to light amber, by brightness. Room: ~28 characters.
option-vb-tint-shades-amber = Tonos de ámbar
# Context: Virtual Boy setting, on or off: the emulator colors the parts of the picture; the console itself shows one color. Room: ~28 characters.
option-vb-auto-colour = Colores automáticos
    .help = Colorea la imagen por partes: los fondos según la distancia y los personajes según la paleta que les da el juego. La consola solo muestra un color.
# Context: Virtual Boy setting, on or off: use the player's color pack file, made for the VBoyColor project, for the running game. Room: ~28 characters.
option-vb-packs = Paquete de colores
    .help = Colorea el juego con tu paquete de VBoyColor (.vbcp). Pon el archivo en la carpeta de paquetes o junto al juego, con el mismo nombre. Las partes sin color en el paquete conservan la paleta elegida o reciben colores automáticos.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is not a pack of a known version; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unknown = Paquete de colores { $file } sin usar: esta versión no puede leer ese archivo.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is too large; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-too-large = Paquete de colores { $file } sin usar: el archivo es demasiado grande.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is damaged; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-damaged = Paquete de colores { $file } sin usar: el archivo está dañado.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because it was made for another game; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-other-game = Paquete de colores { $file } sin usar: es de otro juego.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file cannot be read, and $reason says why; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unreadable = Paquete de colores { $file } sin usar: { $reason }

## The debugger.

# Context: Virtual Boy debugger, tab for the video chip. Room: ~16 characters.
debug-vb-video = Chip de vídeo
# Context: Virtual Boy debugger, video chip page, shown when there is no data yet. Room: a line.
debug-vb-video-none = El chip de vídeo no está disponible en este punto.
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the left eye. Room: ~16 characters.
debug-vb-eye-left = Ojo izquierdo
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the right eye. Room: ~16 characters.
debug-vb-eye-right = Ojo derecho
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one on the display now. Room: ~20 characters.
debug-vb-buffer-shown = En pantalla
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one it draws now, to show it next. Room: ~20 characters.
debug-vb-buffer-drawn = Imagen siguiente
# Context: Virtual Boy debugger, video chip page, spoken name of the picture for one eye. Room: a line.
debug-vb-picture = Imagen para un ojo
# Context: Virtual Boy debugger, video chip page, heading over the color tables. Room: ~24 characters.
debug-vb-palettes = Paletas
# Context: Virtual Boy debugger, video chip page, heading over the list of the chip's registers. Room: ~24 characters.
debug-vb-registers = Registros
# Context: Virtual Boy debugger, video chip page, heading over the table of worlds, the console's name for the 32 layers of the picture. Room: ~24 characters.
debug-vb-worlds = Mundos (capas)
# Context: Virtual Boy debugger, video chip page, heading over the list of objects, which are small movable pictures. The list has only those switched on; $count is how many. The chip has 1,024. Room: a line.
debug-vb-objects = Objetos activados: { $count } de 1024
# Context: Virtual Boy debugger, video chip page, one of the four groups of objects, $number is 0 to 3. The chip draws the objects of the group from number $first down to number $last. Room: a line.
debug-vb-group = Grupo { $number }: objetos { $first } a { $last }
# Context: Virtual Boy debugger, video chip page, kind of a layer: a plain background. Room: ~16 characters.
debug-vb-mode-normal = Normal
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background whose lines are each moved sideways. Room: ~16 characters.
debug-vb-mode-h-bias = Líneas movidas
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background that is turned, scaled or tilted. Room: ~16 characters.
debug-vb-mode-affine = Afín
# Context: Virtual Boy debugger, video chip page, kind of a layer: group $number of the objects, 0 to 3. Room: ~16 characters.
debug-vb-mode-group = Objetos { $number }
# Context: Virtual Boy debugger, tab for the sound chip (VSU). Room: ~16 characters.
debug-vb-sound = Chip de sonido
# Context: Virtual Boy debugger, sound chip page, shown when there is no data yet. Room: a line.
debug-vb-sound-none = El chip de sonido no está disponible en este punto.
# Context: Virtual Boy debugger, sound chip page, heading over the six channels table. Room: ~24 characters.
debug-vb-sound-channels = Canales
# Context: Virtual Boy debugger, sound chip page, heading over channel 5 sweep and modulation. Room: ~28 characters.
debug-vb-sound-sweep = Barrido y modulación (S5)
# Context: Virtual Boy debugger, sound chip page, heading over channel 6 noise generator. Room: ~24 characters.
debug-vb-sound-noise = Ruido (S6)
# Context: Virtual Boy debugger, sound chip page, heading over the five wave tables. Room: ~24 characters.
debug-vb-sound-waves = Tablas de onda
# Context: Virtual Boy debugger, sound chip page, heading over the modulation table. Room: ~24 characters.
debug-vb-sound-modulation = Tabla de modulación
# Context: Virtual Boy debugger, tab for the board hardware (timer, controller port, link port). Room: ~16 characters.
debug-vb-hardware = Hardware
# Context: Virtual Boy debugger, hardware page, shown when there is no data yet. Room: a line.
debug-vb-hardware-none = El hardware de la placa no está disponible en este punto.
# Context: Virtual Boy debugger, hardware page, heading over interrupt request lines. Room: ~24 characters.
debug-vb-hw-interrupts = Interrupciones
# Context: Virtual Boy debugger, hardware page, heading over the hardware timer. Room: ~24 characters.
debug-vb-hw-timer = Temporizador
# Context: Virtual Boy debugger, hardware page, heading over the game pad port. Room: ~24 characters.
debug-vb-hw-pad = Mando
# Context: Virtual Boy debugger, hardware page, checkbox toggling the controller low-battery flag. Room: ~32 characters.
debug-vb-low-battery = Indicador de batería baja
# Context: Virtual Boy debugger, hardware page, heading over the link port. Room: ~24 characters.
debug-vb-hw-link = Puerto de enlace
# Context: Virtual Boy debugger, hardware page, heading over cartridge wait control. Room: ~24 characters.
debug-vb-hw-wait = Control de espera
