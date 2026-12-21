# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/options.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Fast-forward (Playback page).

# Context: Settings page, label of the fast-forward speed picker. Room: ~24 characters.
option-fast-forward-speed = Velocidad de avance rápido
# Context: Fast-forward speed picker, the choice with no speed cap. Room: ~12 characters.
option-fast-forward-speed-unlimited = Ilimitada

## Categories: the per-system tabs and the workarounds fold.

# Context: Per-system settings tab with the console, board and run-ahead options. Room: ~20 characters.
option-category-general = General
# Context: Per-system settings tab with the controllers and their buttons. Room: ~20 characters.
option-category-controls = Controles
# Context: Per-system settings tab with the picture options. Room: ~20 characters.
option-category-video = Vídeo
# Context: Per-system settings tab with the sound options. Room: ~20 characters.
option-category-audio = Audio
# Context: Fold on the General tab over the registered emulation workarounds (developer options). Room: ~20 characters.
option-category-hacks = Aproximaciones

## Any off/on choice without a message of its own.

# Context: Switch caption of any off/on option while it is off. Room: ~10 characters.
option-toggle-off = No
# Context: Switch caption of any off/on option while it is on. Room: ~10 characters.
option-toggle-on = Sí

## Mega Drive family: console (shared by Mega Drive, Mega CD, 32X, 32X CD and Mega LD).

# Context: Mega Drive General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-md-region = Estándar de vídeo
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-md-region-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-md-region-pal = PAL

# Context: Mega Drive General tab (advanced), which console board revision is emulated. Room: ~24 characters.
option-md-board = Placa de la consola
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-early = Mega Drive temprana (exportación)
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-early-japan = Mega Drive temprana (Japón)

# Context: Console board choice: the board described by the loaded content, from a console sold outside Japan. Room: ~32 characters.
option-md-board-supplied-for-export = Placa suministrada (exportación)
# Context: Console board choice: the board described by the loaded content, from a Japanese console. Room: ~32 characters.
option-md-board-supplied-for-japan = Placa suministrada (Japón)

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = Firmware TMSS
    .help = Usa el firmware TMSS seleccionado o la ROM de arranque abierta integrada.

# Context: Mega Drive accuracy workaround switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = Vídeo estricto

# Context: 32X CD General tab (advanced), the execution profile: Play (fast) or Exact (debugger). Room: ~24 characters.
option-32xcd-profile = Perfil de ejecución
    .help = Exacto activa el depurador. El cambio de perfil se aplica al volver a abrir el disco.
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-play = Jugar
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = Exacto

# Context: General tab, run-ahead (a predicted picture that hides input lag). Room: ~24 characters.
option-run-ahead = Run-ahead
    .help = Muestra una imagen predicha por delante del audio. Se suspende mientras el depurador está armado o el modo de integridad está activo.
# Context: Run-ahead choice: no frames run ahead. Room: ~32 characters.
option-run-ahead-0 = No

# Context: Game settings, Virtua Racing's SVP chip clock (an enhancement). Room: ~24 characters.
option-hack-0021 = Multiplicador de reloj del SVP
    .help = Hace funcionar el chip SVP más rápido que el hardware real. Puede subir la tasa de fotogramas de las escenas 3D cuando el SVP es el cuello de botella. No es preciso; puede romper código sensible a la temporización. 1× equivale al hardware.
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1 = 1× (hardware)
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1-5 = 1,5×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-2 = 2×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-3 = 3×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-4 = 4×

# Context: 32X game settings, check box that removes cartridge wait states for homebrew. Room: ~40 characters.
option-hack-0027 = Acceso rápido a la ROM del cartucho (homebrew)
    .help = Elimina los estados de espera de lectura del cartucho de 32X. Algunos homebrew hechos en emuladores lo necesitan para funcionar a tasa completa. No es fiel al hardware real; déjalo desactivado para juegos comerciales. Los cambios se aplican en el siguiente inicio porque la temporización del cartucho forma parte del estado guardado de la máquina y de la identidad de repetición.

## Mega Drive family: controllers.

