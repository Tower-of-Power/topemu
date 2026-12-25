# SPDX-License-Identifier: MPL-2.0
### Text specific to the Nintendo Virtual Boy.

# Context: Launch-failure reason: no Virtual Boy cartridge has this size; $size is the size in bytes as plain digits. Room: a paragraph.
error-vb-cart-size = This file is { $size } bytes, which is not the size of a Virtual Boy cartridge.
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed up. Room: ~28 characters.
control-vb-pad-left-up = Left pad up
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed down. Room: ~28 characters.
control-vb-pad-left-down = Left pad down
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed left. Room: ~28 characters.
control-vb-pad-left-left = Left pad left
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed right. Room: ~28 characters.
control-vb-pad-left-right = Left pad right
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed up. Room: ~28 characters.
control-vb-pad-right-up = Right pad up
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed down. Room: ~28 characters.
control-vb-pad-right-down = Right pad down
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed left. Room: ~28 characters.
control-vb-pad-right-left = Right pad left
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed right. Room: ~28 characters.
control-vb-pad-right-right = Right pad right
# Context: Virtual Boy setting: how the two pictures of the console, one for each eye, are shown. Room: ~28 characters.
option-vb-3d = 3-D picture
    .help = How the picture for each eye is shown. For the glasses, the red or green lens goes over your left eye.
# Context: Virtual Boy 3-D picture choice: only the picture for the left eye. Room: ~28 characters.
option-vb-3d-left = Left eye only
# Context: Virtual Boy 3-D picture choice: only the picture for the right eye. Room: ~28 characters.
option-vb-3d-right = Right eye only
# Context: Virtual Boy 3-D picture choice: both pictures next to each other. Room: ~28 characters.
option-vb-3d-side-by-side = Side by side
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a blue lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-blue = Red/blue glasses
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a cyan lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-cyan = Red/cyan glasses
# Context: Virtual Boy 3-D picture choice: for glasses with a green and a magenta lens. Room: ~28 characters.
option-vb-3d-anaglyph-green-magenta = Green/magenta glasses
# Context: Virtual Boy setting, on or off: exchange the pictures of the two eyes. Room: ~28 characters.
option-vb-swap-eyes = Swap eyes
    .help = Shows the left-eye picture to the right eye and the other way round.
# Context: Virtual Boy setting: the colors the picture is shown in. Room: ~28 characters.
option-vb-tint = Picture color
    .help = The colors of the picture. Pictures for colored glasses do not use red and white.
# Context: Virtual Boy picture color: red, as on the console. Room: ~28 characters.
option-vb-tint-red = Red
# Context: Virtual Boy picture color: white and grays. Room: ~28 characters.
option-vb-tint-white = White
# Context: Virtual Boy picture color: three colors on dark blue, one for each brightness level. Room: ~28 characters.
option-vb-tint-blue-pink-yellow = Blue, pink and yellow
# Context: Virtual Boy picture color: three colors on dark green, one for each brightness level. Room: ~28 characters.
option-vb-tint-green-orange-cream = Green, orange and cream
# Context: Virtual Boy picture color: three colors on dark purple, one for each brightness level. Room: ~28 characters.
option-vb-tint-purple-teal-gold = Purple, teal and gold
# Context: Virtual Boy picture color: from dark to light blue, by brightness. Room: ~28 characters.
option-vb-tint-shades-blue = Shades of blue
# Context: Virtual Boy picture color: from dark to light green, by brightness. Room: ~28 characters.
option-vb-tint-shades-green = Shades of green
# Context: Virtual Boy picture color: from dark to light amber, by brightness. Room: ~28 characters.
option-vb-tint-shades-amber = Shades of amber
# Context: Virtual Boy setting, on or off: the emulator colors the parts of the picture; the console itself shows one color. Room: ~28 characters.
option-vb-auto-colour = Automatic colors
    .help = Colors the picture by its parts: backgrounds by distance, characters by the palette the game gives them. The console itself shows one color only.
# Context: Virtual Boy setting, on or off: use the player's color pack file, made for the VBoyColor project, for the running game. Room: ~28 characters.
option-vb-packs = Color pack
    .help = Colors the game with your VBoyColor pack (.vbcp). Put the file in the Packs folder, or beside the game with the same name. Parts without a color in the pack keep the color set you chose, or get automatic colors.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is not a pack of a known version; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unknown = Color pack { $file } not used: it is not a pack this version can read.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is too large; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-too-large = Color pack { $file } not used: the file is too large.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is damaged; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-damaged = Color pack { $file } not used: the file is damaged.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because it was made for another game; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-other-game = Color pack { $file } not used: it is for another game.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file cannot be read, and $reason says why; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unreadable = Color pack { $file } not used: { $reason }

