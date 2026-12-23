# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Proporciona un firmware reconocido de Atari XEGS con bios o bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Proporciona un cartucho de Atari XEGS e indica cart_type si la detección es ambigua.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Este cartucho pertenece a otro sistema. Proporciona un cartucho de Atari XEGS.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = El puerto { $port } de Atari XEGS no admite { $device }. Elige empty, joystick o paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTUCHO|- FOTOGRAMAS [opciones XEGS de top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Indica system a8 para usar las opciones de Atari XEGS.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Proporciona el cartucho de Atari XEGS en path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Proporciona el firmware de Atari XEGS en bios o en las opciones de a8.

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors on. Room: ~24 characters.
debug-a8-fault-start = Activar detectores

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors off. Room: ~24 characters.
debug-a8-fault-stop = Parar detectores

# Context: Atari XEGS Guest faults panel, button that empties the list of findings. Room: ~24 characters.
debug-a8-fault-clear = Borrar resultados

# Context: Atari XEGS Guest faults panel, hint while the detectors are off. Room: one or two lines.
debug-a8-fault-hint = Tras activar los detectores, ejecuta o avanza paso a paso para encontrar fallos de hardware.

# Context: Atari XEGS Guest faults panel, note while the detectors are on. Room: one or two lines.
debug-a8-fault-coverage = Cada regla guarda un resultado y cuenta las repeticiones. Al parar los detectores se descartan los resultados.

# Context: Atari XEGS Guest faults panel, empty state while the detectors run. Room: one line.
debug-a8-fault-empty = Aún no hay resultados.

# Context: Atari XEGS Guest faults panel, button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a8-fault-copy = Copiar petición

# Context: Atari XEGS Guest faults panel, $pc is the hex address of the CPU instruction behind a finding. SALLY is the name of the CPU. Followed by the number of occurrences. Room: ~32 characters.
debug-a8-fault-pc = Instrucción de SALLY { $pc }

# Context: Atari XEGS Guest faults panel, how often a finding happened. Room: ~32 characters.
debug-a8-fault-count = Repeticiones: { $count }

# Context: Atari XEGS Guest faults panel, question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-a8-fault-prompt = Ayúdame a encontrar la causa de este resultado en Atari XEGS y sugiere un cambio si hace falta.

# Context: Atari XEGS Guest faults panel, title: the game wrote to RAM that a ROM was covering. OS is the console firmware. Room: ~48 characters.
debug-a8-fault-rom = Escritura perdida bajo la ROM del OS

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $5A and $C123. PORTB is a hardware register, keep it. Room: a paragraph.
debug-a8-fault-rom-text = El juego escribió { $value } en { $address } mientras la ROM del OS cubría la RAM. El hardware descarta esa escritura. Pon a 0 el bit 0 de PORTB para acceder a la RAM desde $C000, o a 1 el bit 7 para acceder a la de $5000.

# Context: Atari XEGS Guest faults panel, title: the CPU met an opcode that stops it. Room: ~48 characters.
debug-a8-fault-jam = La CPU se detuvo en un opcode JAM

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $02 and $A000. SALLY is the name of the CPU. Room: a paragraph.
debug-a8-fault-jam-text = SALLY ejecutó el opcode { $value } en { $address }, que la detiene hasta un reinicio. Es probable que el juego haya saltado a datos o al banco equivocado del cartucho.
