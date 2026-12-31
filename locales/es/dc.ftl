# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = ROM de arranque de Dreamcast
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = Este disco necesita la ROM de arranque de la consola, que no se encontró: { $slot }, { $size } bytes, con uno de estos resúmenes SHA-1: { $sha1 }. Añádela en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = El archivo elegido para { $slot } no se puede usar. Debe tener { $size } bytes y uno de estos resúmenes SHA-1: { $sha1 }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = Dreamcast arranca con un disco. Abre una imagen de disco.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = Un disco de este conjunto pertenece a otro sistema.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Región de la consola
    .help = La opción automática usa la región del disco si está disponible. Si no, usa Norteamérica. Los cambios se aplican al volver a iniciar el juego.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automática
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japón
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = Norteamérica
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europa
# Context: Dreamcast TV standard in the console profile. Room: ~28 characters.
option-dc-broadcast = Sistema de TV
    .help = El modo automático usa el sistema de la región de la consola. Cada sistema tiene sus propios ajustes de consola. VGA usa 60 Hz. Reinicia el juego para aplicar los cambios.
# Context: Use the retail TV standard of the selected region. Room: ~28 characters.
option-dc-broadcast-auto = Automático
# Context: PAL television standard. Room: ~28 characters.
option-dc-broadcast-pal = 50 Hz (PAL)
# Context: NTSC television standard. Room: ~28 characters.
option-dc-broadcast-ntsc = 60 Hz (NTSC)
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Cable de vídeo
    .help = El cable de vídeo conectado a la consola. VGA selecciona barrido progresivo 480p; algunos títulos requieren compuesto o RGB. Se aplica la próxima vez que inicie el juego.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Compuesto
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Dreamcast Video tab: selects the PowerVR2 3D renderer backend. Room: ~28 characters.
option-dc-renderer = Renderizador 3D
    .help = Elige el renderizador 3D de PowerVR2. La GPU se usa en Equilibrado y dibuja a 1× la misma imagen que Software. Preciso siempre usa Software.
# Context: Dreamcast renderer choice: exact software reference renderer (top-pvr2). Room: ~28 characters.
option-dc-renderer-software = Software
# Context: Dreamcast renderer choice: host GPU renderer in Balanced profile. Room: ~28 characters.
option-dc-renderer-gpu = GPU
# Context: Dreamcast Video tab: Play-only internal rendering resolution multiplier (1× to 8×). Room: ~28 characters.
option-dc-internal-resolution = Resolución interna
    .help = Dibuja el 3D con más píxeles que la consola. Solo se aplica al renderizador GPU en Equilibrado. Los valores altos necesitan una GPU más rápida. Suspendida en modo de integridad.
