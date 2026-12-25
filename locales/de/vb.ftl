# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/vb.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Launch-failure reason: no Virtual Boy cartridge has this size; $size is the size in bytes as plain digits. Room: a paragraph.
error-vb-cart-size = Diese Datei hat { $size } Bytes. Das ist nicht die Größe eines Virtual-Boy-Moduls.
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed up. Room: ~28 characters.
control-vb-pad-left-up = Linkes Steuerkreuz: oben
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed down. Room: ~28 characters.
control-vb-pad-left-down = Linkes Steuerkreuz: unten
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed left. Room: ~28 characters.
control-vb-pad-left-left = Linkes Steuerkreuz: links
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed right. Room: ~28 characters.
control-vb-pad-left-right = Linkes Steuerkreuz: rechts
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed up. Room: ~28 characters.
control-vb-pad-right-up = Rechtes Steuerkreuz: oben
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed down. Room: ~28 characters.
control-vb-pad-right-down = Rechtes Steuerkreuz: unten
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed left. Room: ~28 characters.
control-vb-pad-right-left = Rechtes Steuerkreuz: links
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed right. Room: ~28 characters.
control-vb-pad-right-right = Rechtes Steuerkreuz: rechts
# Context: Virtual Boy setting: how the two pictures of the console, one for each eye, are shown. Room: ~28 characters.
option-vb-3d = 3-D-Bild
    .help = Wie das Bild für jedes Auge gezeigt wird. Bei den Brillen gehört das rote oder grüne Glas vor das linke Auge.
# Context: Virtual Boy 3-D picture choice: only the picture for the left eye. Room: ~28 characters.
option-vb-3d-left = Nur linkes Auge
# Context: Virtual Boy 3-D picture choice: only the picture for the right eye. Room: ~28 characters.
option-vb-3d-right = Nur rechtes Auge
# Context: Virtual Boy 3-D picture choice: both pictures next to each other. Room: ~28 characters.
option-vb-3d-side-by-side = Nebeneinander
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a blue lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-blue = Rot/Blau-Brille
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a cyan lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-cyan = Rot/Cyan-Brille
# Context: Virtual Boy 3-D picture choice: for glasses with a green and a magenta lens. Room: ~28 characters.
option-vb-3d-anaglyph-green-magenta = Grün/Magenta-Brille
# Context: Virtual Boy setting, on or off: exchange the pictures of the two eyes. Room: ~28 characters.
option-vb-swap-eyes = Augen tauschen
    .help = Zeigt das Bild des linken Auges dem rechten Auge und umgekehrt.
# Context: Virtual Boy setting: the colors the picture is shown in. Room: ~28 characters.
option-vb-tint = Bildfarbe
    .help = Die Farben des Bildes. Bilder für Farbbrillen verwenden Rot und Weiß nicht.
# Context: Virtual Boy picture color: red, as on the console. Room: ~28 characters.
option-vb-tint-red = Rot
# Context: Virtual Boy picture color: white and grays. Room: ~28 characters.
option-vb-tint-white = Weiß
# Context: Virtual Boy picture color: three colors on dark blue, one for each brightness level. Room: ~28 characters.
option-vb-tint-blue-pink-yellow = Blau, Rosa und Gelb
# Context: Virtual Boy picture color: three colors on dark green, one for each brightness level. Room: ~28 characters.
option-vb-tint-green-orange-cream = Grün, Orange und Creme
# Context: Virtual Boy picture color: three colors on dark purple, one for each brightness level. Room: ~28 characters.
option-vb-tint-purple-teal-gold = Lila, Türkis und Gold
# Context: Virtual Boy picture color: from dark to light blue, by brightness. Room: ~28 characters.
option-vb-tint-shades-blue = Blautöne
# Context: Virtual Boy picture color: from dark to light green, by brightness. Room: ~28 characters.
option-vb-tint-shades-green = Grüntöne
# Context: Virtual Boy picture color: from dark to light amber, by brightness. Room: ~28 characters.
option-vb-tint-shades-amber = Bernsteintöne
# Context: Virtual Boy setting, on or off: the emulator colors the parts of the picture; the console itself shows one color. Room: ~28 characters.
option-vb-auto-colour = Automatische Farben
    .help = Färbt das Bild nach seinen Teilen: Hintergründe nach Entfernung, Figuren nach der Palette, die ihnen das Spiel gibt. Die Konsole selbst zeigt nur eine Farbe.
# Context: Virtual Boy setting, on or off: use the player's color pack file, made for the VBoyColor project, for the running game. Room: ~28 characters.
option-vb-packs = Farbpaket
    .help = Färbt das Spiel mit deinem VBoyColor-Paket (.vbcp). Lege die Datei in den Paketordner oder mit gleichem Namen neben das Spiel. Teile ohne Farbe im Paket behalten die gewählte Farbpalette oder erhalten automatische Farben.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is not a pack of a known version; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unknown = Farbpaket { $file } nicht verwendet: Diese Version kann die Datei nicht lesen.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is too large; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-too-large = Farbpaket { $file } nicht verwendet: Die Datei ist zu groß.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is damaged; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-damaged = Farbpaket { $file } nicht verwendet: Die Datei ist beschädigt.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because it was made for another game; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-other-game = Farbpaket { $file } nicht verwendet: Es gehört zu einem anderen Spiel.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file cannot be read, and $reason says why; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unreadable = Farbpaket { $file } nicht verwendet: { $reason }

