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

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA and map

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = The PIA and the memory map are unavailable at this point.

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = Port

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = Read

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = Latch

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = Direction

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = Control

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = PORTB at the memory mapper: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = Turn on last-writer tracking to see what wrote PORTB.

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = No write to PORTB since tracking started.

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = PORTB last written at { $pc }: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = PORTB last written: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = Memory map

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY and ANTIC share this map.

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = OS ROM

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = Self-test ROM

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = BASIC ROM

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = Built-in game ROM

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = Cartridge ROM

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = Cartridge ROM, bank { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = Cartridge control

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = Expansion

# Context: Atari XEGS cartridge type with no known board name; $number is its catalogue number. Room: ~40 characters.
a8-type-other = Cartridge type { $number }

# Context: Atari XEGS cartridge type: $board is a board maker or family name, not translated; $size is in KB. Room: ~40 characters.
a8-type-named = { $board } cartridge, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge without bank switching; $size is in KB. Room: ~40 characters.
a8-type-standard = Standard, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge seen in the lower half of the cartridge area; $size is in KB. Room: ~40 characters.
a8-type-low = Lower bank, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board (XEGS is a name, not translated); $size is in KB. Room: ~40 characters.
a8-type-banked = XEGS banked, { $size } KB

# Context: Atari XEGS cartridge type: the other wiring of a bank-switched XEGS board; $size is in KB. Room: ~40 characters.
a8-type-banked-alternate = XEGS banked, alternate, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board that the program can turn off; $size is in KB. Room: ~40 characters.
a8-type-banked-switchable = XEGS banked, switchable, { $size } KB

# Context: Atari XEGS cartridge type: a file holding the chip contents in the order the chip stores them; $board is a board name, $size is in KB. Room: ~40 characters.
a8-type-raw = { $board } cartridge, raw chip order, { $size } KB

# Context: Window and library title of a console started without a cartridge, running its built-in game.
a8-start-game-name = Atari XEGS (built-in game)

# Context: Window and library title of a console started without a cartridge, running its built-in BASIC (a name, not translated).
a8-start-basic-name = Atari XEGS (BASIC)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS with its built-in game. Room: ~40 characters.
a8-menu-start-game = Atari XEGS (built-in game)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS in its built-in BASIC. Room: ~40 characters.
a8-menu-start-basic = Atari XEGS (BASIC)

# Context: Title of the Atari XEGS cartridge type dialog; $title is the game file name. Room: one or two lines.
a8-type-title = Choose a cartridge type for { $title }

# Context: Body of the Atari XEGS cartridge type dialog. Room: three lines.
a8-type-body = This file fits more than one kind of cartridge. If the game does not start or looks wrong, change the type in its settings.

# Context: Launch-failure reason: no Atari XEGS operating system ROM was found. "Settings → BIOS" is the screen. Room: a paragraph.
a8-error-firmware-os = The Atari XEGS firmware was not found. Add the 32 KB combined ROM, or the 16 KB operating system ROM, in Settings → BIOS.

# Context: Launch-failure reason: BASIC (a name, not translated) was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-basic = Atari BASIC was not found. Add the 8 KB BASIC ROM, or the 32 KB combined ROM, in Settings → BIOS.

# Context: Launch-failure reason: the built-in game was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-game = The built-in game was not found. Add the 8 KB game ROM, or the 32 KB combined ROM, in Settings → BIOS.

# Context: Launch-failure reason: a firmware file exists but cannot be used; $slot names it and $detail is the cause. Room: a paragraph.
a8-error-firmware-unusable = { -product-name } could not use { $slot }. Check the file in Settings → BIOS. { $detail }

# Context: Launch-failure reason: an Atari XEGS cartridge file is cut short. Room: a paragraph.
a8-error-cart-truncated = This file is incomplete. Get a complete copy of the game.

# Context: Launch-failure reason: the file header names a cartridge type that is not supported; $number is that type. Room: a paragraph.
a8-error-cart-unsupported = This file is for cartridge type { $number }, which is not supported.

# Context: Launch-failure reason: the cartridge type saved for this game does not fit its file. "Cartridge type" and "Auto" are settings labels. Room: a paragraph.
a8-error-cart-wrong-choice = The cartridge type chosen for this game does not fit the file. In the game's settings, set Cartridge type to Auto.

# Context: Launch-failure reason: the file size matches no Atari XEGS cartridge; $bytes is the size. Room: a paragraph.
a8-error-cart-size = This file is { $bytes } bytes, which is not the size of an Atari XEGS cartridge.

# Context: Launch-failure reason: the file fits several Atari XEGS cartridge types. Room: a paragraph.
a8-error-cart-ambiguous = This file fits more than one kind of cartridge. Choose its cartridge type in the game's settings.

# Context: Console switch name: the momentary Start key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-start = Start

# Context: Console switch name: the momentary Option key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-option = Option

# Context: Tooltip of the Atari XEGS Reset button. Room: one line.
a8-console-reset-hint = Press the console's Reset button. The machine is not powered off.

# Context: Checkbox and menu item: whether the XEGS keyboard is plugged into the console. Room: ~16 characters.
a8-console-keyboard = Keyboard

# Context: Tooltip of the Keyboard checkbox of the Atari XEGS. Room: one line.
a8-console-keyboard-hint = Plug the XEGS keyboard into the console or unplug it.

# Context: Button and menu item that opens the on-screen keyboard. Room: ~24 characters.
a8-console-screen-keyboard = On-screen keyboard

# Context: Title of the Atari XEGS on-screen keyboard window. Room: ~24 characters.
a8-keyboard-title = XEGS keyboard

# Context: On-screen keyboard window, when the keyboard is unplugged from the console. Room: one line.
a8-keyboard-detached = The keyboard is not plugged into the console.

# Context: On-screen keyboard window button that plugs the keyboard in. Room: ~16 characters.
a8-keyboard-attach = Plug in

# Context: Help line under the on-screen keyboard. Shift and Control are key names, not translated. Room: two lines.
a8-keyboard-hint = Shift and Control stay on for the next key. With a controller, move with the D-pad, press with the confirm button and close with the back button.

# Context: Atari XEGS General tab: the television standard of the console. Room: ~24 characters.
option-a8-video = TV standard
    .help = NTSC consoles were sold in the Americas, PAL consoles in Europe.

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-ntsc = NTSC

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-pal = PAL

# Context: Atari XEGS General tab: run-ahead, an input lag reduction. Room: ~24 characters.
option-a8-run-ahead = Run-ahead
    .help = Shows the next frames early to hide input lag.

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-0 = Off

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-1 = One frame

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-2 = Two frames

# Context: Atari XEGS Controls tab: the device plugged into port 1. Room: ~24 characters.
option-a8-port1 = Port 1
    .help = What is plugged into this port of the console.

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-joystick = Joystick

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-paddles = Atari paddles

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-lightgun = XG-1 light gun

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-empty = Nothing

# Context: Atari XEGS Controls tab: the device plugged into port 2. Room: ~24 characters.
option-a8-port2 = Port 2
    .help = What is plugged into this port of the console.

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-joystick = Joystick

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-paddles = Atari paddles

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-lightgun = XG-1 light gun

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-empty = Nothing

# Context: Atari XEGS Controls tab: whether the keyboard peripheral is plugged in. Room: ~24 characters.
option-a8-keyboard = Keyboard
    .help = The XEGS keyboard plugs into the console. Automatic attaches it for BASIC.

# Context: Keyboard choice. Room: ~16 characters.
option-a8-keyboard-auto = Automatic

# Context: Keyboard choice: plugged in. Room: ~16 characters.
option-a8-keyboard-attached = Attached

# Context: Keyboard choice: unplugged. Room: ~16 characters.
option-a8-keyboard-detached = Detached

# Context: Atari XEGS Video tab: the borders around the picture. Room: ~24 characters.
option-a8-crop = Borders
    .help = Hidden shows the TV picture. Shown includes the visible overscan borders.

# Context: Border choice. Room: ~16 characters.
option-a8-crop-active = Hidden

# Context: Border choice. Room: ~16 characters.
option-a8-crop-full = Shown

# Context: Atari XEGS Video tab: the shape of the picture. Room: ~24 characters.
option-a8-aspect = Aspect ratio
    .help = The shape of the picture.

# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a8-aspect-television = TV

# Context: Aspect choice. Room: ~24 characters.
option-a8-aspect-square = Square pixels

# Context: BIOS settings row and launch-failure text: the Atari XEGS operating system ROM. Room: ~32 characters.
settings-bios-slot-a8-os-16k = Atari XEGS operating system

# Context: BIOS settings row and launch-failure text: the BASIC ROM. Room: ~32 characters.
settings-bios-slot-a8-basic = Atari BASIC

# Context: BIOS settings row and launch-failure text: the ROM of the built-in game. Room: ~32 characters.
settings-bios-slot-a8-xegs-game = Atari XEGS built-in game

# Context: BIOS settings row and launch-failure text: one ROM holding the operating system, BASIC and the game. Room: ~32 characters.
settings-bios-slot-a8-xegs-combined = Atari XEGS combined firmware

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-os-16k = The 16 KB operating system ROM. Not needed with the 32 KB combined ROM.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-basic = The 8 KB BASIC ROM, needed to start BASIC without the combined ROM.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-game = The 8 KB game ROM, needed to start the built-in game without the combined ROM.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-combined = One 32 KB ROM with the operating system, BASIC and the built-in game.

# Context: Guest faults button to start tracking. Room: ~24 characters.
debug-a8-fault-start = Start detectors

# Context: Guest faults button to stop tracking. Room: ~24 characters.
debug-a8-fault-stop = Stop detectors

# Context: Guest faults button to clear findings. Room: ~24 characters.
debug-a8-fault-clear = Clear findings

# Context: Guest faults hint displayed while tracking is off. Room: two lines.
debug-a8-fault-hint = Run or step after starting the detectors to find hardware faults.

# Context: Guest faults status displayed while tracking is on. Room: two lines.
debug-a8-fault-coverage = Each rule keeps one finding and counts repeats. Stopping forgets the findings.

# Context: Instruction address in hexadecimal. SALLY is the CPU name. Room: ~32 characters.
debug-a8-fault-pc = SALLY instruction { $pc }

# Context: Number of times the rule fired. Room: ~32 characters.
debug-a8-fault-count = Occurrences: { $count }

# Context: Question at the end of the copied prompt. Room: a paragraph.
debug-a8-fault-prompt = Help me trace the cause of this Atari XEGS finding and suggest a change if needed.

# Context: Title for a write ignored by firmware ROM. Room: ~48 characters.
debug-a8-fault-rom = Write ignored by firmware ROM

# Context: Description of an ignored ROM write. $value and $address are hexadecimal.
debug-a8-fault-rom-text = SALLY wrote { $value } to { $address } while firmware ROM covered the RAM there. The write left the RAM unchanged.

# Context: Title for a write to cartridge control while the slot is empty. Room: ~48 characters.
debug-a8-fault-empty-cart = Write to an empty cartridge slot

# Context: Description of a write to an empty cartridge slot. $value and $address are hexadecimal.
debug-a8-fault-empty-cart-text = SALLY wrote { $value } to cartridge control address { $address } with no cartridge fitted.

# Context: Title for a CPU halted on JAM. Room: ~48 characters.
debug-a8-fault-jam = The CPU halted on a JAM opcode

# Context: Description of SALLY halting. $value and $address are hexadecimal.
debug-a8-fault-jam-text = SALLY fetched opcode { $value } at { $address } and halted until reset.
