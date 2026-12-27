# SPDX-License-Identifier: MPL-2.0
### Bandai WonderSwan, WonderSwan Color and SwanCrystal.

# Context: Console model for the next launch. Room: ~28 characters.
option-wswan-model = Console
    .help = Automatic uses the color flag in the cartridge header.
# Context: Choose the console from the cartridge header. Room: ~28 characters.
option-wswan-model-auto = Automatic
# Context: Original monochrome console. Keep the product name.
option-wswan-model-swan = WonderSwan
# Context: First color console. Keep the product name.
option-wswan-model-color = WonderSwan Color
# Context: Console with a TFT display. Keep the product name.
option-wswan-model-crystal = SwanCrystal
# Context: Saves tab. Owner settings shared by games on this console. Room: ~28 characters.
console-memory-wswan-eeprom = Console EEPROM
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x1 = X1
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x2 = X2
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x3 = X3
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x4 = X4
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y1 = Y1
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y2 = Y2
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y3 = Y3
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y4 = Y4
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-a = A
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-b = B
# Context: Start key on the handheld. Room: ~20 characters.
control-wswan-keys-start = Start
# Context: Console button that cycles the sound level. Room: ~20 characters.
control-wswan-console-sound = Sound

# Context: Video tab. How the player holds the handheld. Room: ~28 characters.
option-wswan-orientation = Orientation
    .help = Turn the screen and controls together. Automatic follows the game.
# Context: Follow the cartridge and the game's panel icons. Room: ~24 characters.
option-wswan-orientation-auto = Automatic
# Context: Landscape grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-horizontal = Horizontal
# Context: Portrait grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-vertical = Vertical
# Context: Audio tab. The emulated console's sound jack. Room: ~28 characters.
option-wswan-output = Sound output
    .help = Use stereo headphones or the console's mono speaker.
# Context: Stereo output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-headphones = Headphones
# Context: Mono output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-speaker = Speaker
# Context: Controls section for the horizontal grip. Room: ~28 characters.
controls-wswan-horizontal = Keys · Horizontal
# Context: Controls section for the vertical grip. Room: ~28 characters.
controls-wswan-vertical = Keys · Vertical
# Context: Sleep indicator on the handheld panel. Room: ~16 characters.
wswan-panel-sleep = Sleep
# Context: Cartridge indicator on the handheld panel. Room: ~16 characters.
wswan-panel-cartridge = Cartridge
# Context: Speaker volume on the handheld panel. $level is a number from 0 to 3. Room: ~20 characters.
wswan-panel-volume = Volume { $level }
# Context: Status tooltip. $lights lists the lit icons on the handheld panel. Room: a line.
wswan-panel-lights = Panel lights · { $lights }
# Context: No named icon is lit on the handheld panel. Room: ~16 characters.
wswan-panel-none = None
# Context: Largest of three independent panel indicators. Room: ~24 characters.
wswan-panel-large = Large circle
# Context: Middle panel indicator. Room: ~24 characters.
wswan-panel-medium = Medium circle
# Context: Smallest panel indicator. Room: ~24 characters.
wswan-panel-small = Small circle
# Context: Launch failure for an undersized cartridge image. Room: a sentence.
error-wswan-cartridge = A WonderSwan cartridge image needs at least 64 KiB.
