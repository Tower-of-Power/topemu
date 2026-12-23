# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Gib eine erkannte Atari-XEGS-Firmware mit bios oder bios_dir an.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Gib ein Atari-XEGS-Modul an und wähle bei mehrdeutiger Erkennung cart_type.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Dieses Modul gehört zu einem anderen System. Gib ein Atari-XEGS-Modul an.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = Atari-XEGS-Anschluss { $port } unterstützt { $device } nicht. Wähle empty, joystick oder paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 MODUL|- BILDER [XEGS-Optionen aus top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Gib system a8 an, um Atari-XEGS-Optionen zu verwenden.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Gib das Atari-XEGS-Modul in path an.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Gib die Atari-XEGS-Firmware in bios oder in den a8-Optionen an.
