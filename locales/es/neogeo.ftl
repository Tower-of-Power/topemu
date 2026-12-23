# SPDX-License-Identifier: MPL-2.0
### Neo Geo family.

# Context: Neo Geo Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-neo-fault-start = Activar detectores
# Context: Neo Geo Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-neo-fault-stop = Parar detectores
# Context: Neo Geo Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-neo-fault-clear = Borrar resultados
# Context: Neo Geo Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-neo-fault-hint = Tras activar los detectores, ejecuta o avanza paso a paso para encontrar fallos de hardware.
# Context: Neo Geo Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-neo-fault-coverage = Cada regla guarda un resultado y cuenta las repeticiones. Al parar los detectores se descartan los resultados.
# Context: Neo Geo Guest faults panel: how many times the detectors lost sight of the game, for example after loading a state. Room: one line.
debug-neo-fault-gaps = Huecos en la observación: { $count }
# Context: Neo Geo Guest faults panel: empty state while the detectors run. Room: one line.
debug-neo-fault-empty = Aún no hay resultados.
# Context: Neo Geo Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-neo-fault-copy = Copiar petición
# Context: Neo Geo Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-neo-fault-pc = Instrucción del 68000 { $pc }
# Context: Neo Geo Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-neo-fault-count = Repeticiones: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-neo-fault-prompt = Ayúdame a encontrar la causa de este resultado en Neo Geo y sugiere un cambio si hace falta.
# Context: Neo Geo Guest faults panel, title: the game used the video memory ports too quickly. Room: ~48 characters.
debug-neo-fault-vram-spacing = Accesos a la VRAM demasiado seguidos
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): all three values are CPU cycle counts; $bound is the minimum SNK documents. Register and chip names stay as written. Room: a paragraph.
debug-neo-fault-vram-spacing-text = El 68000 volvió a usar los puertos de memoria de vídeo del LSPC tras { $measured } ciclos de CPU. SNK documenta un mínimo de { $bound }. Intervalo más corto visto: { $worst }. El hardware real puede perder el acceso.
# Context: Neo Geo Guest faults panel, title: the reset timer that the game must keep restarting nearly ran out. Room: ~48 characters.
debug-neo-fault-watchdog = Watchdog a punto de reiniciar la consola
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): both values are percentages of the timer period. Room: a paragraph.
debug-neo-fault-watchdog-text = El juego dejó correr el watchdog durante el { $percent }% de su periodo. Espera más larga vista: { $worst }%. Escribe en $300001 más a menudo o la consola se reiniciará.
# Context: Neo Geo Guest faults panel, title: too many sprites on one line of the picture. Room: ~48 characters.
debug-neo-fault-sprites = Demasiados sprites en una línea
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $worst is the highest number of sprites, $line the picture line, $bound the hardware limit. Room: a paragraph.
debug-neo-fault-sprites-text = Hasta { $worst } sprites cubrieron la línea { $line } de la imagen. El hardware dibuja los primeros { $bound } y descarta el resto.
# Context: Neo Geo Guest faults panel, title: a sound command may not have been noticed. Room: ~48 characters.
debug-neo-fault-command = Comando de sonido enviado con la NMI desactivada
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $value is the command byte in hex. NMI is the name of a CPU signal. Room: a paragraph.
debug-neo-fault-command-text = El 68000 envió el comando de sonido { $value } mientras la NMI del Z80 estaba desactivada, así que el comando no interrumpió el programa de sonido. Comprueba antes que el programa de sonido esté listo.
# Context: Neo Geo Guest faults panel, title: a write to a video chip register had no effect. LSPC is the chip name. Room: ~48 characters.
debug-neo-fault-low-byte = Escritura de un byte en medio registro del LSPC
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is the hex address of the ignored write. Room: a paragraph.
debug-neo-fault-low-byte-text = El 68000 escribió un byte en { $address }, la mitad baja de un registro del LSPC. El chip ignora esa escritura. Escribe el registro completo como palabra de 16 bits.
# Context: Neo Geo Guest faults panel, title: the game changed or read colours while the picture was drawn. Room: ~48 characters.
debug-neo-fault-palette = Paleta usada mientras se dibuja la imagen
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address, $line the picture line. Room: a paragraph.
debug-neo-fault-palette-text = El 68000 accedió a la RAM de paleta en { $address } en la línea { $line } de la imagen. En la consola, el color puede aparecer un instante en pantalla. Actualiza la paleta durante el borrado vertical.
# Context: Neo Geo Guest faults panel, title: the game read an address where no hardware answers. Room: ~48 characters.
debug-neo-fault-open = Lectura de una dirección sin respuesta
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address. Room: a paragraph.
debug-neo-fault-open-text = El 68000 leyó { $address }, a la que ningún dispositivo responde. Cada emulador devuelve un valor distinto, y no está confirmado lo que devuelve una consola. Revisa el puntero o guarda en la RAM una copia de los registros de solo escritura.
