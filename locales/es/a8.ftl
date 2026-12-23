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
