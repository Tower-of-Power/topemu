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
error-intv-cart-jlp = This cartridge needs the JLP board, which is not emulated yet.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = Console
    .help = The console that runs the game. Each one needs its own Executive ROM. It changes the next time the game starts.
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II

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