# Context: Mega Drive Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-md-pad-1 = Mando 1
    .help = Elige qué está conectado a este puerto.
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-none = Desconectado
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-3 = Mando de 3 botones
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-6 = Mando de 6 botones
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-sega-mouse = Sega Mouse (2 botones)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-mega-mouse = Mega Mouse (4 botones)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-saturn-keyboard = Teclado de Saturn (con adaptador)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-team-player = Team Player (4 mandos)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-low = Teclado PS/2 (adaptador D0/D1)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-high = Teclado PS/2 (adaptador D2/D3)

# Context: Mega Drive Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-md-pad-2 = Mando 2
    .help = Elige qué está conectado a este puerto.
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-none = Desconectado
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-3 = Gamepad (3 botones)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-6 = Gamepad (6 botones)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-sega-mouse = Sega Mouse (2 botones)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-mega-mouse = Mega Mouse (4 botones)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-saturn-keyboard = Teclado de Saturn (con adaptador)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-team-player = Team Player (4 mandos)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-low = Teclado PS/2 (adaptador D0/D1)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-high = Teclado PS/2 (adaptador D2/D3)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-menacer = Menacer
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifier = Justifier (1 pistola)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifiers = Justifier (2 pistolas)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ea-tap = EA 4 Way Play (usa ambos puertos)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-xband-keyboard = Teclado XBAND

# Context: Mega Drive Controls tab, switch that draws a crosshair for a light gun. Room: ~24 characters.
option-md-gun-crosshair = Mira de pistola de luz
    .help = Muestra una mira sobre la imagen del juego. Apuntar con el ratón sigue activo aunque esté oculta.

# Context: Mega Drive Controls tab, switch that marks light-gun shots. Room: ~24 characters.
option-md-gun-shot-marker = Marcar disparos
    .help = Marca brevemente los disparos, las recargas fuera de pantalla y el Start del Justifier sobre la imagen del juego.

## Mega Drive family: video.

# Context: Mega Drive Video tab (advanced), the colour table of the video output. Room: ~24 characters.
option-dac-profile = Perfil del DAC
    .help = Selecciona la tabla de colores usada para la salida de vídeo.
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-measured-1 = Medido (colores de Mega Drive de serie)
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-placeholder-1 = Provisional (salida negra)

# Context: Mega Drive Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-md-interlace = Presentación entrelazada
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-single = Campo único

# Context: Mega Drive Video tab, how much of the picture around the active area is shown. Room: ~24 characters.
option-md-aperture = Área de vídeo
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-active = Área activa
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-aperture = Apertura completa

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = Perfil de mezcla
# Context: Mix profile choice that unlocks the two volume rows. Room: ~32 characters.
option-md-mix-profile-custom = Personalizado

# Context: Mega Drive Audio tab, FM volume row shown for the Custom mix. Room: ~32 characters.
option-md-fm-volume = Volumen FM (con DAC)

# Context: Mega Drive Audio tab, PSG volume row shown for the Custom mix. Room: ~24 characters.
option-md-psg-volume = Volumen PSG

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 1. Room: ~24 characters.
option-md-fm-1 = Canal FM 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 2. Room: ~24 characters.
option-md-fm-2 = Canal FM 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 3. Room: ~24 characters.
option-md-fm-3 = Canal FM 3

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 4. Room: ~24 characters.
option-md-fm-4 = Canal FM 4

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 5. Room: ~24 characters.
option-md-fm-5 = Canal FM 5

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 6. Room: ~24 characters.
option-md-fm-6 = Canal FM 6

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the DAC channel. Room: ~24 characters.
option-md-dac = DAC

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 0. Room: ~24 characters.
option-md-psg-tone-0 = Tono PSG 0

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 1. Room: ~24 characters.
option-md-psg-tone-1 = Tono PSG 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 2. Room: ~24 characters.
option-md-psg-tone-2 = Tono PSG 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the PSG noise channel. Room: ~24 characters.
option-md-psg-noise = Ruido PSG

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = Shader
    .help = Un preajuste dibujado sobre la imagen del juego, nunca sobre los menús. Necesita OpenGL; sin él, la imagen se dibuja sin efectos.
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = No
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = Scanlines
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x

# Context: Neo Geo Pocket Video tab, the same shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-ngp = Presentación LCD
    .help = Un preajuste dibujado sobre la pantalla, nunca sobre los menús. Necesita OpenGL; sin él, la imagen se dibuja sin efectos. La estela del LCD y la cuadrícula de píxeles son opciones aparte en esta página.