## The debugger.

# Context: Virtual Boy debugger, tab for the video chip. Room: ~16 characters.
debug-vb-video = Video chip
# Context: Virtual Boy debugger, video chip page, shown when there is no data yet. Room: a line.
debug-vb-video-none = The video chip is unavailable at this point.
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the left eye. Room: ~16 characters.
debug-vb-eye-left = Left eye
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the right eye. Room: ~16 characters.
debug-vb-eye-right = Right eye
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one on the display now. Room: ~20 characters.
debug-vb-buffer-shown = On display
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one it draws now, to show it next. Room: ~20 characters.
debug-vb-buffer-drawn = Next picture
# Context: Virtual Boy debugger, video chip page, spoken name of the picture for one eye. Room: a line.
debug-vb-picture = Picture for one eye
# Context: Virtual Boy debugger, video chip page, heading over the color tables. Room: ~24 characters.
debug-vb-palettes = Palettes
# Context: Virtual Boy debugger, video chip page, heading over the list of the chip's registers. Room: ~24 characters.
debug-vb-registers = Registers
# Context: Virtual Boy debugger, video chip page, heading over the table of worlds, the console's name for the 32 layers of the picture. Room: ~24 characters.
debug-vb-worlds = Worlds (layers)
# Context: Virtual Boy debugger, video chip page, heading over the list of objects, which are small movable pictures. The list has only those switched on; $count is how many. The chip has 1,024. Room: a line.
debug-vb-objects = Objects switched on: { $count } of 1024
# Context: Virtual Boy debugger, video chip page, one of the four groups of objects, $number is 0 to 3. The chip draws the objects of the group from number $first down to number $last. Room: a line.
debug-vb-group = Group { $number }: objects { $first } to { $last }
# Context: Virtual Boy debugger, video chip page, kind of a layer: a plain background. Room: ~16 characters.
debug-vb-mode-normal = Normal
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background whose lines are each moved sideways. Room: ~16 characters.
debug-vb-mode-h-bias = Line shift
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background that is turned, scaled or tilted. Room: ~16 characters.
debug-vb-mode-affine = Affine
# Context: Virtual Boy debugger, video chip page, kind of a layer: group $number of the objects, 0 to 3. Room: ~16 characters.
debug-vb-mode-group = Objects { $number }
# Context: Virtual Boy debugger, tab for the sound chip (VSU). Room: ~16 characters.
debug-vb-sound = Sound chip
# Context: Virtual Boy debugger, sound chip page, shown when there is no data yet. Room: a line.
debug-vb-sound-none = The sound chip is unavailable at this point.
# Context: Virtual Boy debugger, sound chip page, heading over the six channels table. Room: ~24 characters.
debug-vb-sound-channels = Channels
# Context: Virtual Boy debugger, sound chip page, heading over channel 5 sweep and modulation. Room: ~28 characters.
debug-vb-sound-sweep = Sweep and modulation (S5)
# Context: Virtual Boy debugger, sound chip page, heading over channel 6 noise generator. Room: ~24 characters.
debug-vb-sound-noise = Noise (S6)
# Context: Virtual Boy debugger, sound chip page, heading over the five wave tables. Room: ~24 characters.
debug-vb-sound-waves = Wave tables
# Context: Virtual Boy debugger, sound chip page, heading over the modulation table. Room: ~24 characters.
debug-vb-sound-modulation = Modulation table
# Context: Virtual Boy debugger, tab for the board hardware (timer, controller port, link port). Room: ~16 characters.
debug-vb-hardware = Hardware
# Context: Virtual Boy debugger, hardware page, shown when there is no data yet. Room: a line.
debug-vb-hardware-none = Board hardware is unavailable at this point.
# Context: Virtual Boy debugger, hardware page, heading over interrupt request lines. Room: ~24 characters.
debug-vb-hw-interrupts = Interrupts
# Context: Virtual Boy debugger, hardware page, heading over the hardware timer. Room: ~24 characters.
debug-vb-hw-timer = Timer
# Context: Virtual Boy debugger, hardware page, heading over the game pad port. Room: ~24 characters.
debug-vb-hw-pad = Game pad
# Context: Virtual Boy debugger, hardware page, checkbox toggling the controller low-battery flag. Room: ~32 characters.
debug-vb-low-battery = Low battery flag
# Context: Virtual Boy debugger, hardware page, heading over the link port. Room: ~24 characters.
debug-vb-hw-link = Link port
# Context: Virtual Boy debugger, hardware page, heading over cartridge wait control. Room: ~24 characters.
debug-vb-hw-wait = Wait control
