# SPDX-License-Identifier: MPL-2.0
### Text specific to the Mattel Intellivision.

# Context: BIOS page and launch-failure text: name of the system ROM (called the Executive) of the first Intellivision. Room: ~40 characters.
settings-bios-slot-intv-exec = Intellivision Executive ROM
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision that Sears sold. Room: ~40 characters.
settings-bios-slot-intv-exec-sears = Sears Executive ROM
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision II. Room: ~40 characters.
settings-bios-slot-intv-exec-2 = Intellivision II Executive ROM
# Context: BIOS page and launch-failure text: name of the ROM that holds the Intellivision's letters and shapes. Room: ~40 characters.
settings-bios-slot-intv-grom = Intellivision graphics ROM
# Context: BIOS page and launch error, resident speech ROM of the optional Intellivoice. Room for about 40 characters.
settings-bios-slot-intv-speech = Intellivoice speech ROM
# Context: BIOS page, description of the speech image. Room for one line.
settings-bios-detail-intv-speech = The 2,048-byte ROM inside the SP0256-012 speech processor.
# Context: One firmware image in error-intv-firmware-missing and error-intv-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-intv-firmware-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the ROM images of the chosen Intellivision model were not found; $images lists them, each as error-intv-firmware-image. Room: a paragraph.
error-intv-firmware-missing = Intellivision games need the console's own ROM images. Not found: { $images }. Add them in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for an Intellivision ROM slot cannot be used; $image is error-intv-firmware-image and $detail a technical sentence. Room: a paragraph.
error-intv-firmware-unusable = The file chosen for this Intellivision ROM image cannot be used: { $image }. Choose the right one in Settings → BIOS. { $detail }
# Context: Launch-failure reason: the file is empty, too large or an odd number of bytes; $size is the size in bytes as plain digits. Room: a paragraph.
error-intv-cart-size = This file is { $size } bytes, which is not the size of an Intellivision cartridge.
# Context: Launch-failure reason: a cartridge file in the Intellicart container (.rom, or .bin) ends too early or fails its checksum. Room: a paragraph.
error-intv-cart-damaged = This cartridge file is damaged or incomplete.
# Context: Launch-failure reason: the .cfg text file next to the cartridge file, which says where its parts go in memory, has a mistake or asks for something unsupported. Room: a paragraph.
error-intv-cart-description = The .cfg file next to this cartridge cannot be used. Correct it, or move it away to start the game without it.
# Context: Launch-failure reason: the memory layout of the cartridge asks for more than the file has or uses addresses of the console. Room: a paragraph.
error-intv-cart-map = The memory map of this cartridge does not fit its file or the console.
# Context: Launch-failure reason: the cartridge is made for JLP, a modern cartridge board with extra memory. JLP is its name. Room: a paragraph.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = Console
    .help = The console that runs the game. Each one needs its own Executive ROM. It changes the next time the game starts.
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II
# Context: Console setting for the optional speech module. Intellivoice is the product name.
option-intv-voice = Intellivoice
    .help = Plug in the speech module. Add its speech ROM in Settings → BIOS.
# Context: Board status when the speech module is attached.
intv-voice-connected = Intellivoice connected.
# Context: Board status when the cartridge supports speech but the module is unplugged.
intv-voice-disconnected = This cartridge uses speech. Turn on Intellivoice in the console settings to hear it.
# Context: Intellivision setting: which boot firmware starts the console, the original ROMs or the free replacement that comes with TopEmu. Hardcore, Ranked and Verify are mode names. Room: ~28 characters.
option-intv-firmware = Boot firmware
    .help = Homebrew that does not use the original ROMs can start on TopEmu's open boot firmware. By default it only stands in when they are missing. Games of the original era need them. Hardcore, Ranked and Verify are not available with the open firmware. It changes the next time the game starts.
