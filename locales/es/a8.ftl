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

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA y mapa

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = La PIA y el mapa de memoria no están disponibles en este punto.

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = Puerto

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = Lectura

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = Latch

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = Dirección

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = Control

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = PORTB en el mapeador de memoria: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = Activa el seguimiento del último escritor para ver qué escribió PORTB.

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = No se ha escrito en PORTB desde que empezó el seguimiento.

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = Última escritura en PORTB en { $pc }: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = Última escritura en PORTB: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = Mapa de memoria

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY y ANTIC comparten este mapa.

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = ROM del SO

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = ROM de autotest

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = ROM de BASIC

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = ROM del juego integrado

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = ROM del cartucho

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = ROM del cartucho, banco { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = Control del cartucho

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = Expansión
