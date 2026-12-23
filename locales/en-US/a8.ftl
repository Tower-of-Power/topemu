# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Supply recognized Atari XEGS firmware with bios or bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Supply an Atari XEGS cartridge and specify cart_type when detection is ambiguous.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = This cartridge belongs to another system. Supply an Atari XEGS cartridge.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = Atari XEGS port { $port } cannot use { $device }. Choose empty, joystick or paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTRIDGE|- FRAMES [XEGS options from top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Supply system a8 to use Atari XEGS options.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Supply the Atari XEGS cartridge through path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Supply Atari XEGS firmware in either bios or a8 options.

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors on. Room: ~24 characters.
debug-a8-fault-start = Start detectors

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors off. Room: ~24 characters.
debug-a8-fault-stop = Stop detectors

# Context: Atari XEGS Guest faults panel, button that empties the list of findings. Room: ~24 characters.
debug-a8-fault-clear = Clear findings

# Context: Atari XEGS Guest faults panel, hint while the detectors are off. Room: one or two lines.
debug-a8-fault-hint = Run or step after starting the detectors to find hardware faults.

# Context: Atari XEGS Guest faults panel, note while the detectors are on. Room: one or two lines.
debug-a8-fault-coverage = Each rule keeps one finding and counts repeats. Stopping forgets the findings.

# Context: Atari XEGS Guest faults panel, empty state while the detectors run. Room: one line.
debug-a8-fault-empty = Nothing found yet.

# Context: Atari XEGS Guest faults panel, button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a8-fault-copy = Copy prompt

# Context: Atari XEGS Guest faults panel, $pc is the hex address of the CPU instruction behind a finding. SALLY is the name of the CPU. Followed by the number of occurrences. Room: ~32 characters.
debug-a8-fault-pc = SALLY instruction { $pc }

# Context: Atari XEGS Guest faults panel, how often a finding happened. Room: ~32 characters.
debug-a8-fault-count = Occurrences: { $count }

# Context: Atari XEGS Guest faults panel, question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-a8-fault-prompt = Help me trace the cause of this Atari XEGS finding and suggest a change if needed.

# Context: Atari XEGS Guest faults panel, title: the game wrote to RAM that a ROM was covering. OS is the console firmware. Room: ~48 characters.
debug-a8-fault-rom = Write lost under the OS ROM

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $5A and $C123. PORTB is a hardware register, keep it. Room: a paragraph.
debug-a8-fault-rom-text = The game wrote { $value } to { $address } while the OS ROM covered the RAM there. The hardware drops this write. Clear bit 0 of PORTB to reach the RAM at $C000 and above, or set bit 7 to reach it at $5000.

# Context: Atari XEGS Guest faults panel, title: the CPU met an opcode that stops it. Room: ~48 characters.
debug-a8-fault-jam = The CPU halted on a JAM opcode

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $02 and $A000. SALLY is the name of the CPU. Room: a paragraph.
debug-a8-fault-jam-text = SALLY ran opcode { $value } at { $address }, which stops it until a reset. The game probably jumped to data, or to the wrong cartridge bank.