# Context: Intellivision boot firmware choice, the default: the original ROMs, and the open firmware only if they are missing and the game can run without them. Room: ~28 characters.
option-intv-firmware-auto = Original ROMs if present
# Context: Intellivision boot firmware choice: use the open firmware even if the original ROMs are there. Room: ~28 characters.
option-intv-firmware-open = Always open
# Context: Board status when the console runs on the open boot firmware that comes with TopEmu. Room: a line or two.
intv-open-firmware = Running on TopEmu's open boot firmware instead of the original ROMs. Hardcore, Ranked and Verify are not available.
# Context: Controls page: horizontal axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-x = Disc left and right
# Context: Controls page: vertical axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-y = Disc up and down
# Context: Intellivision status chip. $keys names bound keys and $panel the keypad panel. Some games also start with the controller disc. Room: ~55 characters.
shell-chip-start-keys-intv-hand = Start with { $keys } or the disc · { $panel }
# Context: Controls page: the two upper side action buttons on the Intellivision hand controller (wired as one contact). Room: ~28 characters.
control-intv-hand-top = Top buttons
# Context: Controls page: the lower left side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-left = Bottom left button
# Context: Controls page: the lower right side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-right = Bottom right button

## The debugger.

# Context: Intellivision debugger, video chip pages, shown when there is no data yet. Room: a line.
debug-intv-none = The video chip is unavailable at this point.
# Context: Intellivision debugger, tab with the picture made of cards behind the objects; also the name of that picture in a list of what an object touched. Room: ~16 characters.
debug-intv-background = Background
# Context: Intellivision debugger, tab with every card. A card is a picture of 8 by 8 pixels, the console's word for a tile. Room: ~16 characters.
debug-intv-cards = Cards
# Context: Intellivision debugger, tab with the eight moving objects (sprites). Room: ~16 characters.
debug-intv-objects = Objects
# Context: Intellivision debugger, tab that shows how far the video chip is in the present frame. Room: ~16 characters.
debug-intv-frame = Frame timing
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-yes = Yes
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-no = No
# Context: Intellivision debugger, background page: the mode in which the background colours come from a stack of four colours. Room: a line.
debug-intv-colour-stack = Colour stack mode
# Context: Intellivision debugger, background page: the mode in which each card has its own foreground and background colour. Room: a line.
debug-intv-two-colours = Foreground and background mode
# Context: Intellivision debugger, background page, name before the four colours of the stack. Room: ~16 characters.
debug-intv-stack = Colour stack
# Context: Intellivision debugger, name before the border's colour; also the border in a list of what an object touched. Room: ~16 characters.
debug-intv-border = Border
# Context: Intellivision debugger, background page: how many pixels the picture moves, and whether the border hides the first column and row of cards. $column and $row are Yes or No. Room: a line.
debug-intv-scroll = Moved right: { $right } · Moved down: { $down } · First column hidden: { $column } · First row hidden: { $row }
# Context: Intellivision debugger, background and card pages: hint under the picture. Room: a line.
debug-intv-point = Point at a card to see its details.
# Context: Intellivision debugger, background page, the place under the pointer: its column and row, the address of its word and the word, both hexadecimal. Room: a line.
debug-intv-cell = Column { $column }, row { $row } · Address { $address } · Word { $word }
# Context: Intellivision debugger, background page, the card under the pointer with the numbers of its two colours. Room: a line.
debug-intv-cell-card = Card { $card } · Foreground colour { $foreground } · Background colour { $background }
# Context: Intellivision debugger, background page, note on the card under the pointer: from here on the next colour of the stack is the background colour. Room: a line.
debug-intv-cell-advances = The colour stack moves to its next colour here.
# Context: Intellivision debugger, background page, a place with four coloured squares instead of a card; $colours are four colour numbers. Room: a line.
debug-intv-cell-squares = Squares with colours { $colours } · Background colour { $background }
# Context: Intellivision debugger, card page, heading over the cards of the graphics ROM. Room: ~24 characters.
debug-intv-graphics-rom = Graphics ROM
# Context: Intellivision debugger, card page, heading over the cards of the graphics RAM. Room: ~24 characters.
debug-intv-graphics-ram = Graphics RAM
# Context: Intellivision debugger, card page, the card under the pointer and its hexadecimal address. Room: a line.
debug-intv-card = Card { $card } · Address { $address }
# Context: Intellivision debugger, object page, one of the eight objects in a list of what an object touched. Room: ~12 characters.
debug-intv-object = Object { $number }
# Context: Intellivision debugger, object page, number of the object's card and of its colour. Room: ~24 characters.
debug-intv-object-card = Card { $card } · Colour { $colour }
# Context: Intellivision debugger, object page, what the object has touched since the program cleared the list. Room: a line.
debug-intv-touched = Touched: { $objects }
# Context: Intellivision debugger, object page, note on an object that is switched off. Room: ~24 characters.
debug-intv-object-off = Off
# Context: Intellivision debugger, object page, note on an object that is on but not drawn. Room: ~24 characters.
debug-intv-object-hidden = Not drawn
# Context: Intellivision debugger, object page, note on an object that takes no part in collisions. Room: ~24 characters.
debug-intv-object-passes = No collisions
# Context: Intellivision debugger, object page, note on an object that the background covers. Room: ~24 characters.
debug-intv-object-behind = Behind the background
# Context: Intellivision debugger, object page, note on an object drawn with left and right swapped. Room: ~24 characters.
debug-intv-mirror-x = Mirrored left to right
# Context: Intellivision debugger, object page, note on an object drawn upside down. Room: ~24 characters.
debug-intv-mirror-y = Mirrored top to bottom
# Context: Intellivision debugger, frame page: machine cycles and scan lines since the video chip asked for its interrupt. Room: a line.
debug-intv-position = Cycle { $cycle } of { $cycles } · Line { $line } after the interrupt request
# Context: Intellivision debugger, frame page: what the processor can use now; $parts is a dash or a list of debug-intv-registers and debug-intv-graphics. Room: a line.
debug-intv-reach = The processor can reach: { $parts }
# Context: Intellivision debugger, frame page: the registers of the video chip, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-registers = Registers
# Context: Intellivision debugger, frame page: the graphics ROM and RAM, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-graphics = Graphics memory
# Context: Intellivision debugger, frame page, legend of the frame bar: the times when the video chip stops the processor to read a row of cards. Room: ~32 characters.
debug-intv-row-requests = Bus requests for rows
# Context: Intellivision debugger, frame page: whether the program asked for a picture, whether the frame has one, and whether the interrupt request is on. Each value is Yes or No. Room: a line.
debug-intv-picture = Picture asked for: { $requested } · Picture shown: { $picture } · Interrupt request: { $interrupt }
# Context: Intellivision debugger, frame page: the video chip is not asking for the bus now. Room: a line.
debug-intv-bus-none = No bus request
# Context: Intellivision debugger, frame page: the video chip asks the processor for the bus; $cycles is what is left of the request and $granted is Yes or No. Room: a line.
debug-intv-bus = Bus request, cycles left: { $cycles } · Granted in time: { $granted }
# Context: Intellivision debugger, frame page: the row of cards drawn last, the row of the background table that is read next and the present entry of the colour stack, all counted from 0. Room: a line.
debug-intv-rows = Last row drawn: { $row } · Next row of the table: { $table } · Colour stack entry: { $entry }
# Context: Intellivision debugger, frame page: how many rows of cards the picture moved down in this frame because the processor gave the bus too late. Room: a line.
debug-intv-late = Rows the picture moved down because the bus came late: { $rows }
# Context: Intellivision debugger, frame page, heading over the background words of the row of cards drawn last. Room: ~32 characters.
debug-intv-words = Words of the last row
# Context: Intellivision debugger, tab with the AY-3-8914 sound chip. Room: ~16 characters.
debug-intv-sound = Sound
# Context: Intellivision debugger, sound page, shown when there is no data yet. Room: a line.
debug-intv-sound-none = The sound chip is unavailable at this point.
# Context: Intellivision debugger, sound page, heading for the main console sound chip. Room: ~28 characters.
debug-intv-sound-main = Console AY-3-8914
# Context: Intellivision debugger, sound page, input clock in Hz and combined channel sum. Room: a line.
debug-intv-sound-clock = Clock: { $clock } Hz · Mix sum: { $mix }
# Context: Intellivision debugger, sound page, table column header for channels A, B, C. Room: ~12 characters.
debug-intv-sound-channel = Channel
# Context: Intellivision debugger, sound page, table column header for raw and effective tone period. Room: ~16 characters.
debug-intv-sound-period = Period
# Context: Intellivision debugger, sound page, table column header for frequency and note name. Room: ~16 characters.
debug-intv-sound-pitch = Pitch
# Context: Intellivision debugger, sound page, table column header for tone and noise mixer gates. Room: ~16 characters.
debug-intv-sound-gates = Gates
# Context: Intellivision debugger, sound page, table column header for volume or envelope mode. Room: ~16 characters.
debug-intv-sound-level = Level
# Context: Intellivision debugger, sound page, table column header for current DAC output. Room: ~12 characters.
debug-intv-sound-output = Output
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave high. Room: ~12 characters.
debug-intv-sound-tone-high = Tone (high)
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave low. Room: ~12 characters.
debug-intv-sound-tone-low = Tone (low)
# Context: Intellivision debugger, sound page, noise mixer gate enabled. Room: ~12 characters.
debug-intv-sound-noise-gate = Noise
# Context: Intellivision debugger, sound page, channel using a fixed volume level (0 to 15) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-fixed = Fixed { $level } ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by the envelope at full scale and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env = Env ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by an attenuated envelope (divided by 2 or 4) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env-shift = Env ÷{ $divisor } ({ $raw })
# Context: Intellivision debugger, sound page, section heading for the noise generator. Room: ~20 characters.
debug-intv-sound-noise = Noise generator
# Context: Intellivision debugger, sound page, noise generator raw period, effective period and LFSR hex value. Room: a line.
debug-intv-sound-noise-state = Period: { $raw } (effective { $period }) · LFSR: { $lfsr }
# Context: Intellivision debugger, sound page, section heading for the envelope generator. Room: ~20 characters.
debug-intv-sound-envelope = Envelope generator
# Context: Intellivision debugger, sound page, envelope period, shape flags, current level and state. Room: a line.
debug-intv-sound-envelope-state = Period: { $period } · Shape: { $shape } · Level: { $level } · { $state }
# Context: Intellivision debugger, sound page, envelope generator is ascending. Room: ~12 characters.
debug-intv-sound-env-rising = Rising
# Context: Intellivision debugger, sound page, envelope generator is descending. Room: ~12 characters.
debug-intv-sound-env-falling = Falling
# Context: Intellivision debugger, sound page, envelope generator is held. Room: ~12 characters.
debug-intv-sound-env-held = Held
# Context: Intellivision debugger, sound page, section heading for the two controller I/O ports. Room: ~20 characters.
debug-intv-sound-ports = I/O ports
# Context: Intellivision debugger, sound page, I/O port configured as input. Room: ~10 characters.
debug-intv-sound-port-in = Input
# Context: Intellivision debugger, sound page, I/O port configured as output. Room: ~10 characters.
debug-intv-sound-port-out = Output
# Context: Intellivision debugger, sound page, one I/O port line with port letter, bus address, direction and hex byte. Room: a line.
debug-intv-sound-port-row = Port { $port } ({ $address }): { $direction } · { $value }
# Context: Intellivision debugger, sound page, section heading for raw registers in machine bus address order. Room: ~32 characters.
debug-intv-sound-registers = Registers (bus address order)
