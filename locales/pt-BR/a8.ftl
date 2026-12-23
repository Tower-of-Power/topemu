# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Forneça um firmware reconhecido do Atari XEGS em bios ou bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Forneça um cartucho do Atari XEGS e informe cart_type se a detecção for ambígua.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Este cartucho pertence a outro sistema. Forneça um cartucho do Atari XEGS.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = A porta { $port } do Atari XEGS não aceita { $device }. Escolha empty, joystick ou paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTUCHO|- QUADROS [opções do XEGS em top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Informe system a8 para usar as opções do Atari XEGS.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Forneça o cartucho do Atari XEGS em path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Forneça o firmware do Atari XEGS em bios ou nas opções de a8.

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors on. Room: ~24 characters.
debug-a8-fault-start = Iniciar detectores

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors off. Room: ~24 characters.
debug-a8-fault-stop = Parar detectores

# Context: Atari XEGS Guest faults panel, button that empties the list of findings. Room: ~24 characters.
debug-a8-fault-clear = Limpar resultados

# Context: Atari XEGS Guest faults panel, hint while the detectors are off. Room: one or two lines.
debug-a8-fault-hint = Depois de iniciar os detectores, execute ou avance passo a passo para encontrar falhas de hardware.

# Context: Atari XEGS Guest faults panel, note while the detectors are on. Room: one or two lines.
debug-a8-fault-coverage = Cada regra mantém um resultado e conta as repetições. Parar os detectores descarta os resultados.

# Context: Atari XEGS Guest faults panel, empty state while the detectors run. Room: one line.
debug-a8-fault-empty = Nada encontrado até agora.

# Context: Atari XEGS Guest faults panel, button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a8-fault-copy = Copiar prompt

# Context: Atari XEGS Guest faults panel, $pc is the hex address of the CPU instruction behind a finding. SALLY is the name of the CPU. Followed by the number of occurrences. Room: ~32 characters.
debug-a8-fault-pc = Instrução da SALLY { $pc }

# Context: Atari XEGS Guest faults panel, how often a finding happened. Room: ~32 characters.
debug-a8-fault-count = Ocorrências: { $count }

# Context: Atari XEGS Guest faults panel, question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-a8-fault-prompt = Me ajude a encontrar a causa deste resultado no Atari XEGS e sugira uma mudança, se for preciso.

# Context: Atari XEGS Guest faults panel, title: the game wrote to RAM that a ROM was covering. OS is the console firmware. Room: ~48 characters.
debug-a8-fault-rom = Escrita perdida sob a ROM do OS

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $5A and $C123. PORTB is a hardware register, keep it. Room: a paragraph.
debug-a8-fault-rom-text = O jogo escreveu { $value } em { $address } enquanto a ROM do OS cobria a RAM. O hardware descarta essa escrita. Zere o bit 0 do PORTB para acessar a RAM a partir de $C000, ou ligue o bit 7 para acessar a de $5000.

# Context: Atari XEGS Guest faults panel, title: the CPU met an opcode that stops it. Room: ~48 characters.
debug-a8-fault-jam = A CPU parou em um opcode JAM

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $02 and $A000. SALLY is the name of the CPU. Room: a paragraph.
debug-a8-fault-jam-text = A SALLY executou o opcode { $value } em { $address }, que a para até um reset. O jogo provavelmente saltou para dados ou para o banco errado do cartucho.
