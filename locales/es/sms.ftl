# SPDX-License-Identifier: MPL-2.0
### Master System.

# Context: Master System General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-sms-tv = Estándar de vídeo
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-pal = PAL
# Context: Master System Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-sms-fault-start = Activar detectores
# Context: Master System Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-sms-fault-stop = Parar detectores
# Context: Master System Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-sms-fault-clear = Borrar resultados
# Context: Master System Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-sms-fault-hint = Tras activar los detectores, ejecuta o avanza paso a paso para encontrar fallos de hardware.
# Context: Master System Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-sms-fault-coverage = Cada regla guarda un resultado y cuenta las repeticiones. Al parar los detectores se descartan los resultados.
# Context: Master System Guest faults panel: empty state while the detectors run. Room: one line.
debug-sms-fault-empty = Aún no hay resultados.
# Context: Master System Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-sms-fault-copy = Copiar petición
# Context: Master System Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-sms-fault-pc = Instrucción del Z80 { $pc }
# Context: Master System Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-sms-fault-count = Repeticiones: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. The panel also serves the Game Gear. Room: a paragraph.
debug-sms-fault-prompt = Ayúdame a encontrar la causa de este resultado en Master System o Game Gear y sugiere un cambio si hace falta.
# Context: Master System Guest faults panel, title: the game sent data to the video chip too quickly. Room: ~48 characters.
debug-sms-fault-spacing = Datos enviados demasiado rápido al VDP
# Context: Master System Guest faults panel, description (also in the copied prompt): $line is a picture line; the other values are CPU cycle counts, with $bound the minimum Sega documents. VDP is the video chip. Room: a paragraph.
debug-sms-fault-spacing-text = En la línea { $line } de la imagen, el Z80 volvió a usar el puerto de datos del VDP tras { $measured } ciclos. Sega documenta un mínimo de { $bound } mientras se dibuja la imagen. Intervalo más corto visto: { $worst }. El hardware real puede perder los datos. Transfiérelos durante el borrado vertical o haz más lento el bucle.
# Context: Master System Guest faults panel, title: the game changed colours while the picture was drawn. Room: ~48 characters.
debug-sms-fault-palette = Paleta cambiada dentro de la imagen
# Context: Master System Guest faults panel, description (also in the copied prompt): $line and $column are the position in the picture. Room: a paragraph.
debug-sms-fault-palette-text = En la línea { $line } de la imagen, cerca del píxel { $column }, el Z80 escribió en la memoria de color. El manual de Game Gear de Sega dice que escribir en la paleta mientras se dibuja la imagen produce parpadeo. El color se guarda. Escribe en la paleta durante el borrado vertical u horizontal.
# Context: Master System Guest faults panel, title: the game read an I/O port that no device on this console answers. Room: ~48 characters.
debug-sms-fault-port = Lectura de un puerto sin respuesta
# Context: Master System Guest faults panel, description (also in the copied prompt): $port is a hexadecimal port number such as $DE. $DC and $DD are port numbers, keep them. Room: a paragraph.
debug-sms-fault-port-text = El Z80 leyó el puerto de E/S { $port }, al que ningún dispositivo responde en esta consola. El valor depende del modelo de consola, así que el juego puede comportarse de otra forma en hardware real. Lee los mandos en $DC y $DD.

# Context: Input for the SG-1000 Graphic Board, shown after its name in the cartridge menu. Room: ~26 characters.
control-sg-tablet-pen = Lápiz (ratón o toque)