# Context: Mega Drive Video tab, blending of dithered transparency. Room: ~24 characters.
option-md-dither-blending = Mezcla de tramado
    .help = Mezcla los patrones de puntos que los juegos usaban para transparencias y degradados. Mezclar suaviza toda la imagen. Inteligente solo mezcla los patrones detectados. No se aplica a la vista de tres paneles sin shader. Los fotogramas de CPU muy grandes también quedan sin filtrar.
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-off = No
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-blend = Mezclar
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-smart = Inteligente

# Context: Master System Video tab, blending of dithered transparency. Room: ~24 characters.
option-sms-dither-blending = Mezcla de tramado
    .help = Mezcla los patrones de puntos que los juegos usaban para transparencias y degradados. Mezclar suaviza toda la imagen. Inteligente solo mezcla los patrones detectados. No se aplica a la vista de tres paneles sin shader. Los fotogramas de CPU muy grandes también quedan sin filtrar.
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-off = No
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-blend = Mezclar
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-smart = Inteligente

# Context: 32X Video tab, blending of dithered transparency. Room: ~24 characters.
option-32x-dither-blending = Mezcla de tramado
    .help = Mezcla los patrones de puntos que los juegos usaban para transparencias y degradados. Mezclar suaviza toda la imagen. Inteligente solo mezcla los patrones detectados. No se aplica a la vista de tres paneles sin shader. Los fotogramas de CPU muy grandes también quedan sin filtrar.
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-off = No
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-blend = Mezclar
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-smart = Inteligente

# Context: Game Gear Video tab, blending of dithered transparency. Room: ~24 characters.
option-gg-dither-blending = Mezcla de tramado
    .help = Mezcla los patrones de puntos que los juegos usaban para transparencias y degradados. Mezclar suaviza toda la imagen. Inteligente solo mezcla los patrones detectados. No se aplica a la vista de tres paneles sin shader. Los fotogramas de CPU muy grandes también quedan sin filtrar.
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-off = No
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-blend = Mezclar
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-smart = Inteligente

# Context: Settings, switch that shows compatibility diagnostics for homebrew games. Room: ~24 characters.
option-guest-diagnostics = Diagnóstico de homebrew
    .help = Muestra posibles problemas de compatibilidad de hardware en un juego, con un prompt que puedes copiar para un asistente de IA.

## Master System family: Enhanced PSG (also the Audio tab's Enhancements row).

# Context: Audio tab, the Enhanced PSG sound enhancement; "Enhanced PSG" is a feature name. Room: ~28 characters.
option-sms-enhanced-psg = Enhanced PSG (mejora)

## Game Boy / Game Boy Color settings.

option-gb-model = Modelo de hardware
    .help = Automático ejecuta juegos de Game Boy Color y duales en CGB, y los monocromos en DMG.
