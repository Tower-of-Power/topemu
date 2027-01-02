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

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = Firmware TMSS
    .help = Usa el firmware TMSS seleccionado o la ROM de arranque abierta integrada.

# Context: Mega Drive Video tab, switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = Vídeo estricto
    .help = Usa el renderizador más lento y preciso. En 32X y 32X CD, Vídeo estricto requiere el perfil Preciso.

# Context: 32X CD General tab (advanced), the execution profile: Fastest or Accurate (debugger). Room: ~24 characters.
option-32xcd-profile = Perfil de ejecución
    .help = Preciso activa el depurador. El cambio de perfil se aplica al volver a abrir el disco.
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-32xcd-profile-play = Más rápido
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = Preciso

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
    .help = Elimina los estados de espera de lectura del cartucho de 32X. Algunos homebrew hechos en emuladores lo necesitan para funcionar a tasa completa. Los procesadores de 32X ejecutan entonces más código en cada fotograma, así que la emulación necesita más CPU de este ordenador y puede bajar de la velocidad completa. No es fiel al hardware real; déjalo desactivado para juegos comerciales. Los cambios se aplican en el siguiente inicio porque la temporización del cartucho forma parte del estado guardado de la máquina y de la identidad de repetición.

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
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-activator = Activator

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
option-md-pad-2-activator = Activator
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

# Context: Mega Drive Video tab, finer rendering of the pictures the Mega CD graphics chip rotates and scales. Room: ~24 characters.
option-mcd-internal-resolution = Detalle de escalado Mega CD
    .help = Dibuja con más detalle las imágenes que el Mega CD gira o escala. Usa más CPU. No es fiel al hardware real. Se suspende con el modo de integridad activo. No afecta a los juegos de cartucho ni de 32X CD.
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-native = Nativa
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-2x = 2×
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-4x = 4×

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = Perfil de mezcla
    .help = Usa el equilibrio entre FM y PSG medido en el modelo de consola elegido. Personalizado permite ajustar los dos niveles.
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

## Auto HDR

# Context: Global Video page and living room. Feature name for extending game highlights on HDR displays.
option-auto-hdr = Auto HDR
# Context: Auto HDR mode that keeps the SDR output.
option-auto-hdr-off = Desactivado
# Context: Gentlest Auto HDR mode.
option-auto-hdr-subtle = Sutil
# Context: Medium Auto HDR mode.
option-auto-hdr-balanced = Equilibrado
# Context: Strongest Auto HDR mode.
option-auto-hdr-vivid = Intenso
# Context: Auto HDR control on the global Video page. The picture stays SDR when the display has no usable headroom.
option-auto-hdr-help = Realza las luces del juego en una pantalla HDR sin cambiar las sombras ni los tonos medios.
# Context: Reference brightness of white in ordinary SDR content.
option-auto-hdr-white = Blanco SDR
# Context: Brightness reference for SDR. On macOS the system controls the absolute brightness.
option-auto-hdr-white-help = El ajuste automático usa 203 nits. En macOS, 203 equivale al blanco SDR del sistema.
# Context: Upper limit on highlight brightness in nits.
option-auto-hdr-peak = Brillo máximo
# Context: The brightness cap can only reduce the live display peak.
option-auto-hdr-peak-help = Automático usa el límite de la pantalla. Elige un valor menor para suavizar los destellos.
# Context: Default reference white or live display peak, depending on the row.
option-auto-hdr-auto = Automático
# Context: Brightness choice. $nits is the numeric luminance in cd/m².
option-auto-hdr-nits = { $nits } nits
# Context: Auto HDR was requested but the chosen white, display or renderer has no usable HDR output.
option-auto-hdr-sdr = SDR · HDR no está disponible con esta pantalla, este renderizador o este nivel de blanco SDR.
# Context: An OpenGL preset takes precedence over Auto HDR.
option-auto-hdr-shader = SDR · Desactiva el preajuste de shader de OpenGL para usar Auto HDR.
# Context: The user set the peak at or below reference white.
option-auto-hdr-limit = SDR · Para activar HDR, el brillo máximo debe superar el blanco SDR.
# Context: Negotiated floating-point output. $headroom is the peak divided by reference white.
option-auto-hdr-linear = HDR lineal extendido · Hasta { $headroom } veces el blanco SDR
# Context: Negotiated HDR10 output. $headroom is the peak divided by reference white.
option-auto-hdr-pq = HDR10 PQ · Hasta { $headroom } veces el blanco SDR

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = Shader
    .help = Un preajuste dibujado sobre la imagen del juego, nunca sobre los menús. Necesita OpenGL; sin él, la imagen se dibuja sin efectos.
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = No
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = Scanlines
# Context: Shader preset simulating a CRT electron beam and phosphor stripes. Room: ~32 characters.
option-shader-crt-beam = Haz de CRT
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x
# Context: Shader preset choice that draws the player's own preset file. Also the living room's Display panel value. Room: ~32 characters.
option-shader-custom = Preajuste personalizado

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