# Context: Dreamcast internal resolution choice: native 1× resolution. Room: ~28 characters.
option-dc-internal-resolution-1x = 1× (Nativa)
# Context: Dreamcast internal resolution choice: 2× native resolution. Room: ~12 characters.
option-dc-internal-resolution-2x = 2×
# Context: Dreamcast internal resolution choice: 3× native resolution. Room: ~12 characters.
option-dc-internal-resolution-3x = 3×
# Context: Dreamcast internal resolution choice: 4× native resolution. Room: ~12 characters.
option-dc-internal-resolution-4x = 4×
# Context: Dreamcast internal resolution choice: 5× native resolution. Room: ~12 characters.
option-dc-internal-resolution-5x = 5×
# Context: Dreamcast internal resolution choice: 6× native resolution. Room: ~12 characters.
option-dc-internal-resolution-6x = 6×
# Context: Dreamcast internal resolution choice: 7× native resolution. Room: ~12 characters.
option-dc-internal-resolution-7x = 7×
# Context: Dreamcast internal resolution choice: 8× native resolution. Room: ~12 characters.
option-dc-internal-resolution-8x = 8×
# Context: Dreamcast board status fallback note when Accurate profile overrides GPU or >1× internal resolution. Room: ~72 characters.
dc-render-fallback-exact = Preciso fuerza el renderizado por software en 1×.
# Context: Dreamcast board status fallback note when GPU rendering or internal resolution >1× is requested outside Balanced profile. Room: ~72 characters.
dc-render-fallback-play-only = La GPU y escalas superiores a 1× requieren Equilibrado; usando software 1×.
# Context: Dreamcast board status fallback note when >1× scale is configured with the software reference renderer. Room: ~72 characters.
dc-render-fallback-software-native = El renderizador por software funciona en 1× nativa.
# Context: Dreamcast board status fallback note when no host GPU 3D backend is available. Room: ~72 characters.
dc-render-fallback-gpu-unavailable = Renderizador GPU no disponible; usando software.
# Context: Dreamcast board status fallback note when the host GPU lacks required PowerVR2 features. Room: ~72 characters.
dc-render-fallback-gpu-features = La GPU carece de funciones de PowerVR2; usando software.
# Context: Dreamcast board status fallback note when the requested internal resolution exceeds GPU limits. Room: ~72 characters.
dc-render-fallback-gpu-limits = La escala supera los límites de la GPU; usando software.
# Context: Dreamcast board status note when the GPU renderer draws at a lower internal resolution than requested. Room: ~72 characters.
dc-render-fallback-gpu-scale = El renderizador GPU no admite esta resolución; usando una menor.
# Context: Dreamcast board status line. $device is the name of the graphics device that draws, such as Apple M4. Room: ~72 characters.
dc-renderer-device = GPU: { $device }
# Context: Notice and Dreamcast board status line when the GPU renderer cannot start or stops during a game. $reason is a technical text in English. Room: ~120 characters.
dc-renderer-stopped = El renderizador GPU se detuvo ({ $reason }). Se dibuja por software.
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Flash de la consola
# Context: Dreamcast settings category for four controller ports and eight VMU sockets. Room: ~32 characters.
option-category-dc-ports = Mandos y unidades de memoria
# Context: Connect the standard Dreamcast controller to port A at launch. Room: ~28 characters.
option-dc-port-a = Mando A
    .help = Conecta un mando al iniciar el juego. Sus unidades de memoria solo están disponibles mientras esté conectado.
# Context: Enable the shared VMU in controller socket A1 at launch. Room: ~30 characters.
option-dc-vmu-a1 = Unidad de memoria en A1
    .help = Todos los juegos comparten una unidad de memoria en esta ranura. Para cargar un estado, usa la misma configuración de ranuras que al guardarlo. Reinicia el juego para aplicar los cambios.
# Context: Enable the shared VMU in controller socket A2 at launch. Room: ~30 characters.
option-dc-vmu-a2 = Unidad de memoria en A2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port B at launch. Room: ~28 characters.
option-dc-port-b = Mando B
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket B1 at launch. Room: ~30 characters.
option-dc-vmu-b1 = Unidad de memoria en B1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket B2 at launch. Room: ~30 characters.
option-dc-vmu-b2 = Unidad de memoria en B2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port C at launch. Room: ~28 characters.
option-dc-port-c = Mando C
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket C1 at launch. Room: ~30 characters.
option-dc-vmu-c1 = Unidad de memoria en C1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket C2 at launch. Room: ~30 characters.
option-dc-vmu-c2 = Unidad de memoria en C2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port D at launch. Room: ~28 characters.
option-dc-port-d = Mando D
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket D1 at launch. Room: ~30 characters.
option-dc-vmu-d1 = Unidad de memoria en D1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket D2 at launch. Room: ~30 characters.
option-dc-vmu-d2 = Unidad de memoria en D2
    .help = { option-dc-vmu-a1.help }
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-1 = Ranura de memoria A1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-2 = Ranura de memoria A2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-3 = Ranura de memoria B1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-4 = Ranura de memoria B2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-5 = Ranura de memoria C1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-6 = Ranura de memoria C2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-7 = Ranura de memoria D1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-8 = Ranura de memoria D2