option-gb-model-auto = Automático
option-gb-model-dmg = Game Boy (DMG-B)
option-gb-model-mgb = Game Boy Pocket (MGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb = Super Game Boy (SGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb2 = Super Game Boy 2 (SGB2)
option-gb-model-cgb = Game Boy Color (CGB-E)
option-gb-model-agb = Game Boy Advance (AGB)
option-gb-model-dmg0 = Game Boy (DMG-0, inicial)
option-gb-model-cgb0 = Game Boy Color (CGB-0, inicial)

option-gb-prefer-cgb = Preferir Game Boy Color
    .help = Cuando Modelo de hardware es Automático, ejecuta juegos monocromos en Game Boy Color con colorización DMG.

option-gb-boot-mode = ROM de arranque
    .help = Automático usa una ROM oficial verificada si existe; si no, juega con la ROM abierta o el traspaso inicial.
option-gb-boot-mode-auto = Automático (oficial si existe, si no abierta)
option-gb-boot-mode-official = ROM de arranque oficial obligatoria
option-gb-boot-mode-open = ROM de arranque abierta
option-gb-boot-mode-fast = Arranque rápido (saltar intro)

option-gb-power-on-random = Aleatorización al encender
    .help = Opción de desarrollo: usa una semilla aleatoria nueva para la RAM sin inicializar en cada arranque en frío en lugar del valor determinista.

option-gb-run-ahead = Run-ahead
    .help = Reduce la latencia de entrada adelantando uno o dos fotogramas de forma especulativa. Desactivado en modo Hardcore.
option-gb-run-ahead-0 = Desactivado
option-gb-run-ahead-1 = Un fotograma
option-gb-run-ahead-2 = Dos fotogramas

option-gb-palette = Paleta DMG
    .help = Paleta de colores usada para la salida monocroma de Game Boy.
option-gb-palette-auto = Automática (según consola)
option-gb-palette-green = Verde DMG clásico
option-gb-palette-pocket = Gris Pocket
option-gb-palette-amber = Ámbar cálido
option-gb-palette-classic = Oliva clásico
option-gb-palette-custom = Paleta de usuario

option-gb-lcd-correction = Corrección de color LCD
    .help = Matriz entera de color que imita las pantallas reflectivas de Game Boy Color o Game Boy Advance.
option-gb-lcd-correction-off = Desactivada
option-gb-lcd-correction-cgb = Game Boy Color
option-gb-lcd-correction-agb = Game Boy Advance

option-gb-lcd-blend = Mezcla de fotogramas
    .help = Mezcla entera de punto fijo en LCD para suavizar parpadeos sin flotantes en el host.
option-gb-lcd-blend-off = Desactivada
option-gb-lcd-blend-quarter = 25%
option-gb-lcd-blend-half = 50%
option-gb-lcd-blend-three-quarters = 75%

option-shader-for-gb = Presentación LCD
    .help = Un preajuste dibujado sobre la pantalla, nunca sobre los menús. Necesita OpenGL; sin él, la imagen se dibuja simple. La paleta DMG, la corrección de color y la mezcla están aparte en esta página.

## Atari Lynx settings.

option-lynx-model = Modelo de hardware
    .help = Automático usa Lynx II salvo que el cartucho declare Lynx I.
option-lynx-model-auto = Automático (Lynx II)
option-lynx-model-lynx1 = Atari Lynx I
option-lynx-model-lynx2 = Atari Lynx II

option-lynx-bll-direct-load = Carga directa BLL (HACK-0029)
    .help = Carga ejecutables BS93 .o directamente en DRAM sin ROM de arranque oficial. Rechazado en modo de integridad.

option-lynx-rotation = Rotación de pantalla
    .help = Automático sigue la orientación de la cabecera o del catálogo del cartucho.
option-lynx-rotation-auto = Automático
option-lynx-rotation-none = Horizontal
option-lynx-rotation-cw90 = Sentido horario (90°)
option-lynx-rotation-ccw90 = Sentido antihorario (90°)

option-lynx-lcd-ghosting = Persistencia LCD
    .help = Persistencia de imagen en punto fijo entero acorde con la pantalla LCD de matriz pasiva.

option-lynx-lcd-dac-profile = Perfil de paleta / DAC
    .help = Perfil de conversión de color para la paleta Mikey de 12 bits.
option-lynx-lcd-dac-profile-linear = Lineal de 4 a 8 bits (rev. 1)

option-lynx-lcd-follow-flip = Seguir el giro
    .help = Rota la imagen y la cruceta automáticamente cuando un juego alterna el modo para zurdos.

option-lynx-lcd-backlight = Retroiluminación Lynx II
    .help = Activa o desactiva la retroiluminación LCD de Lynx II. Sin efecto en Lynx I.

option-shader-for-lynx = Presentación LCD
    .help = Un preajuste dibujado sobre la pantalla, nunca sobre los menús. Requiere OpenGL; sin él la imagen se dibuja sin filtro. Rotación, persistencia y Seguir el giro son opciones aparte en esta página.

## NES / Famicom settings (#690).

option-nes-region = Región
    .help = Reloj de la consola y estándar de TV (NTSC, PAL o Dendy).
option-nes-region-auto = Automático (del cartucho)
option-nes-region-ntsc = NTSC (60,1 Hz)
option-nes-region-pal = PAL (50,0 Hz)
option-nes-region-dendy = Dendy (50,0 Hz)

option-nes-console = Modelo de consola
    .help = Cableado físico de la consola, puertos de mando y comportamiento de reinicio.
option-nes-console-auto = Automático (del cartucho)
option-nes-console-nes-001 = NES-001 (Carga frontal)
option-nes-console-nes-101 = NES-101 (Carga superior)
option-nes-console-famicom = Famicom (HVC-001)
option-nes-console-av-famicom = AV Famicom (HVC-101)
option-nes-console-pal-nes = PAL NES
option-nes-console-dendy = Dendy

option-nes-power-on-ram = RAM al encender
    .help = Patrón determinista de llenado de WRAM al arrancar en frío.
option-nes-power-on-ram-zero = Todo ceros ($00)
option-nes-power-on-ram-all-ff = Todo unos ($FF)
option-nes-power-on-ram-alternating = Alternado 4 bytes ($00/$FF)
option-nes-power-on-ram-seeded = Semilla determinista

option-nes-run-ahead = Run-ahead
    .help = Predice campos por delante para reducir la latencia de entrada (suspendido bajo integridad).
option-nes-run-ahead-0 = Desactivado
option-nes-run-ahead-1 = 1 campo
option-nes-run-ahead-2 = 2 campos

option-nes-palette = Paleta
    .help = Paleta sintetizada integrada o archivo .pal importado.
option-nes-palette-auto = Automático (según estándar TV)
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
option-nes-palette-custom = Personalizada (archivo .pal)

option-nes-overscan-crop = Recorte de overscan
    .help = Recorta los bordes ocultos de overscan (por defecto 8 líneas arriba y abajo).
option-nes-overscan-crop-ntsc-8 = 8 líneas arriba y abajo (256x224)
option-nes-overscan-crop-off = Imagen activa completa (256x240)
option-nes-overscan-crop-all-8 = 8 px en todos los lados (240x224)

option-nes-ntsc-filter = Filtro compuesto NTSC
    .help = Demodulación entera de señal compuesta con dot crawl y mezcla de color.
option-nes-ntsc-filter-off = Desactivado
option-nes-ntsc-filter-composite = Compuesto

option-nes-aspect = Relación de aspecto de píxel
    .help = Relación de aspecto de píxeles (8:7 NTSC, Rec. 601 PAL o cuadrado).
option-nes-aspect-native = Nativa (8:7 NTSC / Rec. 601 PAL)
option-nes-aspect-pal-11-8 = 11:8 (preajuste PAL)
option-nes-aspect-square = 1:1 (Píxeles cuadrados)

option-nes-expansion-audio-mod = Mod de audio de expansión NES-001
    .help = Enruta el audio de expansión del cartucho en una NES-001 modificada (rechazado bajo integridad).
option-nes-expansion-audio-mod-off = Cableado original de consola
option-nes-expansion-audio-mod-nes001-mod = Mod de audio NES-001 EXP6
option-nes-expansion-audio-mod-adapter-passthrough = Paso de audio del adaptador

option-nes-port1 = Puerto de mando 1
    .help = Periférico conectado al puerto de mando 1 (Zapper, Vaus, Power Pad, Four Score o ratón SNES).
option-nes-port1-pad = Mando NES / Famicom
option-nes-port1-zapper = Zapper
option-nes-port1-four-score = Four Score (4J)
option-nes-port1-vaus = Arkanoid Vaus
option-nes-port1-power-pad-b = Power Pad (Cara B)
option-nes-port1-power-pad-a = Power Pad (Cara A)
option-nes-port1-snes-mouse = Ratón SNES

option-nes-port2 = Puerto de mando 2
    .help = Periférico conectado al puerto de mando 2 (o puerto de expansión Famicom DA-15).
option-nes-port2-pad = Mando NES / Famicom
option-nes-port2-zapper = Zapper
option-nes-port2-four-score = Four Score (4J)
option-nes-port2-hori-4p = Adaptador Hori 4 jugadores
option-nes-port2-vaus = Arkanoid Vaus
option-nes-port2-power-pad-b = Power Pad (Cara B)
option-nes-port2-power-pad-a = Power Pad (Cara A)
option-nes-port2-family-trainer-b = Family Trainer (Cara B)
option-nes-port2-family-trainer-a = Family Trainer (Cara A)
option-nes-port2-snes-mouse = Ratón SNES
