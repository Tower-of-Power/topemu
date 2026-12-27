# SPDX-License-Identifier: MPL-2.0
### Bandai WonderSwan, WonderSwan Color and SwanCrystal.

# Context: Console model for the next launch. Room: ~28 characters.
option-wswan-model = Consola
    .help = El modo automático usa el indicador de color de la cabecera del cartucho.
# Context: Choose the console from the cartridge header. Room: ~28 characters.
option-wswan-model-auto = Automática
# Context: Original monochrome console. Keep the product name.
option-wswan-model-swan = WonderSwan
# Context: First color console. Keep the product name.
option-wswan-model-color = WonderSwan Color
# Context: Console with a TFT display. Keep the product name.
option-wswan-model-crystal = SwanCrystal
# Context: Saves tab. Owner settings shared by games on this console. Room: ~28 characters.
console-memory-wswan-eeprom = EEPROM interna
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
control-wswan-keys-start = Inicio
# Context: Console button that cycles the sound level. Room: ~20 characters.
control-wswan-console-sound = Sonido

# Context: Video tab. How the player holds the handheld. Room: ~28 characters.
option-wswan-orientation = Orientación
    .help = Gira la pantalla y los controles a la vez. El modo automático sigue al juego.
# Context: Follow the cartridge and the game's panel icons. Room: ~24 characters.
option-wswan-orientation-auto = Automática
# Context: Landscape grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-horizontal = Horizontal
# Context: Portrait grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-vertical = Vertical
# Context: Audio tab. The emulated console's sound jack. Room: ~28 characters.
option-wswan-output = Salida de sonido
    .help = Usa auriculares estéreo o el altavoz mono de la consola.
# Context: Stereo output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-headphones = Auriculares
# Context: Mono output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-speaker = Altavoz
# Context: Controls section for the horizontal grip. Room: ~28 characters.
controls-wswan-horizontal = Botones · Horizontal
# Context: Controls section for the vertical grip. Room: ~28 characters.
controls-wswan-vertical = Botones · Vertical
# Context: Sleep indicator on the handheld panel. Room: ~16 characters.
wswan-panel-sleep = Reposo
# Context: Cartridge indicator on the handheld panel. Room: ~16 characters.
wswan-panel-cartridge = Cartucho
# Context: Speaker volume on the handheld panel. $level is a number from 0 to 3. Room: ~20 characters.
wswan-panel-volume = Volumen { $level }
# Context: Status tooltip. $lights lists the lit icons on the handheld panel. Room: a line.
wswan-panel-lights = Luces del panel · { $lights }
# Context: No named icon is lit on the handheld panel. Room: ~16 characters.
wswan-panel-none = Ninguno
# Context: Largest of three independent panel indicators. Room: ~24 characters.
wswan-panel-large = Círculo grande
# Context: Middle panel indicator. Room: ~24 characters.
wswan-panel-medium = Círculo mediano
# Context: Smallest panel indicator. Room: ~24 characters.
wswan-panel-small = Círculo pequeño
# Context: Launch failure for an undersized cartridge image. Room: a sentence.
error-wswan-cartridge = La imagen del cartucho de WonderSwan debe tener al menos 64 KiB.