# Context: Game Boy General tab, hardware model choice. Room: ~24 characters.
option-gb-model = Modelo de hardware
    .help = Automático ejecuta juegos de Game Boy Color y duales en CGB, y los monocromos en DMG.
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-auto = Automático
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-dmg = Game Boy (DMG-B)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-mgb = Game Boy Pocket (MGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb = Super Game Boy (SGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb2 = Super Game Boy 2 (SGB2)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb = Game Boy Color (CGB-E)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-agb = Game Boy Advance (AGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-dmg0 = Game Boy (DMG-0, inicial)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb0 = Game Boy Color (CGB-0, inicial)

# Context: Game Boy General tab, switch that runs the game on a Game Boy Advance. Room: ~28 characters.
option-gb-on-gba = Ejecutar como en un GBA
    .help = Juega en una Game Boy Advance, sea cual sea el modelo de hardware. L o R alterna entre imagen centrada y estirada, y los colores siguen el modelo de pantalla de GBA.

# Context: Game Boy General tab, global preference to run monochrome games on Game Boy Color. Room: ~28 characters.
option-gb-prefer-cgb = Preferir Game Boy Color
    .help = Cuando Modelo de hardware es Automático, ejecuta juegos monocromos en Game Boy Color con colorización DMG.

# Context: Game Boy General tab, boot ROM policy. Room: ~24 characters.
option-gb-boot-mode = ROM de arranque
    .help = Automático usa una ROM oficial verificada si existe; si no, juega con la ROM abierta o el traspaso inicial.
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-auto = Automático (oficial si existe, si no abierta)
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-official = ROM de arranque oficial obligatoria
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-open = ROM de arranque abierta
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-fast = Arranque rápido (saltar intro)

# Context: Game Boy General tab (advanced), developer cold-boot RAM randomisation. Room: ~28 characters.
option-gb-power-on-random = Aleatorización al encender
    .help = Opción de desarrollo: usa una semilla aleatoria nueva para la RAM sin inicializar en cada arranque en frío en lugar del valor determinista.

# Context: Game Boy General tab, speculative run-ahead depth. Room: ~24 characters.
option-gb-run-ahead = Run-ahead
    .help = Reduce la latencia de entrada adelantando uno o dos fotogramas de forma especulativa. Desactivado en modo Hardcore.
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-0 = Desactivado
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-1 = Un fotograma
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-2 = Dos fotogramas

# Context: Game Boy Video tab, monochrome DMG shade palette. Room: ~24 characters.
option-gb-palette = Paleta DMG
    .help = Paleta de colores usada para la salida monocroma de Game Boy.
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-auto = Automática (según consola)
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-green = Verde DMG clásico
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-pocket = Gris Pocket
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-amber = Ámbar cálido
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-classic = Oliva clásico
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-custom = Paleta de usuario

# Context: Game Boy Video tab, integer LCD colour correction matrix. Room: ~28 characters.
option-gb-lcd-correction = Corrección de color LCD
    .help = Matriz entera de color que imita las pantallas reflectivas de Game Boy Color o Game Boy Advance.
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-off = Desactivada
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-cgb = Game Boy Color
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-agb = Game Boy Advance

# Context: Game Boy Video tab, integer LCD frame blending. Room: ~24 characters.
option-gb-lcd-blend = Mezcla de fotogramas
    .help = Mezcla entera de punto fijo en LCD para suavizar parpadeos sin flotantes en el host.
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-off = Desactivada
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-quarter = 25%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-half = 50%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-three-quarters = 75%

# Context: Game Boy Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gb = Presentación LCD
    .help = Un preajuste dibujado sobre la pantalla, nunca sobre los menús. Necesita OpenGL; sin él, la imagen se dibuja simple. La paleta DMG, la corrección de color y la mezcla están aparte en esta página.

## Atari 5200 BIOS settings.

# Context: Atari 5200 game settings, General tab: which BIOS starts the console; .help explains it under the row. Room: ~24 characters.
option-a5200-bios = BIOS de arranque
    .help = La opción automática usa la BIOS original si está disponible. La BIOS abierta es para partidas informales.
# Context: Choice of the Atari 5200 Boot BIOS option: use the stock BIOS when there is one, else the open one. Room: ~28 characters.
option-a5200-bios-auto = Automático
# Context: Choice of the Atari 5200 Boot BIOS option: the original Atari BIOS. Room: ~28 characters.
option-a5200-bios-stock = BIOS original
# Context: Choice of the Atari 5200 Boot BIOS option: the built-in open-source replacement. Room: ~28 characters.
option-a5200-bios-open = BIOS abierta

## Atari Lynx settings.

# Context: Atari Lynx General tab, hardware model choice. Room: ~24 characters.
option-lynx-model = Modelo de hardware
    .help = Automático usa Lynx II salvo que el cartucho declare Lynx I.
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-auto = Automático (Lynx II)
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx1 = Atari Lynx I
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx2 = Atari Lynx II

# Context: Atari Lynx General tab, toggle for BLL .o direct DRAM load (HACK-0029). Room: ~32 characters.
option-lynx-bll-direct-load = Carga directa BLL (HACK-0029)
    .help = Carga ejecutables BS93 .o directamente en DRAM sin ROM de arranque oficial. Rechazado en modo de integridad.

# Context: Atari Lynx Video tab, display rotation override. Room: ~24 characters.
option-lynx-rotation = Rotación de pantalla
    .help = Automático sigue la orientación de la cabecera o del catálogo del cartucho.
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-auto = Automático
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-none = Horizontal
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-cw90 = Sentido horario (90°)
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-ccw90 = Sentido antihorario (90°)

# Context: Atari Lynx Video tab, integer fixed-point LCD ghosting switch. Room: ~24 characters.
option-lynx-lcd-ghosting = Persistencia LCD
    .help = Persistencia de imagen en punto fijo entero acorde con la pantalla LCD de matriz pasiva.

# Context: Atari Lynx Video tab, colour DAC profile choice. Room: ~28 characters.
option-lynx-lcd-dac-profile = Perfil de paleta / DAC
    .help = Perfil de conversión de color para la paleta Mikey de 12 bits.
# Context: Atari Lynx DAC profile choice. Room: ~32 characters.
option-lynx-lcd-dac-profile-linear = Lineal de 4 a 8 bits (rev. 1)

# Context: Atari Lynx Video tab, opt-in Follow the flip switch. Room: ~24 characters.
option-lynx-lcd-follow-flip = Seguir el giro
    .help = Rota la imagen y la cruceta automáticamente cuando un juego alterna el modo para zurdos.

# Context: Atari Lynx Video tab, Lynx II LCD backlight switch. Room: ~24 characters.
option-lynx-lcd-backlight = Retroiluminación Lynx II
    .help = Activa o desactiva la retroiluminación LCD de Lynx II. Sin efecto en Lynx I.

# Context: Atari Lynx Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-lynx = Presentación LCD
    .help = Un preajuste dibujado sobre la pantalla, nunca sobre los menús. Requiere OpenGL; sin él la imagen se dibuja sin filtro. Rotación, persistencia y Seguir el giro son opciones aparte en esta página.

## NES / Famicom settings (#690).

# Context: NES / Famicom General tab, TV timing region selection. Room: ~24 characters.
option-nes-region = Región
    .help = Reloj de la consola y estándar de TV (NTSC, PAL o Dendy).
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-auto = Automático (del cartucho)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-ntsc = NTSC (60,1 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-pal = PAL (50,0 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-dendy = Dendy (50,0 Hz)

# Context: NES / Famicom General tab, physical console profile choice. Room: ~24 characters.
option-nes-console = Modelo de consola
    .help = Cableado físico de la consola, puertos de mando y comportamiento de reinicio.
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-auto = Automático (del cartucho)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-001 = NES-001 (Carga frontal)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-101 = NES-101 (Carga superior)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-famicom = Famicom (HVC-001)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-av-famicom = AV Famicom (HVC-101)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-pal-nes = PAL NES
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-dendy = Dendy

# Context: NES / Famicom General tab, cold-boot RAM fill policy. Room: ~24 characters.
option-nes-power-on-ram = RAM al encender
    .help = Patrón determinista de llenado de WRAM al arrancar en frío.
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-zero = Todo ceros ($00)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-all-ff = Todo unos ($FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-alternating = Alternado 4 bytes ($00/$FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-seeded = Semilla determinista

# Context: NES / Famicom General tab, run-ahead depth. Room: ~24 characters.
option-nes-run-ahead = Run-ahead
    .help = Predice campos por delante para reducir la latencia de entrada (suspendido bajo integridad).
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-0 = Desactivado
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-1 = 1 campo
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-2 = 2 campos

# Context: NES / Famicom Video tab, colour palette selection. Room: ~24 characters.
option-nes-palette = Paleta
    .help = Paleta sintetizada integrada o archivo .pal importado.
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-auto = Automático (según estándar TV)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-custom = Personalizada (archivo .pal)

# Context: NES / Famicom Video tab, overscan crop setting. Room: ~24 characters.
option-nes-overscan-crop = Recorte de overscan
    .help = Recorta los bordes ocultos de overscan (por defecto 8 líneas arriba y abajo).
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-ntsc-8 = 8 líneas arriba y abajo (256x224)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-off = Imagen activa completa (256x240)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-all-8 = 8 px en todos los lados (240x224)

# Context: NES / Famicom Video tab, NTSC composite filter switch. Room: ~24 characters.
option-nes-ntsc-filter = Filtro compuesto NTSC
    .help = Demodulación entera de señal compuesta con dot crawl y mezcla de color.
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-off = Desactivado
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-composite = Compuesto

# Context: NES / Famicom Video tab, pixel aspect ratio choice. Room: ~24 characters.
option-nes-aspect = Relación de aspecto de píxel
    .help = Relación de aspecto de píxeles (8:7 NTSC, Rec. 601 PAL o cuadrado).
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-native = Nativa (8:7 NTSC / Rec. 601 PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-pal-11-8 = 11:8 (preajuste PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-square = 1:1 (Píxeles cuadrados)

# Context: NES / Famicom Hardware mods tab, non-stock expansion audio mod. Room: ~28 characters.
option-nes-expansion-audio-mod = Mod de audio de expansión NES-001
    .help = Enruta el audio de expansión del cartucho en una NES-001 modificada (rechazado bajo integridad).
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-off = Cableado original de consola
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-nes001-mod = Mod de audio NES-001 EXP6
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-adapter-passthrough = Paso de audio del adaptador

# Context: NES / Famicom Controls tab, controller port 1 device. Room: ~24 characters.
option-nes-port1 = Puerto de mando 1
    .help = Periférico conectado al puerto de mando 1 (Zapper, Vaus, Power Pad, Four Score o ratón SNES).
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-pad = Mando NES / Famicom
# Context: NES / Famicom port 1 choice. Room: ~16 characters.
option-nes-port1-zapper = Zapper
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-four-score = Four Score (4J)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-vaus = Arkanoid Vaus
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-b = Power Pad (Cara B)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-a = Power Pad (Cara A)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-snes-mouse = Ratón SNES

# Context: NES / Famicom Controls tab, controller port 2 / DA-15 device. Room: ~24 characters.
option-nes-port2 = Puerto de mando 2
    .help = Periférico conectado al puerto de mando 2 (o puerto de expansión Famicom DA-15).
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-pad = Mando NES / Famicom
# Context: NES / Famicom port 2 choice. Room: ~16 characters.
option-nes-port2-zapper = Zapper
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-four-score = Four Score (4J)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-hori-4p = Adaptador Hori 4 jugadores
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-vaus = Arkanoid Vaus
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-b = Power Pad (Cara B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-a = Power Pad (Cara A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-b = Family Trainer (Cara B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-a = Family Trainer (Cara A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-snes-mouse = Ratón SNES

## PC Engine / TurboGrafx-16 settings.

# Context: PC Engine General tab, console model and region choice. Room: ~24 characters.
option-pce-model = Consola
    .help = La región va fijada en la consola, así que una nueva elección reinicia el juego. Automático sigue a la tarjeta.
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-auto = Automático
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-japan = PC Engine (Japón)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-us = TurboGrafx-16 (EE. UU.)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-sgx = SuperGrafx

# Context: PC Engine General tab, which CD drive hardware the console has. Room: ~24 characters.
option-pce-cd-unit = Lector de CD
    .help = El hardware de la unidad de CD de la consola. Al cambiarlo, el juego vuelve a empezar.
# Context: PC Engine CD drive choice. Room: ~28 characters.
option-pce-cd-unit-auto = Automático
# Context: PC Engine CD drive choice; hardware names. Room: ~28 characters.
option-pce-cd-unit-interface = CD-ROM² / TurboGrafx-CD
# Context: PC Engine CD drive choice; hardware name. Room: ~28 characters.
option-pce-cd-unit-super = Super CD-ROM²
# Context: PC Engine CD drive choice; console names. Room: ~28 characters.
option-pce-cd-unit-duo = Duo / TurboDuo
# Context: PC Engine CD drive choice; a handheld console and its adapter. Room: ~28 characters.
option-pce-cd-unit-lt = PC Engine LT con PI-AD18
# Context: PC Engine General tab, which card boots the CD. Room: ~24 characters.
option-pce-system-card = System Card de CD
    .help = La tarjeta que arranca el disco. Añade su archivo en BIOS. Al cambiarla, el juego vuelve a empezar.
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-auto = Automática
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v1 = System Card 1.0
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v2 = System Card 2.x
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v3 = System Card 3.0
# Context: PC Engine CD boot card choice; product name. Room: ~28 characters.
option-pce-system-card-arcade-pro = Arcade Card Pro
# Context: PC Engine CD boot card choice; product name. Room: ~28 characters.
option-pce-system-card-arcade-duo = Arcade Card Duo
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-blue = Games Express azul
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-green = Games Express verde

# Context: PC Engine General tab, the way round the game file was copied from the card. Room: ~24 characters.
option-pce-encoding = Orden del archivo
    .help = Cómo se copió el archivo del juego desde la tarjeta. Cámbialo si el juego solo muestra una pantalla negra o basura.
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-auto = Automático
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-cpu = Estándar
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-reversed = Invertido

# Context: PC Engine General tab, the backup memory add-on for HuCard games. Room: ~30 characters.
option-pce-tennokoe2 = Unidad de guardado Tennokoe 2
    .help = Conecta el accesorio que conserva las partidas de los juegos HuCard. Al cambiarlo, el juego vuelve a empezar.
# Context: PC Engine General tab, the external save memory on the controller port. Room: ~30 characters.
option-pce-memory-base = Memory Base 128
    .help = Conecta entre la consola y el mando la memoria adicional que usan algunos juegos. Al cambiarlo, el juego vuelve a empezar.

# Context: PC Engine Video tab, how much of the picture to show. Room: ~24 characters.
option-pce-viewport = Área de imagen
    .help = Muestra el recorte estándar o el cuadro completo de PC Engine.
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-active = Recorte estándar
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-full = Cuadro completo

# Context: PC Engine General tab, run-ahead depth. Room: ~24 characters.
option-pce-run-ahead = Run-ahead
    .help = Predice el vídeo futuro manteniendo la línea de tiempo actual de controles y audio.
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-off = Desactivado
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-1 = 1 campo
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-2 = 2 campos

# Context: PC Engine Video tab, switch for the blur of the handheld PC Engine GT screen. Room: ~24 characters.
option-pce-lcd = Pantalla LCD de GT
    .help = Mezcla cada imagen con la anterior, como en la pantalla de PC Engine GT y TurboExpress.
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-off = Desactivada
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-on = Activada

## Atari 7800.

# Context: Atari 7800 General tab, the television standard of the console. Room: ~24 characters.
option-a7800-region = Estándar de TV
    .help = Automático usa el estándar que registra el juego, y NTSC si no registra ninguno. Cada estándar necesita su propia BIOS.
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-auto = Automático
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-ntsc = NTSC
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-pal = PAL

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-1 = Puerto izquierdo
    .help = Lo que está conectado en este puerto.
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-auto = Según el juego
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-proline = Mando ProLine
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-joystick = Joystick Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-paddles = Paddles Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-lightgun = Pistola de luz XG-1
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-driving = Mando de conducción
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-keypad = Teclado Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-trackball = Trak-Ball
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-st-mouse = Ratón de Atari ST
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-amiga-mouse = Ratón de Amiga
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-snes2atari = Adaptador SNES2Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-none = Nada

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-2 = Puerto derecho
    .help = Lo que está conectado en este puerto. Un SaveKey o AtariVox elegido en un juego que empezó sin él se aplica en el próximo inicio.
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-auto = Según el juego
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-proline = Mando ProLine
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-joystick = Joystick Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-paddles = Paddles Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-lightgun = Pistola de luz XG-1
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-driving = Mando de conducción
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-keypad = Teclado Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-trackball = Trak-Ball
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-st-mouse = Ratón de Atari ST
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-amiga-mouse = Ratón de Amiga
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-snes2atari = Adaptador SNES2Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-atarivox = SaveKey / AtariVox
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-none = Nada

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-left = Dificultad izquierda
    .help = El interruptor de dificultad al encender. Una consola sale de fábrica en B (Amateur).
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-b = B (Amateur)
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-a = A (Pro)

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-right = Dificultad derecha
    .help = El interruptor de dificultad al encender. Una consola sale de fábrica en B (Amateur).
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-b = B (Amateur)
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-a = A (Pro)

# Context: Atari 7800 General tab, speculative run-ahead depth. Room: ~24 characters.
option-a7800-run-ahead = Run-ahead
    .help = Muestra la imagen uno o dos campos por delante de los controles para ocultar el retardo. Cada campo cuesta el mismo tiempo de proceso otra vez.
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-0 = Desactivado
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-1 = 1 campo
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-2 = 2 campos

# Context: Atari 7800 Video tab, how much of the picture to show. Room: ~24 characters.
option-a7800-crop = Imagen visible
    .help = Cuánta imagen se muestra.
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-stock = Televisor
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-safe = Área segura de TV
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-full = Cuadro completo

# Context: Atari 7800 Cartridge section, the sound chip on the cartridge. POKEY is a chip name. Room: ~24 characters.
option-a7800-sound = Chip de sonido
    .help = Qué chip POKEY lleva el cartucho. Según el juego sigue su cabecera o la base de datos de cartuchos.
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-auto = Según el juego
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-none = Ninguno
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0440 = POKEY en $0440
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0450 = POKEY en $0450
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-dual = Dos POKEY
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0800 = POKEY en $0800
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-4000 = POKEY en $4000

# Context: Atari 7800 General tab, the expansion under the game cartridge. Room: ~24 characters.
option-a7800-hsc = Expansión de cartucho
    .help = Elige la expansión que se conecta debajo del cartucho. Según el juego usa su cabecera o la base de datos de cartuchos.
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-auto = Según el juego
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-on = High Score Cartridge
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-off = No
# Context: Choice of the Atari 7800 cartridge expansion option. XM is a product name. Room: ~28 characters.
option-a7800-hsc-xm = XM

# Context: Atari 7800 Video tab, the color table. Room: ~24 characters.
option-a7800-palette = Paleta
    .help = Tabla de colores con la que se muestran los códigos de color de la consola.
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-auto = Estándar de la consola
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-ntsc = NTSC
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-pal = PAL
# Context: Atari 7800 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a7800-artifact = Colores de artefacto
    .help = Añade los colores extra que algunos juegos usaban en televisores antiguos. Solo en consolas NTSC.
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-off = No
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-normal = Sí
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a7800-artifact-reversed = Sí, colores invertidos

## PC Engine controller port (#568).

# Context: PC Engine settings, controller port device. Room: ~30 characters.
option-pce-port = Puerto del mando
    .help = Lo que está conectado a la consola. Una nueva elección reinicia el juego.
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-pad = Mando de 2 botones
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-turbo-pad = Mando turbo
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue3 = Avenue Pad 3
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue6 = Avenue Pad 6
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-multitap = TurboTap
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-mouse = Ratón
# Context: PC Engine settings, TurboTap socket 1 device. Room: ~30 characters.
option-pce-tap1 = Toma 1 del TurboTap
    .help = Lo que está conectado a esta toma del TurboTap. Una nueva elección reinicia el juego.
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-pad = Mando
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-mouse = Ratón
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-empty = Vacía
# Context: PC Engine settings, TurboTap socket 2 device. Room: ~30 characters.
option-pce-tap2 = Toma 2 del TurboTap
    .help = Lo que está conectado a esta toma del TurboTap. Una nueva elección reinicia el juego.
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-pad = Mando
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-mouse = Ratón
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-empty = Vacía
# Context: PC Engine settings, TurboTap socket 3 device. Room: ~30 characters.
option-pce-tap3 = Toma 3 del TurboTap
    .help = Lo que está conectado a esta toma del TurboTap. Una nueva elección reinicia el juego.
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-pad = Mando
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-mouse = Ratón
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-empty = Vacía
# Context: PC Engine settings, TurboTap socket 4 device. Room: ~30 characters.
option-pce-tap4 = Toma 4 del TurboTap
    .help = Lo que está conectado a esta toma del TurboTap. Una nueva elección reinicia el juego.
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-pad = Mando
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-mouse = Ratón
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-empty = Vacía
# Context: PC Engine settings, TurboTap socket 5 device. Room: ~30 characters.
option-pce-tap5 = Toma 5 del TurboTap
    .help = Lo que está conectado a esta toma del TurboTap. Una nueva elección reinicia el juego.
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-pad = Mando
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-mouse = Ratón
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-empty = Vacía
# Context: PC Engine settings, turbo switch of button I. Room: ~30 characters.
option-pce-turbo-i = Turbo I
    .help = El interruptor turbo del botón I, en todos los mandos que lo tienen.
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-off = Desactivado
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-fast = Rápido
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-slow = Lento
# Context: PC Engine settings, turbo switch of button II. Room: ~30 characters.
option-pce-turbo-ii = Turbo II
    .help = El interruptor turbo del botón II, en todos los mandos que lo tienen.
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-off = Desactivado
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-fast = Rápido
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-slow = Lento
# Context: PC Engine settings, Avenue Pad 3 wiring. Room: ~30 characters.
option-pce-avenue3-switch = Botón III del Avenue Pad 3
    .help = Qué botón pulsa III.
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-select = Select
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-run = Run
# Context: PC Engine settings, Avenue Pad 6 mode switch. Room: ~30 characters.
option-pce-avenue6-mode = Modo del Avenue Pad 6
    .help = Seis botones para los juegos que los leen, dos para los que no.
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-six = 6 botones
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-two = 2 botones

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Atari 5200 General tab: how many controller ports the console has. Room: ~24 characters.
option-a5200-model = Consola
    .help = Cuántos puertos de mando tiene la consola.
# Context: Console choice. Room: ~32 characters.
option-a5200-model-four = Cuatro puertos de mando
# Context: Console choice. Room: ~32 characters.
option-a5200-model-two = Dos puertos de mando
# Context: Atari 5200 Controls tab: what is plugged into port 1. Room: ~28 characters.
option-a5200-port1 = Mando del puerto 1
    .help = Qué hay conectado en este puerto de la consola.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-wico = Stick analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-masterplay = Masterplay con joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-none = Nada
# Context: Atari 5200 Controls tab: what is plugged into port 2. Room: ~28 characters.
option-a5200-port2 = Mando del puerto 2
    .help = Qué hay conectado en este puerto de la consola.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-wico = Stick analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-masterplay = Masterplay con joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-none = Nada
# Context: Atari 5200 Controls tab: what is plugged into port 3. Room: ~28 characters.
option-a5200-port3 = Mando del puerto 3
    .help = Qué hay conectado en este puerto de la consola.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-wico = Stick analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-masterplay = Masterplay con joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-none = Nada
# Context: Atari 5200 Controls tab: what is plugged into port 4. Room: ~28 characters.
option-a5200-port4 = Mando del puerto 4
    .help = Qué hay conectado en este puerto de la consola.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-wico = Stick analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-masterplay = Masterplay con joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-none = Nada
# Context: Atari 5200 Video tab: which colors the picture uses. Room: ~24 characters.
option-a5200-palette = Paleta
    .help = Qué colores usa la imagen.
# Context: Palette choice: colors measured from a real console. Room: ~24 characters.
option-a5200-palette-measured = Como una consola real
# Context: Palette choice: the standard comparison colors. Room: ~24 characters.
option-a5200-palette-reference = Estándar
# Context: Atari 5200 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a5200-artifact = Colores de artefacto
    .help = Añade los colores extra que algunos juegos usaban en televisores antiguos.
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-off = No
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-normal = Sí
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a5200-artifact-reversed = Sí, colores invertidos
# Context: Atari 5200 Video tab: the shape of the picture. Room: ~24 characters.
option-a5200-aspect = Relación de aspecto
    .help = La forma de la imagen.
# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a5200-aspect-television = Televisor
# Context: Aspect choice. Room: ~24 characters.
option-a5200-aspect-square = Píxeles cuadrados

## Game Boy Advance settings.

# Context: Game Boy Advance General tab, which BIOS to run. Room: ~24 characters.
option-gba-bios = BIOS
    .help = Automático usa tu volcado de BIOS si hay uno en Ajustes → BIOS; si no, la BIOS abierta integrada.
# Context: Game Boy Advance BIOS choice. Room: ~24 characters.
option-gba-bios-auto = Automático
# Context: Game Boy Advance BIOS choice: the dump of the original BIOS. Room: ~24 characters.
option-gba-bios-stock = BIOS original
# Context: Game Boy Advance BIOS choice: the built-in replacement. Room: ~24 characters.
option-gba-bios-open = BIOS abierta
# Context: Game Boy Advance General tab, how a game starts. Room: ~24 characters.
option-gba-boot = Arranque
    .help = Intro muestra el inicio de la BIOS antes del juego. Directo empieza en el cartucho.
# Context: Game Boy Advance boot path choice: play the startup animation. Room: ~24 characters.
option-gba-boot-intro = Intro
# Context: Game Boy Advance boot path choice: skip to the cartridge. Room: ~24 characters.
option-gba-boot-direct = Directo
# Context: Game Boy Advance General tab, the kind of save memory on the cartridge. Room: ~24 characters.
option-gba-save-type = Tipo de guardado
    .help = Cámbialo solo si un juego no conserva su partida. El juego debe reiniciarse para usarlo.
# Context: Game Boy Advance save type choice: use the detected type. Room: ~28 characters.
option-gba-save-type-auto = Automático (detectado)
# Context: Game Boy Advance save type choice: no save memory. Room: ~28 characters.
option-gba-save-type-none = Sin guardado
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-sram = SRAM 32 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-flash64 = Flash 64 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-flash128 = Flash 128 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-eeprom512 = EEPROM 512 B
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-eeprom8k = EEPROM 8 KiB
# Context: Game Boy Advance General tab, whether the cartridge has a real-time clock chip. Room: ~24 characters.
option-gba-clock = Reloj del cartucho
    .help = Actívalo para un juego con reloj en tiempo real que Automático no reconoce.
# Context: Game Boy Advance cartridge clock choice. Room: ~24 characters.
option-gba-clock-auto = Automático
# Context: Game Boy Advance cartridge clock choice: the cartridge has a clock. Room: ~24 characters.
option-gba-clock-on = Presente
# Context: Game Boy Advance cartridge clock choice: the cartridge has no clock. Room: ~24 characters.
option-gba-clock-off = Ausente
# Context: General tab of a system with a clock, the time its clock starts from. Room: ~24 characters.
option-clock-start = Hora inicial del reloj
    .help = La hora del equipo adelanta el reloj guardado según el tiempo transcurrido. Fija empieza siempre en la misma fecha y no guarda nada.
# Context: Clock start choice: the computer's time. Room: ~28 characters.
option-clock-start-host = Hora del equipo
# Context: Clock start choice: a fixed date; $date is that date, such as 2000-01-01. Room: ~28 characters.
option-clock-start-fixed = Fija ({ $date })
# Context: Game Boy Advance General tab, emulator log ports for homebrew developers. Room: ~24 characters.
option-gba-log-ports = Registro de depuración
    .help = Añade los puertos de registro de mGBA y no$gba, que la consola no tiene; los mensajes aparecen en la consola del depurador. El juego debe reiniciarse para usarlo.
# Context: Game Boy Advance homebrew debug log choice: not present. Room: ~24 characters.
option-gba-log-ports-off = No
# Context: Game Boy Advance homebrew debug log choice: present. Room: ~24 characters.
option-gba-log-ports-on = Sí
# Context: Game Boy Advance Video tab, which handheld screen the picture imitates. Room: ~24 characters.
option-gba-screen = Modelo de pantalla
    .help = La pantalla que imita la imagen. Por ahora todos los modelos muestran colores sin filtrar: aún no hay perfiles medidos.
# Context: Game Boy Advance screen model choice: the original handheld. Room: ~32 characters.
option-gba-screen-agb = Game Boy Advance (AGB)
# Context: Game Boy Advance screen model choice: GBA SP with front light. Room: ~32 characters.
option-gba-screen-ags001 = GBA SP (AGS-001)
# Context: Game Boy Advance screen model choice: GBA SP with backlight. Room: ~32 characters.
option-gba-screen-ags101 = GBA SP (AGS-101)
# Context: Game Boy Advance screen model choice: Game Boy Micro. Room: ~32 characters.
option-gba-screen-oxy = Game Boy Micro (OXY)
# Context: Game Boy Advance screen model choice: the GameCube adapter. Room: ~32 characters.
option-gba-screen-gbp = Game Boy Player
# Context: Game Boy Advance Video tab, LCD frame blending. Room: ~24 characters.
option-gba-blend = Mezcla de fotogramas
    .help = Mezcla cada fotograma con el anterior, como hacía el LCD lento. La necesitan los juegos que parpadean a propósito.
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-off = Desactivada
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-quarter = 25%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-half = 50%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-three-quarters = 75%
# Context: Game Boy Advance Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gba = Presentación LCD
    .help = Un preajuste dibujado sobre la pantalla, nunca sobre los menús. Necesita OpenGL; sin él, la imagen se dibuja simple. El modelo de pantalla y la mezcla están aparte en esta página.

## Atari Jaguar and Jaguar CD rows (issue #718).

# Context: Jaguar settings, the TV standard the console is built for. Room: ~24 characters.
option-jag-region = Estándar de vídeo
    .help = La norma de televisión de la consola.
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-ntsc = NTSC (60 Hz)
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-pal = PAL (50 Hz)
# Context: Jaguar settings, which console boot ROM starts the game. Room: ~24 characters.
option-jag-boot-rom = ROM de arranque
    .help = Automática usa el archivo elegido en Ajustes → BIOS; si no hay, Series K y después Model M. La ROM de arranque abierta de TopEmu no necesita archivo, omite la comprobación de inicio original y solo inicia cartuchos. Con cartuchos, Automática la usa cuando no se encuentra ninguna ROM de arranque y el modo Hardcore está desactivado, y para un archivo sin cabecera de arranque cuando no se encuentra ningún Stubulator. Algunos juegos pueden no funcionar con ella. Los estados guardados y las películas solo se cargan con la ROM de arranque con la que se crearon.
# Context: Jaguar settings, a choice of Boot ROM. Room: ~32 characters.
option-jag-boot-rom-auto = Automática
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-k = Series K
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-m = Model M
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub93 = Stubulator '93
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub94 = Stubulator '94
# Context: Jaguar settings, a choice of Boot ROM: the boot ROM made by the TopEmu project. Room: ~32 characters.
option-jag-boot-rom-topemu = ROM de arranque abierta de TopEmu
# Context: Jaguar settings, which Jaguar CD unit BIOS is used. Room: ~24 characters.
option-jag-cd-unit = BIOS del CD
    .help = Las ROM de arranque Stubulator necesitan la BIOS de desarrollo.
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-retail = Comercial
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-developer = Desarrollo
# Context: Jaguar settings, the flash chip of the Memory Track save cartridge. Room: ~24 characters.
option-jag-memory-track-chip = Memory Track
    .help = Se instala cuando se elige la imagen de su cartucho en Ajustes → BIOS.
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-atmel = Flash Atmel
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-amd = Flash AMD
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-off = No instalado
# Context: Jaguar settings, what is plugged into controller port 1. Room: ~24 characters.
option-jag-port-1 = Puerto de mando 1
    .help = El mando conectado a este puerto.
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-none = Nada conectado
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-pad = Mando de Jaguar
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary = Mando giratorio
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary-id = Mando giratorio (detectable)
# Context: Jaguar settings, what is plugged into controller port 2. Room: ~24 characters.
option-jag-port-2 = Puerto de mando 2
    .help = El mando conectado a este puerto.
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-none = Nada conectado
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-pad = Mando de Jaguar
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary = Mando giratorio
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary-id = Mando giratorio (detectable)
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-st = Ratón de Atari ST
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga = Ratón de Amiga
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga-st = Ratón de Amiga en adaptador ST
# Context: Heading of the Jaguar hardware options in the settings.
option-category-jag-machine = Consola Jaguar
# Context: Jaguar machine option with its help text: how fast the CD unit reads data.
option-jag-cd-speed = Velocidad de datos del CD
    .help = Una velocidad fija requiere un firmware de CD verificado y solo afecta a los datos. El audio del CD sigue a 44,1 kHz.
# Context: Value of CD data speed: the game chooses the speed.
option-jag-cd-speed-native = Controlada por el juego
# Context: Value of CD data speed: always single speed.
option-jag-cd-speed-1x = Fija 1×
# Context: Value of CD data speed: always double speed.
option-jag-cd-speed-2x = Fija 2×
# Context: Jaguar machine option with its help text: overclocks the whole console.
option-jag-clock-scale = Reloj de la consola
    .help = Escala a la vez los relojes de la CPU, el bus, el vídeo y el audio interno.
# Context: Value of Console clock: the original speed.
option-jag-clock-scale-1-1 = Original (1/1)
# Context: Value of Console clock: 25 percent faster, as a fraction.
option-jag-clock-scale-5-4 = 5/4
# Context: Jaguar machine option with its help text: a speed-up while the console waits. 68000 is a processor.
option-jag-idle-loop-skip = Omitir bucles inactivos
    .help = Omite las lecturas de bus en un salto del 68000 a sí mismo en la ROM de la consola. Puede cambiar la contención.
# Context: Jaguar option with its help text: shows the picture earlier to reduce input delay.
option-jag-run-ahead = Run-ahead
    .help = Muestra un campo previsto; el audio y las partidas siguen en el campo retenido.
# Context: Value of Run-ahead: disabled.
option-jag-run-ahead-0 = Desactivado
# Context: Value of Run-ahead: one field, a 60th or 50th of a second.
option-jag-run-ahead-1 = 1 campo
# Context: Value of Run-ahead: two fields.
option-jag-run-ahead-2 = 2 campos

# Context: System settings, profile selector. Room: ~28 characters.
execution-profile = Perfil de ejecución
# Context: Reference model. Room: ~12 characters.
execution-exact = Preciso
# Context: Qualified lighter profile. Room: ~12 characters.
execution-play = Equilibrado
# Context: Lightest profile. Room: ~12 characters.
execution-fast = Más rápido
# Context: System settings, below the profile selector.
execution-help = Preciso usa el modelo de referencia. Los perfiles más ligeros pueden reducir la carga de la CPU. Los cambios se aplican al iniciar de nuevo.
# Context: Slowdown banner, potential saving before listing the timing differences.
execution-fast-saving = Puede reducir la carga de la CPU.
# Context: Slowdown banner, potential saving of Balanced. That profile has no timing differences to list.
execution-play-saving = Puede reducir la carga de la CPU.
# Context: Settings and slowdown banner, approximate timing on a 32X cartridge. Keep TAS/FRC.
execution-fast-note-s32x = En 32X, el perfil Más rápido usa planificación cooperativa y aproxima el arbitraje de TAS/FRC y la temporización del relleno automático.
# Context: Settings and slowdown banner, approximate timing on 32X CD. Keep TAS/FRC.
execution-fast-note-x32cd = En 32X CD, el perfil Más rápido usa planificación cooperativa y aproxima el arbitraje de TAS/FRC y la temporización del relleno automático.
# Context: Settings and slowdown banner, approximate 3DO device and CEL rendering timing.
execution-fast-note-tdo = En 3DO, Más rápido alterna los dispositivos cada 64 ciclos y promedia las esperas de CEL. La imagen puede adelantarse o retrasarse un campo.
# Context: Settings and slowdown banner, approximate Jaguar and Jaguar CD bus and blitter timing.
execution-fast-note-jag = En Jaguar y Jaguar CD, el perfil Más rápido aproxima la contención del bus en turnos de 64 ciclos y ejecuta el blitter en la misma rutina, lo que puede alterar el momento en que termina.
# Context: 32X cartridge or 32X CD launch refused because Strict video needs the reference model.
execution-strict-video-requires-exact = En 32X y 32X CD, Vídeo estricto requiere el perfil Preciso. Desactiva Vídeo estricto para usar el perfil Más rápido.
# Context: Debugger refusal when the current profile cannot expose precise timing.
execution-debugger-requires-exact = El depurador requiere el perfil Preciso. Elige Preciso en los ajustes del juego y vuelve a abrirlo.
# Context: Integrity claim refused because the current session does not run the reference model.
execution-claim-requires-exact = Las acreditaciones de integridad requieren que el juego se ejecute con el perfil Preciso.
# Context: Disabled selector or stale request during a locked session.
execution-locked = Antes de cambiar de perfil, sal del modo Hardcore, detén la grabación o reproducción y termina la partida en red.
# Context: Warning before a cold restart. Only durable in-game saves survive.
execution-restart-help = Solo se conservan las partidas guardadas en el juego. Se pierden el progreso sin guardar y el rebobinado.
# Context: Button that flushes save media before a cold restart.
execution-restart = Guardar batería y reiniciar ahora
# Context: Button that stores a game preference without restarting.
execution-next = Aplicar en el próximo inicio
# Context: System-wide checkbox. $system is the console name.
execution-mute = No sugerir perfiles más ligeros para { $system }
# Context: Explicit launch refusal. $profile is the requested profile.
execution-unavailable = El perfil «{ $profile }» no está disponible para este hardware en esta versión. Elige Preciso o usa una versión compatible.
# Context: Config warning. $profile is the localized profile name or an unknown stored value and $key is the setting key.
execution-fallback = El perfil «{ $profile }» guardado para { $key } no está disponible. Se conserva la preferencia y se usará Preciso.
# Context: Banner during play after sustained slowdown or audio underruns.
execution-slowdown = El juego no mantiene la velocidad normal.
# Context: Button proposing the next lighter profile. $profile is its localized name.
execution-switch = Cambiar a { $profile }
# Context: Dismiss suggestions until the game closes.
execution-not-now = Ahora no
# Context: Disable suggestions for this system across games.
execution-do-not-ask = No volver a preguntar
# Context: Return from the restart choices to the suggestion.
execution-back = Atrás
# Context: The running session refused a live switch.
execution-switch-failed = No se pudo cambiar de perfil. Revisa la sesión actual en Ajustes.
