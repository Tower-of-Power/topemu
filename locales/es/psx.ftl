# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/psx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Japan. Room: ~40 characters.
settings-bios-slot-psx-bios-japan = BIOS de PlayStation · Japón
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in North America. Room: ~40 characters.
settings-bios-slot-psx-bios-usa = BIOS de PlayStation · Norteamérica
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Europe. Room: ~40 characters.
settings-bios-slot-psx-bios-europe = BIOS de PlayStation · Europa
# Context: Launch-failure reason: the system ROM of the console's region was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-psx-firmware-missing = Este disco necesita la BIOS de la propia consola, que no se ha encontrado: { $slot }, { $size } bytes, con uno de estos SHA-1: { $sha1 }. Añádela en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for the PlayStation system ROM cannot be used; $slot, $size and $sha1 as in error-psx-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-psx-firmware-unusable = El archivo elegido para { $slot } no se puede usar. Debe tener { $size } bytes y uno de estos SHA-1: { $sha1 }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-psx-no-disc = La PlayStation se inicia con un disco. Abre una imagen de disco.
# Context: Launch-failure reason: a numbered set or a playlist of PlayStation discs has a disc of another console. Room: a paragraph.
error-psx-disc-foreign = Un disco de este conjunto es de otro sistema.
# Context: PlayStation setting: the sales region of the console. Room: ~28 characters.
option-psx-region = Región de la consola
    .help = La región de la consola. Una consola solo lee los discos de su propia región. Cada región necesita su propia BIOS. Cambia la próxima vez que se inicie el juego.
# Context: PlayStation console region choice: the region that the disc names. Room: ~28 characters.
option-psx-region-auto = Automática
# Context: PlayStation console region choice. Room: ~28 characters.
option-psx-region-japan = Japón
# Context: PlayStation console region choice: the United States and Canada. Room: ~28 characters.
option-psx-region-usa = Norteamérica
# Context: PlayStation console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-psx-region-europe = Europa
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-1 = Ranura de tarjeta de memoria 1
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-2 = Ranura de tarjeta de memoria 2
# Context: PlayStation Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-psx-interlace = Presentación entrelazada
    .help = Weave une dos campos en una imagen más nítida y muestra efecto peine en movimiento. Bob y Campo único muestran cada campo por separado.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-single = Campo único

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-psx = PlayStation
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-psx-retail = modelo comercial
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-north-america = Norteamérica
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-europe = Europa
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-japan = la BIOS del sistema
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-usa = la BIOS del sistema
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-europe = la BIOS del sistema
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-0 = la versión 1.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-1 = la versión 1.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-0 = la versión 2.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-1 = la versión 2.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-2 = la versión 2.2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-3-0 = la versión 3.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-0 = la versión 4.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-1 = la versión 4.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-3 = la versión 4.3
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-4 = la versión 4.4
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-5 = la versión 4.5
