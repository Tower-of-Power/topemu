# SPDX-License-Identifier: MPL-2.0
### Bandai WonderSwan, WonderSwan Color and SwanCrystal.

# Context: Console model for the next launch. Room: ~28 characters.
option-wswan-model = Konsole
    .help = Die automatische Auswahl verwendet die Farbkennung im Modulheader.
# Context: Choose the console from the cartridge header. Room: ~28 characters.
option-wswan-model-auto = Automatisch
# Context: Original monochrome console. Keep the product name.
option-wswan-model-swan = WonderSwan
# Context: First color console. Keep the product name.
option-wswan-model-color = WonderSwan Color
# Context: Console with a TFT display. Keep the product name.
option-wswan-model-crystal = SwanCrystal
# Context: Saves tab. Owner settings shared by games on this console. Room: ~28 characters.
console-memory-wswan-eeprom = Konsolen-EEPROM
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
control-wswan-console-sound = Ton

# Context: Video tab. How the player holds the handheld. Room: ~28 characters.
option-wswan-orientation = Ausrichtung
    .help = Bildschirm und Steuerung gemeinsam drehen. Bei Automatik bestimmt das Spiel die Richtung.
# Context: Follow the cartridge and the game's panel icons. Room: ~24 characters.
option-wswan-orientation-auto = Automatisch
# Context: Landscape grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-horizontal = Querformat
# Context: Portrait grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-vertical = Hochformat
# Context: Audio tab. The emulated console's sound jack. Room: ~28 characters.
option-wswan-output = Tonausgabe
    .help = Stereokopfhörer oder den Mono-Lautsprecher der Konsole verwenden.
# Context: Stereo output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-headphones = Kopfhörer
# Context: Mono output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-speaker = Lautsprecher
# Context: Controls section for the horizontal grip. Room: ~28 characters.
controls-wswan-horizontal = Tasten · Querformat
# Context: Controls section for the vertical grip. Room: ~28 characters.
controls-wswan-vertical = Tasten · Hochformat
# Context: Sleep indicator on the handheld panel. Room: ~16 characters.
wswan-panel-sleep = Ruhemodus
# Context: Cartridge indicator on the handheld panel. Room: ~16 characters.
wswan-panel-cartridge = Modul
# Context: Speaker volume on the handheld panel. $level is a number from 0 to 3. Room: ~20 characters.
wswan-panel-volume = Lautstärke { $level }
# Context: Status tooltip. $lights lists the lit icons on the handheld panel. Room: a line.
wswan-panel-lights = Anzeigen · { $lights }
# Context: No named icon is lit on the handheld panel. Room: ~16 characters.
wswan-panel-none = Keine
# Context: Largest of three independent panel indicators. Room: ~24 characters.
wswan-panel-large = Großer Kreis
# Context: Middle panel indicator. Room: ~24 characters.
wswan-panel-medium = Mittlerer Kreis
# Context: Smallest panel indicator. Room: ~24 characters.
wswan-panel-small = Kleiner Kreis
# Context: Launch failure for an undersized cartridge image. Room: a sentence.
error-wswan-cartridge = Ein WonderSwan-Modulabbild muss mindestens 64 KiB groß sein.