## The debugger.

# Context: Virtual Boy debugger, tab for the video chip. Room: ~16 characters.
debug-vb-video = Videochip
# Context: Virtual Boy debugger, video chip page, shown when there is no data yet. Room: a line.
debug-vb-video-none = Der Videochip ist an dieser Stelle nicht verfügbar.
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the left eye. Room: ~16 characters.
debug-vb-eye-left = Linkes Auge
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the right eye. Room: ~16 characters.
debug-vb-eye-right = Rechtes Auge
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one on the display now. Room: ~20 characters.
debug-vb-buffer-shown = Angezeigt
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one it draws now, to show it next. Room: ~20 characters.
debug-vb-buffer-drawn = Nächstes Bild
# Context: Virtual Boy debugger, video chip page, spoken name of the picture for one eye. Room: a line.
debug-vb-picture = Bild für ein Auge
# Context: Virtual Boy debugger, video chip page, heading over the color tables. Room: ~24 characters.
debug-vb-palettes = Paletten
# Context: Virtual Boy debugger, video chip page, heading over the list of the chip's registers. Room: ~24 characters.
debug-vb-registers = Register
# Context: Virtual Boy debugger, video chip page, heading over the table of worlds, the console's name for the 32 layers of the picture. Room: ~24 characters.
debug-vb-worlds = Welten (Ebenen)
# Context: Virtual Boy debugger, video chip page, heading over the list of objects, which are small movable pictures. The list has only those switched on; $count is how many. The chip has 1,024. Room: a line.
debug-vb-objects = Eingeschaltete Objekte: { $count } von 1024
# Context: Virtual Boy debugger, video chip page, one of the four groups of objects, $number is 0 to 3. The chip draws the objects of the group from number $first down to number $last. Room: a line.
debug-vb-group = Gruppe { $number }: Objekte { $first } bis { $last }
# Context: Virtual Boy debugger, video chip page, kind of a layer: a plain background. Room: ~16 characters.
debug-vb-mode-normal = Normal
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background whose lines are each moved sideways. Room: ~16 characters.
debug-vb-mode-h-bias = Zeilenversatz
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background that is turned, scaled or tilted. Room: ~16 characters.
debug-vb-mode-affine = Affin
# Context: Virtual Boy debugger, video chip page, kind of a layer: group $number of the objects, 0 to 3. Room: ~16 characters.
debug-vb-mode-group = Objekte { $number }
# Context: Virtual Boy debugger, tab for the sound chip (VSU). Room: ~16 characters.
debug-vb-sound = Soundchip
# Context: Virtual Boy debugger, sound chip page, shown when there is no data yet. Room: a line.
debug-vb-sound-none = Der Soundchip ist an dieser Stelle nicht verfügbar.
# Context: Virtual Boy debugger, sound chip page, heading over the six channels table. Room: ~24 characters.
debug-vb-sound-channels = Kanäle
# Context: Virtual Boy debugger, sound chip page, heading over channel 5 sweep and modulation. Room: ~28 characters.
debug-vb-sound-sweep = Sweep und Modulation (S5)
# Context: Virtual Boy debugger, sound chip page, heading over channel 6 noise generator. Room: ~24 characters.
debug-vb-sound-noise = Rauschen (S6)
# Context: Virtual Boy debugger, sound chip page, heading over the five wave tables. Room: ~24 characters.
debug-vb-sound-waves = Wellentabellen
# Context: Virtual Boy debugger, sound chip page, heading over the modulation table. Room: ~24 characters.
debug-vb-sound-modulation = Modulationstabelle
# Context: Virtual Boy debugger, tab for the board hardware (timer, controller port, link port). Room: ~16 characters.
debug-vb-hardware = Hardware
# Context: Virtual Boy debugger, hardware page, shown when there is no data yet. Room: a line.
debug-vb-hardware-none = Die Platinenhardware ist an dieser Stelle nicht verfügbar.
# Context: Virtual Boy debugger, hardware page, heading over interrupt request lines. Room: ~24 characters.
debug-vb-hw-interrupts = Interrupts
# Context: Virtual Boy debugger, hardware page, heading over the hardware timer. Room: ~24 characters.
debug-vb-hw-timer = Timer
# Context: Virtual Boy debugger, hardware page, heading over the game pad port. Room: ~24 characters.
debug-vb-hw-pad = Controller
# Context: Virtual Boy debugger, hardware page, checkbox toggling the controller low-battery flag. Room: ~32 characters.
debug-vb-low-battery = Schwache Batterie
# Context: Virtual Boy debugger, hardware page, heading over the link port. Room: ~24 characters.
debug-vb-hw-link = Link-Anschluss
# Context: Virtual Boy debugger, hardware page, heading over cartridge wait control. Room: ~24 characters.
debug-vb-hw-wait = Wartesteuerung
