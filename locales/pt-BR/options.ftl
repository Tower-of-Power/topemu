# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/options.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Fast-forward (Playback page).

# Context: Settings page, label of the fast-forward speed picker. Room: ~24 characters.
option-fast-forward-speed = Velocidade do avanço rápido
# Context: Fast-forward speed picker, the choice with no speed cap. Room: ~12 characters.
option-fast-forward-speed-unlimited = Ilimitada

## Categories: the per-system tabs and the workarounds fold.

# Context: Per-system settings tab with the console, board and run-ahead options. Room: ~20 characters.
option-category-general = Geral
# Context: Per-system settings tab with the controllers and their buttons. Room: ~20 characters.
option-category-controls = Controles
# Context: Per-system settings tab with the picture options. Room: ~20 characters.
option-category-video = Vídeo
# Context: Per-system settings tab with the sound options. Room: ~20 characters.
option-category-audio = Áudio
# Context: Fold on the General tab over the registered emulation workarounds (developer options). Room: ~20 characters.
option-category-hacks = Ajustes de precisão

## Any off/on choice without a message of its own.

# Context: Switch caption of any off/on option while it is off. Room: ~10 characters.
option-toggle-off = Desligado
# Context: Switch caption of any off/on option while it is on. Room: ~10 characters.
option-toggle-on = Ligado

## Mega Drive family: console (shared by Mega Drive, Mega CD, 32X, 32X CD and Mega LD).

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = Firmware TMSS
    .help = Usa o firmware TMSS selecionado ou a ROM de boot aberta embutida.

# Context: Mega Drive Video tab, switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = Vídeo estrito
    .help = Usa o renderizador mais lento e preciso. No 32X e no 32X CD, Vídeo estrito exige o perfil Preciso.

# Context: 32X CD General tab (advanced), the execution profile: Fastest or Accurate (debugger). Room: ~24 characters.
option-32xcd-profile = Perfil de execução
    .help = Preciso ativa o depurador. A mudança de perfil vale quando o disco for aberto de novo.
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-32xcd-profile-play = Mais rápido
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = Preciso

# Context: General tab, run-ahead (a predicted picture that hides input lag). Room: ~24 characters.
option-run-ahead = Run-ahead
    .help = Mostra uma imagem prevista à frente do áudio. Fica suspenso enquanto o depurador está armado ou o modo de integridade está ligado.
# Context: Run-ahead choice: no frames run ahead. Room: ~32 characters.
option-run-ahead-0 = Desligado

# Context: Game settings, Virtua Racing's SVP chip clock (an enhancement). Room: ~24 characters.
option-hack-0021 = Multiplicador do clock do SVP
    .help = Roda o chip SVP mais rápido que o hardware real. Pode aumentar a taxa de quadros de cenas 3D quando o SVP é o gargalo. Não é preciso; pode quebrar código sensível a tempo. 1× corresponde ao hardware.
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
option-hack-0027 = Acesso rápido à ROM do cartucho (homebrew)
    .help = Remove os wait states de leitura do cartucho do 32X. Alguns homebrews feitos em emuladores precisam disso para rodar na taxa de quadros total. Os processadores do 32X passam a executar mais código em cada quadro, então a emulação exige mais CPU deste computador e pode cair abaixo da velocidade total. Não é fiel ao hardware real; deixe desligado em jogos comerciais. As mudanças valem no próximo início, porque o tempo do cartucho faz parte do estado salvo da máquina e da identidade de replay.

## Mega Drive family: controllers.

# Context: Mega Drive Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-md-pad-1 = Controle 1
    .help = Escolha o que está conectado a esta porta.
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-none = Desconectado
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-3 = Controle de 3 botões
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-6 = Controle de 6 botões
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-sega-mouse = Sega Mouse (2 botões)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-mega-mouse = Mega Mouse (4 botões)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-saturn-keyboard = Teclado do Saturn (via adaptador)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-team-player = Team Player (4 controles)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-low = Teclado PS/2 (adaptador D0/D1)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-high = Teclado PS/2 (adaptador D2/D3)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-activator = Activator

# Context: Mega Drive Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-md-pad-2 = Controle 2
    .help = Escolha o que está conectado a esta porta.
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-none = Desconectado
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-3 = Controle (3 botões)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-6 = Controle (6 botões)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-sega-mouse = Sega Mouse (2 botões)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-mega-mouse = Mega Mouse (4 botões)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-saturn-keyboard = Teclado do Saturn (via adaptador)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-team-player = Team Player (4 controles)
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
option-md-pad-2-ea-tap = EA 4 Way Play (usa as duas portas)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-xband-keyboard = Teclado XBAND

# Context: Mega Drive Controls tab, switch that draws a crosshair for a light gun. Room: ~24 characters.
option-md-gun-crosshair = Mira da pistola de luz
    .help = Mostra uma mira sobre a imagem do jogo. A mira com o mouse continua ativa quando ela está oculta.

# Context: Mega Drive Controls tab, switch that marks light-gun shots. Room: ~24 characters.
option-md-gun-shot-marker = Mostrar marca de tiro
    .help = Marca brevemente os tiros, as recargas fora da tela e o Start do Justifier sobre a imagem do jogo.

## Mega Drive family: video.

# Context: Mega Drive Video tab (advanced), the colour table of the video output. Room: ~24 characters.
option-dac-profile = Perfil do DAC
    .help = Seleciona a tabela de cores usada na saída de vídeo.
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-measured-1 = Medido (cores do Mega Drive original)
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-placeholder-1 = Provisório (saída preta)

# Context: Mega Drive Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-md-interlace = Apresentação entrelaçada
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-single = Campo único

# Context: Mega Drive Video tab, how much of the picture around the active area is shown. Room: ~24 characters.
option-md-aperture = Área de vídeo
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-active = Área ativa
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-aperture = Abertura completa

# Context: Mega Drive Video tab, finer rendering of the pictures the Mega CD graphics chip rotates and scales. Room: ~24 characters.
option-mcd-internal-resolution = Detalhe de escala Mega CD
    .help = Desenha com mais detalhe as imagens que o Mega CD gira ou escala. Usa mais CPU. Não é fiel ao hardware real. Fica suspenso com o modo de integridade ligado. Não afeta jogos de cartucho nem de 32X CD.
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-native = Nativa
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-2x = 2×
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-4x = 4×

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = Perfil de mixagem
    .help = Usa o equilíbrio entre FM e PSG medido no modelo de console escolhido. Personalizado permite ajustar os dois níveis.
# Context: Mix profile choice that unlocks the two volume rows. Room: ~32 characters.
option-md-mix-profile-custom = Personalizado

# Context: Mega Drive Audio tab, FM volume row shown for the Custom mix. Room: ~32 characters.
option-md-fm-volume = Volume FM (inclui DAC)

# Context: Mega Drive Audio tab, PSG volume row shown for the Custom mix. Room: ~24 characters.
option-md-psg-volume = Volume do PSG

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
option-md-psg-tone-0 = Tom 0 do PSG

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 1. Room: ~24 characters.
option-md-psg-tone-1 = Tom 1 do PSG

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 2. Room: ~24 characters.
option-md-psg-tone-2 = Tom 2 do PSG

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the PSG noise channel. Room: ~24 characters.
option-md-psg-noise = Ruído do PSG

## Auto HDR

# Context: Global Video page and living room. Feature name for extending game highlights on HDR displays.
option-auto-hdr = Auto HDR
# Context: Auto HDR mode that keeps the SDR output.
option-auto-hdr-off = Desativado
# Context: Gentlest Auto HDR mode.
option-auto-hdr-subtle = Sutil
# Context: Medium Auto HDR mode.
option-auto-hdr-balanced = Equilibrado
# Context: Strongest Auto HDR mode.
option-auto-hdr-vivid = Intenso
# Context: Auto HDR control on the global Video page. The picture stays SDR when the display has no usable headroom.
option-auto-hdr-help = Realce as áreas claras do jogo em uma tela HDR sem alterar as sombras e os tons médios.
# Context: Reference brightness of white in ordinary SDR content.
option-auto-hdr-white = Branco SDR
# Context: Brightness reference for SDR. On macOS the system controls the absolute brightness.
option-auto-hdr-white-help = O ajuste automático usa 203 nits. No macOS, 203 equivale ao branco SDR do sistema.
# Context: Upper limit on highlight brightness in nits.
option-auto-hdr-peak = Brilho máximo
# Context: The brightness cap can only reduce the live display peak.
option-auto-hdr-peak-help = O ajuste automático acompanha o limite da tela. Escolha um valor menor para suavizar os clarões.
# Context: Default reference white or live display peak, depending on the row.
option-auto-hdr-auto = Automático
# Context: Brightness choice. $nits is the numeric luminance in cd/m².
option-auto-hdr-nits = { $nits } nits
# Context: Auto HDR was requested but the chosen white, display or renderer has no usable HDR output.
option-auto-hdr-sdr = SDR · HDR indisponível com esta tela, este renderizador ou este ajuste de branco SDR.
# Context: An OpenGL preset takes precedence over Auto HDR.
option-auto-hdr-shader = SDR · Desative a predefinição de shader do OpenGL para usar o Auto HDR.
# Context: The user set the peak at or below reference white.
option-auto-hdr-limit = SDR · Para ativar o HDR, defina o brilho máximo acima do branco SDR.
# Context: Negotiated floating-point output. $headroom is the peak divided by reference white.
option-auto-hdr-linear = HDR linear estendido · Até { $headroom } vezes o branco SDR
# Context: Negotiated HDR10 output. $headroom is the peak divided by reference white.
option-auto-hdr-pq = HDR10 PQ · Até { $headroom } vezes o branco SDR

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = Shader
    .help = Um preset desenhado sobre a imagem do jogo, nunca sobre os menus. Exige OpenGL; sem ele a imagem é desenhada sem efeito.
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = Desligado
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = Scanlines
# Context: Shader preset simulating a CRT electron beam and phosphor stripes. Room: ~32 characters.
option-shader-crt-beam = Feixe CRT
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x
# Context: Shader preset choice that draws the player's own preset file. Also the living room's Display panel value. Room: ~32 characters.
option-shader-custom = Preset personalizado

# Context: Neo Geo Pocket Video tab, the same shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-ngp = Apresentação do LCD
    .help = Um preset desenhado sobre a tela, nunca sobre os menus. Exige OpenGL; sem ele a imagem é desenhada sem efeito. O rastro do LCD e a grade de pixels são opções separadas nesta página.

# Context: Mega Drive Video tab, blending of dithered transparency. Room: ~24 characters.
option-md-dither-blending = Mistura de dithering
    .help = Mistura os padrões de pontos que os jogos usavam para transparência e degradês. Misturar suaviza a imagem inteira. Inteligente só mistura padrões detectados. Não é aplicado à vista de três painéis sem shader. Quadros de CPU muito grandes também ficam sem filtro.
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-off = Desligado
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-blend = Misturar
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-smart = Inteligente

# Context: Master System Video tab, blending of dithered transparency. Room: ~24 characters.
option-sms-dither-blending = Mistura de dithering
    .help = Mistura os padrões de pontos que os jogos usavam para transparência e degradês. Misturar suaviza a imagem inteira. Inteligente só mistura padrões detectados. Não é aplicado à vista de três painéis sem shader. Quadros de CPU muito grandes também ficam sem filtro.
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-off = Desligado
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-blend = Misturar
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-smart = Inteligente

# Context: 32X Video tab, blending of dithered transparency. Room: ~24 characters.
option-32x-dither-blending = Mistura de dithering
    .help = Mistura os padrões de pontos que os jogos usavam para transparência e degradês. Misturar suaviza a imagem inteira. Inteligente só mistura padrões detectados. Não é aplicado à vista de três painéis sem shader. Quadros de CPU muito grandes também ficam sem filtro.
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-off = Desligado
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-blend = Misturar
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-smart = Inteligente

# Context: Game Gear Video tab, blending of dithered transparency. Room: ~24 characters.
option-gg-dither-blending = Mistura de dithering
    .help = Mistura os padrões de pontos que os jogos usavam para transparência e degradês. Misturar suaviza a imagem inteira. Inteligente só mistura padrões detectados. Não é aplicado à vista de três painéis sem shader. Quadros de CPU muito grandes também ficam sem filtro.
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-off = Desligado
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-blend = Misturar
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-smart = Inteligente

# Context: Settings, switch that shows compatibility diagnostics for homebrew games. Room: ~24 characters.
option-guest-diagnostics = Diagnóstico de homebrew
    .help = Mostra possíveis problemas de compatibilidade de hardware em um jogo, com um prompt que você pode copiar para um assistente de IA.

## Master System family: Enhanced PSG (also the Audio tab's Enhancements row).

# Context: Audio tab, the Enhanced PSG sound enhancement; "Enhanced PSG" is a feature name. Room: ~28 characters.
option-sms-enhanced-psg = Enhanced PSG (melhoria)

## Game Boy / Game Boy Color settings.

# Context: Game Boy General tab, hardware model choice. Room: ~24 characters.
option-gb-model = Modelo de hardware
    .help = Automático executa jogos de Game Boy Color e híbridos em CGB, e jogos monocromáticos em DMG.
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
option-gb-on-gba = Rodar como em um GBA
    .help = Joga em um Game Boy Advance, qualquer que seja o modelo de hardware. L ou R alterna entre imagem centralizada e esticada, e as cores seguem o modelo de tela do GBA.

# Context: Game Boy General tab, global preference to run monochrome games on Game Boy Color. Room: ~28 characters.
option-gb-prefer-cgb = Preferir Game Boy Color
    .help = Quando Modelo de hardware estiver em Automático, executa jogos monocromáticos no Game Boy Color com colorização DMG.

# Context: Game Boy General tab, boot ROM policy. Room: ~24 characters.
option-gb-boot-mode = ROM de boot
    .help = Automático usa a ROM de boot oficial verificada se instalada; caso contrário, joga com a ROM de boot aberta ou handover.
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-auto = Automático (oficial se instalada, senão aberta)
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-official = ROM de boot oficial obrigatória
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-open = ROM de boot aberta
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-fast = Boot rápido (pular abertura)

# Context: Game Boy General tab (advanced), developer cold-boot RAM randomisation. Room: ~28 characters.
option-gb-power-on-random = Aleatorização na inicialização
    .help = Opção de desenvolvimento: usa uma nova semente aleatória na RAM não inicializada a cada boot frio em vez do padrão determinístico.

# Context: Game Boy General tab, speculative run-ahead depth. Room: ~24 characters.
option-gb-run-ahead = Run-ahead
    .help = Reduz a latência de entrada avançando um ou dois quadros especulativamente. Desativado no modo Hardcore.
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-0 = Desligado
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-1 = Um quadro
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-2 = Dois quadros

# Context: Game Boy Video tab, monochrome DMG shade palette. Room: ~24 characters.
option-gb-palette = Paleta DMG
    .help = Paleta de cores usada na saída monocromática do Game Boy.
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-auto = Automática (por console)
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-green = Verde DMG clássico
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-pocket = Cinza Pocket
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-amber = Âmbar quente
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-classic = Oliva clássico
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-custom = Paleta do usuário

# Context: Game Boy Video tab, integer LCD colour correction matrix. Room: ~28 characters.
option-gb-lcd-correction = Correção de cor LCD
    .help = Matriz inteira de cores correspondente às telas refletivas do Game Boy Color ou Game Boy Advance.
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-off = Desligada
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-cgb = Game Boy Color
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-agb = Game Boy Advance

# Context: Game Boy Video tab, integer LCD frame blending. Room: ~24 characters.
option-gb-lcd-blend = Mistura de quadros
    .help = Mistura inteira em ponto fixo entre quadros LCD para suavizar cintilação sem ponto flutuante no host.
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-off = Desligada
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-quarter = 25%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-half = 50%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-three-quarters = 75%

# Context: Game Boy Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gb = Apresentação LCD
    .help = Um shader desenhado sobre a tela, nunca sobre os menus. Precisa de OpenGL; sem ele, a imagem é desenhada simples. Paleta DMG, correção de cor e mistura de quadros ficam separadas nesta página.

## Atari 5200 BIOS settings.

# Context: Atari 5200 game settings, General tab: which BIOS starts the console; .help explains it under the row. Room: ~24 characters.
option-a5200-bios = BIOS de inicialização
    .help = O modo automático usa a BIOS original quando disponível. A BIOS aberta é para partidas casuais.
# Context: Choice of the Atari 5200 Boot BIOS option: use the stock BIOS when there is one, else the open one. Room: ~28 characters.
option-a5200-bios-auto = Automático
# Context: Choice of the Atari 5200 Boot BIOS option: the original Atari BIOS. Room: ~28 characters.
option-a5200-bios-stock = BIOS original
# Context: Choice of the Atari 5200 Boot BIOS option: the built-in open-source replacement. Room: ~28 characters.
option-a5200-bios-open = BIOS aberta

## Atari Lynx settings.

# Context: Atari Lynx General tab, hardware model choice. Room: ~24 characters.
option-lynx-model = Modelo de hardware
    .help = Automático usa Lynx II, a menos que o cartucho declare Lynx I.
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-auto = Automático (Lynx II)
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx1 = Atari Lynx I
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx2 = Atari Lynx II

# Context: Atari Lynx General tab, toggle for BLL .o direct DRAM load (HACK-0029). Room: ~32 characters.
option-lynx-bll-direct-load = Carga direta BLL (HACK-0029)
    .help = Carrega executáveis BS93 .o diretamente na DRAM sem ROM de inicialização oficial. Recusado em modo de integridade.

# Context: Atari Lynx Video tab, display rotation override. Room: ~24 characters.
option-lynx-rotation = Rotação da tela
    .help = Automático segue a orientação do cabeçalho ou do catálogo do cartucho.
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-auto = Automático
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-none = Paisagem
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-cw90 = Horário (90°)
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-ccw90 = Anti-horário (90°)

# Context: Atari Lynx Video tab, integer fixed-point LCD ghosting switch. Room: ~24 characters.
option-lynx-lcd-ghosting = Persistência LCD
    .help = Persistência de quadro em ponto fixo inteiro correspondente à tela LCD de matriz passiva.

# Context: Atari Lynx Video tab, colour DAC profile choice. Room: ~28 characters.
option-lynx-lcd-dac-profile = Perfil de paleta / DAC
    .help = Perfil de conversão de cores para a paleta Mikey de 12 bits.
# Context: Atari Lynx DAC profile choice. Room: ~32 characters.
option-lynx-lcd-dac-profile-linear = Linear de 4 para 8 bits (rev 1)

# Context: Atari Lynx Video tab, opt-in Follow the flip switch. Room: ~24 characters.
option-lynx-lcd-follow-flip = Seguir inversão
    .help = Gira a imagem e o direcional automaticamente quando o jogo alterna o modo canhoto.

# Context: Atari Lynx Video tab, Lynx II LCD backlight switch. Room: ~24 characters.
option-lynx-lcd-backlight = Luz de fundo do Lynx II
    .help = Alterna a luz de fundo LCD do Lynx II. Sem efeito no Lynx I.

# Context: Atari Lynx Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-lynx = Apresentação LCD
    .help = Uma predefinição desenhada sobre a tela, nunca sobre os menus. Requer OpenGL; sem ele a imagem é desenhada simples. Rotação, persistência e Seguir inversão são opções separadas nesta página.

## NES / Famicom settings (#690).

# Context: NES / Famicom General tab, TV timing region selection. Room: ~24 characters.
option-nes-region = Região
    .help = Relógio do console e padrão de TV (NTSC, PAL ou Dendy).
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-auto = Automático (do cartucho)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-ntsc = NTSC (60,1 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-pal = PAL (50,0 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-dendy = Dendy (50,0 Hz)

# Context: NES / Famicom General tab, physical console profile choice. Room: ~24 characters.
option-nes-console = Modelo de console
    .help = Fiação física do console, portas de controle e comportamento de reinício.
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-auto = Automático (do cartucho)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-001 = NES-001 (Frontal)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-101 = NES-101 (Superior)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-famicom = Famicom (HVC-001)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-av-famicom = AV Famicom (HVC-101)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-pal-nes = PAL NES
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-dendy = Dendy

# Context: NES / Famicom General tab, cold-boot RAM fill policy. Room: ~24 characters.
option-nes-power-on-ram = RAM ao ligar
    .help = Padrão determinístico de preenchimento da WRAM na inicialização a frio.
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-zero = Tudo zero ($00)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-all-ff = Tudo um ($FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-alternating = Alternado 4 bytes ($00/$FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-seeded = Semente determinística

# Context: NES / Famicom General tab, run-ahead depth. Room: ~24 characters.
option-nes-run-ahead = Run-ahead
    .help = Prevê campos à frente para reduzir a latência de entrada (suspenso em modo de integridade).
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-0 = Desligado
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-1 = 1 campo
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-2 = 2 campos

# Context: NES / Famicom Video tab, colour palette selection. Room: ~24 characters.
option-nes-palette = Paleta
    .help = Paleta sintetizada integrada ou arquivo .pal importado.
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-auto = Automático (do padrão de TV)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-custom = Personalizada (arquivo .pal)

# Context: NES / Famicom Video tab, overscan crop setting. Room: ~24 characters.
option-nes-overscan-crop = Corte de overscan
    .help = Recorta bordas ocultas de overscan (padrão de 8 linhas em cima e embaixo).
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-ntsc-8 = 8 linhas topo e base (256x224)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-off = Imagem ativa completa (256x240)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-all-8 = 8 px em todos os lados (240x224)

# Context: NES / Famicom Video tab, NTSC composite filter switch. Room: ~24 characters.
option-nes-ntsc-filter = Filtro composto NTSC
    .help = Demodulação inteira de sinal composto com dot crawl e sangramento de cor.
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-off = Desligado
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-composite = Composto

# Context: NES / Famicom Video tab, pixel aspect ratio choice. Room: ~24 characters.
option-nes-aspect = Proporção de pixel
    .help = Proporção de exibição dos pixels (8:7 NTSC, Rec. 601 PAL ou quadrado).
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-native = Nativa (8:7 NTSC / Rec. 601 PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-pal-11-8 = 11:8 (predefinição PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-square = 1:1 (Pixels quadrados)

# Context: NES / Famicom Hardware mods tab, non-stock expansion audio mod. Room: ~28 characters.
option-nes-expansion-audio-mod = Mod de áudio de expansão NES-001
    .help = Roteia o áudio de expansão do cartucho em um NES-001 modificado (recusado em integridade).
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-off = Fiação original do console
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-nes001-mod = Mod de áudio NES-001 EXP6
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-adapter-passthrough = Passagem de áudio do adaptador

# Context: NES / Famicom Controls tab, controller port 1 device. Room: ~24 characters.
option-nes-port1 = Porta de controle 1
    .help = Periférico conectado à porta de controle 1 (Zapper, Vaus, Power Pad, Four Score ou Mouse SNES).
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-pad = Controle NES / Famicom
# Context: NES / Famicom port 1 choice. Room: ~16 characters.
option-nes-port1-zapper = Zapper
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-four-score = Four Score (4J)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-vaus = Arkanoid Vaus
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-b = Power Pad (Lado B)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-a = Power Pad (Lado A)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-snes-mouse = Mouse SNES

# Context: NES / Famicom Controls tab, controller port 2 / DA-15 device. Room: ~24 characters.
option-nes-port2 = Porta de controle 2
    .help = Periférico conectado à porta de controle 2 (ou porta de expansão Famicom DA-15).
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-pad = Controle NES / Famicom
# Context: NES / Famicom port 2 choice. Room: ~16 characters.
option-nes-port2-zapper = Zapper
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-four-score = Four Score (4J)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-hori-4p = Adaptador Hori 4 jogadores
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-vaus = Arkanoid Vaus
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-b = Power Pad (Lado B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-a = Power Pad (Lado A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-b = Family Trainer (Lado B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-a = Family Trainer (Lado A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-snes-mouse = Mouse SNES

## PC Engine / TurboGrafx-16 settings.

# Context: PC Engine General tab, console model and region choice. Room: ~24 characters.
option-pce-model = Console
    .help = A região é fixada no console, então uma nova escolha reinicia o jogo. Automático segue o cartão.
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-auto = Automático
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-japan = PC Engine (Japão)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-us = TurboGrafx-16 (EUA)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-sgx = SuperGrafx

# Context: PC Engine General tab, which CD drive hardware the console has. Room: ~24 characters.
option-pce-cd-unit = Unidade de CD
    .help = O hardware da unidade de CD do console. Uma nova escolha reinicia o jogo.
# Context: PC Engine CD drive choice. Room: ~28 characters.
option-pce-cd-unit-auto = Automático
# Context: PC Engine CD drive choice; hardware names. Room: ~28 characters.
option-pce-cd-unit-interface = CD-ROM² / TurboGrafx-CD
# Context: PC Engine CD drive choice; hardware name. Room: ~28 characters.
option-pce-cd-unit-super = Super CD-ROM²
# Context: PC Engine CD drive choice; console names. Room: ~28 characters.
option-pce-cd-unit-duo = Duo / TurboDuo
# Context: PC Engine CD drive choice; a handheld console and its adapter. Room: ~28 characters.
option-pce-cd-unit-lt = PC Engine LT com PI-AD18
# Context: PC Engine General tab, which card boots the CD. Room: ~24 characters.
option-pce-system-card = System Card de CD
    .help = O cartão que inicia o disco. Adicione o arquivo dele em BIOS. Uma nova escolha reinicia o jogo.
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-auto = Automático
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
option-pce-encoding = Ordem do arquivo
    .help = Como o arquivo do jogo foi copiado do cartão. Mude se o jogo mostrar só uma tela preta ou lixo gráfico.
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-auto = Automática
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-cpu = Padrão
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-reversed = Invertida

# Context: PC Engine General tab, the backup memory add-on for HuCard games. Room: ~30 characters.
option-pce-tennokoe2 = Unidade de save Tennokoe 2
    .help = Conecta o acessório que guarda os saves dos jogos em HuCard. Uma nova escolha reinicia o jogo.
# Context: PC Engine General tab, the external save memory on the controller port. Room: ~30 characters.
option-pce-memory-base = Memory Base 128
    .help = Conecta entre o console e o controle a memória extra que alguns jogos usam. Uma nova escolha reinicia o jogo.

# Context: PC Engine Video tab, how much of the picture to show. Room: ~24 characters.
option-pce-viewport = Área de exibição
    .help = Mostra o recorte padrão ou o quadro inteiro do PC Engine.
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-active = Recorte padrão
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-full = Quadro inteiro

# Context: PC Engine General tab, run-ahead depth. Room: ~24 characters.
option-pce-run-ahead = Run-ahead
    .help = Prevê o vídeo futuro mantendo a linha do tempo atual de controles e áudio.
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-off = Desligado
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-1 = 1 campo
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-2 = 2 campos

# Context: PC Engine Video tab, switch for the blur of the handheld PC Engine GT screen. Room: ~24 characters.
option-pce-lcd = Tela LCD do GT
    .help = Mistura cada imagem com a anterior, como na tela do PC Engine GT e do TurboExpress.
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-off = Desligada
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-on = Ligada

## Atari 7800.

# Context: Atari 7800 General tab, the television standard of the console. Room: ~24 characters.
option-a7800-region = Padrão de TV
    .help = Auto usa o padrão que o jogo registra, e NTSC quando ele não registra nenhum. Cada padrão precisa da sua própria BIOS.
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-auto = Auto
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-ntsc = NTSC
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-pal = PAL

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-1 = Porta esquerda
    .help = O que está conectado nesta porta.
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-auto = Conforme o jogo
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-proline = Controle ProLine
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-joystick = Joystick Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-paddles = Paddles Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-lightgun = Pistola de luz XG-1
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-driving = Controle de direção
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-keypad = Teclado Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-trackball = Trak-Ball
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-st-mouse = Mouse do Atari ST
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-amiga-mouse = Mouse do Amiga
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-snes2atari = Adaptador SNES2Atari
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-none = Nada

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-2 = Porta direita
    .help = O que está conectado nesta porta. Um SaveKey ou AtariVox escolhido num jogo iniciado sem ele vale a partir do próximo início.
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-auto = Conforme o jogo
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-proline = Controle ProLine
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-joystick = Joystick Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-paddles = Paddles Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-lightgun = Pistola de luz XG-1
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-driving = Controle de direção
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-keypad = Teclado Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-trackball = Trak-Ball
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-st-mouse = Mouse do Atari ST
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-amiga-mouse = Mouse do Amiga
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-snes2atari = Adaptador SNES2Atari
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-atarivox = SaveKey / AtariVox
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-none = Nada

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-left = Dificuldade esquerda
    .help = A chave de dificuldade ao ligar. O console sai de fábrica em B (Amador).
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-b = B (Amador)
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-a = A (Pro)

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-right = Dificuldade direita
    .help = A chave de dificuldade ao ligar. O console sai de fábrica em B (Amador).
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-b = B (Amador)
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-a = A (Pro)

# Context: Atari 7800 General tab, speculative run-ahead depth. Room: ~24 characters.
option-a7800-run-ahead = Run-ahead
    .help = Mostra a imagem um ou dois campos à frente dos controles para esconder o atraso. Cada campo custa o mesmo tempo de processamento de novo.
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-0 = Desligado
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-1 = 1 campo
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-2 = 2 campos

# Context: Atari 7800 Video tab, how much of the picture to show. Room: ~24 characters.
option-a7800-crop = Imagem visível
    .help = Quanto da imagem é mostrado.
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-stock = Televisão
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-safe = Área segura da TV
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-full = Quadro inteiro

# Context: Atari 7800 Cartridge section, the sound chip on the cartridge. POKEY is a chip name. Room: ~24 characters.
option-a7800-sound = Chip de som
    .help = Qual chip POKEY o cartucho tem. Conforme o jogo segue o cabeçalho ou o banco de dados de cartuchos.
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-auto = Conforme o jogo
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-none = Nenhum
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0440 = POKEY em $0440
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0450 = POKEY em $0450
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-dual = Dois POKEYs
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0800 = POKEY em $0800
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-4000 = POKEY em $4000

# Context: Atari 7800 General tab, the expansion under the game cartridge. Room: ~24 characters.
option-a7800-hsc = Expansão de cartucho
    .help = Escolha a expansão conectada sob o cartucho do jogo. Conforme o jogo usa o cabeçalho ou a base de dados de cartuchos.
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-auto = Conforme o jogo
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-on = Cartucho High Score
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-off = Desligado
# Context: Choice of the Atari 7800 cartridge expansion option. XM is a product name. Room: ~28 characters.
option-a7800-hsc-xm = XM

# Context: Atari 7800 Video tab, the color table. Room: ~24 characters.
option-a7800-palette = Paleta
    .help = Tabela de cores usada para mostrar os códigos de cor do console.
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-auto = Padrão do console
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-ntsc = NTSC
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-pal = PAL
# Context: Atari 7800 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a7800-artifact = Cores de artefato
    .help = Adiciona as cores extras que alguns jogos aproveitavam nas TVs antigas. Só em consoles NTSC.
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-off = Desligadas
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-normal = Ligadas
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a7800-artifact-reversed = Ligadas, cores trocadas

## PC Engine controller port (#568).

# Context: PC Engine settings, controller port device. Room: ~30 characters.
option-pce-port = Porta do controle
    .help = O que está ligado no console. Uma nova escolha reinicia o jogo.
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-pad = Pad de 2 botões
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-turbo-pad = Pad turbo
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue3 = Avenue Pad 3
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue6 = Avenue Pad 6
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-multitap = TurboTap
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-mouse = Mouse
# Context: PC Engine settings, TurboTap socket 1 device. Room: ~30 characters.
option-pce-tap1 = Entrada 1 do TurboTap
    .help = O que está ligado nesta entrada do TurboTap. Uma nova escolha reinicia o jogo.
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-pad = Controle
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-mouse = Mouse
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-empty = Vazia
# Context: PC Engine settings, TurboTap socket 2 device. Room: ~30 characters.
option-pce-tap2 = Entrada 2 do TurboTap
    .help = O que está ligado nesta entrada do TurboTap. Uma nova escolha reinicia o jogo.
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-pad = Controle
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-mouse = Mouse
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-empty = Vazia
# Context: PC Engine settings, TurboTap socket 3 device. Room: ~30 characters.
option-pce-tap3 = Entrada 3 do TurboTap
    .help = O que está ligado nesta entrada do TurboTap. Uma nova escolha reinicia o jogo.
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-pad = Controle
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-mouse = Mouse
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-empty = Vazia
# Context: PC Engine settings, TurboTap socket 4 device. Room: ~30 characters.
option-pce-tap4 = Entrada 4 do TurboTap
    .help = O que está ligado nesta entrada do TurboTap. Uma nova escolha reinicia o jogo.
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-pad = Controle
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-mouse = Mouse
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-empty = Vazia
# Context: PC Engine settings, TurboTap socket 5 device. Room: ~30 characters.
option-pce-tap5 = Entrada 5 do TurboTap
    .help = O que está ligado nesta entrada do TurboTap. Uma nova escolha reinicia o jogo.
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-pad = Controle
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-mouse = Mouse
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-empty = Vazia
# Context: PC Engine settings, turbo switch of button I. Room: ~30 characters.
option-pce-turbo-i = Turbo I
    .help = A chave turbo do botão I, em todos os controles que a têm.
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-off = Desligado
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-fast = Rápido
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-slow = Lento
# Context: PC Engine settings, turbo switch of button II. Room: ~30 characters.
option-pce-turbo-ii = Turbo II
    .help = A chave turbo do botão II, em todos os controles que a têm.
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-off = Desligado
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-fast = Rápido
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-slow = Lento
# Context: PC Engine settings, Avenue Pad 3 wiring. Room: ~30 characters.
option-pce-avenue3-switch = Botão III do Avenue Pad 3
    .help = Qual botão o III aciona.
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-select = Select
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-run = Run
# Context: PC Engine settings, Avenue Pad 6 mode switch. Room: ~30 characters.
option-pce-avenue6-mode = Modo do Avenue Pad 6
    .help = Seis botões para os jogos que os leem, dois para os que não leem.
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-six = 6 botões
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-two = 2 botões

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Atari 5200 General tab: how many controller ports the console has. Room: ~24 characters.
option-a5200-model = Console
    .help = Quantas portas de controle o console tem.
# Context: Console choice. Room: ~32 characters.
option-a5200-model-four = Quatro portas de controle
# Context: Console choice. Room: ~32 characters.
option-a5200-model-two = Duas portas de controle
# Context: Atari 5200 Controls tab: what is plugged into port 1. Room: ~28 characters.
option-a5200-port1 = Controle da porta 1
    .help = O que está ligado nesta porta do console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-wico = Controle analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-masterplay = Masterplay com joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-none = Nada
# Context: Atari 5200 Controls tab: what is plugged into port 2. Room: ~28 characters.
option-a5200-port2 = Controle da porta 2
    .help = O que está ligado nesta porta do console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-wico = Controle analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-masterplay = Masterplay com joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-none = Nada
# Context: Atari 5200 Controls tab: what is plugged into port 3. Room: ~28 characters.
option-a5200-port3 = Controle da porta 3
    .help = O que está ligado nesta porta do console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-wico = Controle analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-masterplay = Masterplay com joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-none = Nada
# Context: Atari 5200 Controls tab: what is plugged into port 4. Room: ~28 characters.
option-a5200-port4 = Controle da porta 4
    .help = O que está ligado nesta porta do console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-wico = Controle analógico Wico
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-masterplay = Masterplay com joystick digital
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-none = Nada
# Context: Atari 5200 Video tab: which colors the picture uses. Room: ~24 characters.
option-a5200-palette = Paleta
    .help = Qual conjunto de cores a imagem usa.
# Context: Palette choice: colors measured from a real console. Room: ~24 characters.
option-a5200-palette-measured = Como no console real
# Context: Palette choice: the standard comparison colors. Room: ~24 characters.
option-a5200-palette-reference = Padrão
# Context: Atari 5200 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a5200-artifact = Cores de artefato
    .help = Adiciona as cores extras que alguns jogos aproveitavam nas TVs antigas.
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-off = Desligadas
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-normal = Ligadas
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a5200-artifact-reversed = Ligadas, cores trocadas
# Context: Atari 5200 Video tab: the shape of the picture. Room: ~24 characters.
option-a5200-aspect = Proporção da imagem
    .help = O formato da imagem.
# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a5200-aspect-television = TV
# Context: Aspect choice. Room: ~24 characters.
option-a5200-aspect-square = Pixels quadrados

## Game Boy Advance settings.

# Context: Game Boy Advance General tab, which BIOS to run. Room: ~24 characters.
option-gba-bios = BIOS
    .help = Automático usa o seu dump de BIOS quando há um em Configurações → BIOS e, caso contrário, a BIOS aberta embutida.
# Context: Game Boy Advance BIOS choice. Room: ~24 characters.
option-gba-bios-auto = Automático
# Context: Game Boy Advance BIOS choice: the dump of the original BIOS. Room: ~24 characters.
option-gba-bios-stock = BIOS original
# Context: Game Boy Advance BIOS choice: the built-in replacement. Room: ~24 characters.
option-gba-bios-open = BIOS aberta
# Context: Game Boy Advance General tab, how a game starts. Room: ~24 characters.
option-gba-boot = Inicialização
    .help = Abertura mostra a inicialização da BIOS antes do jogo. Direto começa no cartucho.
# Context: Game Boy Advance boot path choice: play the startup animation. Room: ~24 characters.
option-gba-boot-intro = Abertura
# Context: Game Boy Advance boot path choice: skip to the cartridge. Room: ~24 characters.
option-gba-boot-direct = Direto
# Context: Game Boy Advance General tab, the kind of save memory on the cartridge. Room: ~24 characters.
option-gba-save-type = Tipo de save
    .help = Mude apenas quando um jogo não mantiver o save. O jogo precisa reiniciar para usar a escolha.
# Context: Game Boy Advance save type choice: use the detected type. Room: ~28 characters.
option-gba-save-type-auto = Automático (detectado)
# Context: Game Boy Advance save type choice: no save memory. Room: ~28 characters.
option-gba-save-type-none = Sem save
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
option-gba-clock = Relógio do cartucho
    .help = Ligue para um jogo com relógio em tempo real que o Automático não reconhece.
# Context: Game Boy Advance cartridge clock choice. Room: ~24 characters.
option-gba-clock-auto = Automático
# Context: Game Boy Advance cartridge clock choice: the cartridge has a clock. Room: ~24 characters.
option-gba-clock-on = Presente
# Context: Game Boy Advance cartridge clock choice: the cartridge has no clock. Room: ~24 characters.
option-gba-clock-off = Ausente
# Context: General tab of a system with a clock, the time its clock starts from. Room: ~24 characters.
option-clock-start = Hora inicial do relógio
    .help = Hora do computador adianta o relógio salvo pelo tempo que passou. Fixa começa sempre na mesma data e não grava nada.
# Context: Clock start choice: the computer's time. Room: ~28 characters.
option-clock-start-host = Hora do computador
# Context: Clock start choice: a fixed date; $date is that date, such as 2000-01-01. Room: ~28 characters.
option-clock-start-fixed = Fixa ({ $date })
# Context: Game Boy Advance General tab, emulator log ports for homebrew developers. Room: ~24 characters.
option-gba-log-ports = Log de debug homebrew
    .help = Adiciona as portas de log do mGBA e do no$gba, que o console não tem; as mensagens aparecem no console do depurador. O jogo precisa reiniciar para usar.
# Context: Game Boy Advance homebrew debug log choice: not present. Room: ~24 characters.
option-gba-log-ports-off = Desligado
# Context: Game Boy Advance homebrew debug log choice: present. Room: ~24 characters.
option-gba-log-ports-on = Ligado
# Context: Game Boy Advance Video tab, which handheld screen the picture imitates. Room: ~24 characters.
option-gba-screen = Modelo de tela
    .help = A tela que a imagem imita. Por enquanto todos os modelos mostram cores sem filtro: ainda não há perfis medidos.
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
option-gba-blend = Mistura de quadros
    .help = Mistura cada quadro com o anterior, como fazia o LCD lento. Jogos que piscam de propósito precisam disso.
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-off = Desligada
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-quarter = 25%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-half = 50%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-three-quarters = 75%
# Context: Game Boy Advance Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gba = Apresentação LCD
    .help = Um shader desenhado sobre a tela, nunca sobre os menus. Precisa de OpenGL; sem ele, a imagem é desenhada simples. Modelo de tela e mistura de quadros ficam separados nesta página.

## Atari Jaguar and Jaguar CD rows (issue #718).

# Context: Jaguar settings, the TV standard the console is built for. Room: ~24 characters.
option-jag-region = Padrão de vídeo
    .help = O padrão de TV do console.
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-ntsc = NTSC (60 Hz)
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-pal = PAL (50 Hz)
# Context: Jaguar settings, which console boot ROM starts the game. Room: ~24 characters.
option-jag-boot-rom = ROM de boot
    .help = Automática usa o arquivo escolhido em Configurações → BIOS; sem ele, Series K e depois Model M. A ROM de boot aberta do TopEmu não precisa de arquivo, pula a verificação de inicialização original e só inicia cartuchos. Em cartuchos, Automática a usa quando nenhuma ROM de boot é encontrada e o modo Hardcore está desligado, e para um arquivo sem cabeçalho de boot quando nenhum Stubulator é encontrado. Alguns jogos podem não funcionar com ela. Estados salvos e filmes só carregam com a ROM de boot com que foram criados.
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
option-jag-boot-rom-topemu = ROM de boot aberta do TopEmu
# Context: Jaguar settings, which Jaguar CD unit BIOS is used. Room: ~24 characters.
option-jag-cd-unit = BIOS do CD
    .help = As boot ROMs Stubulator precisam do BIOS de desenvolvimento.
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-retail = Varejo
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-developer = Desenvolvimento
# Context: Jaguar settings, the flash chip of the Memory Track save cartridge. Room: ~24 characters.
option-jag-memory-track-chip = Memory Track
    .help = É instalado quando a imagem do cartucho é escolhida em Configurações → BIOS.
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-atmel = Flash Atmel
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-amd = Flash AMD
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-off = Não instalado
# Context: Jaguar settings, what is plugged into controller port 1. Room: ~24 characters.
option-jag-port-1 = Porta de controle 1
    .help = O controle conectado a esta porta.
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-none = Nada conectado
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-pad = Controle do Jaguar
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary = Controle giratório
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary-id = Controle giratório (detectável)
# Context: Jaguar settings, what is plugged into controller port 2. Room: ~24 characters.
option-jag-port-2 = Porta de controle 2
    .help = O controle conectado a esta porta.
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-none = Nada conectado
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-pad = Controle do Jaguar
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary = Controle giratório
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary-id = Controle giratório (detectável)
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-st = Mouse de Atari ST
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga = Mouse de Amiga
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga-st = Mouse de Amiga no adaptador ST
# Context: Heading of the Jaguar hardware options in the settings.
option-category-jag-machine = Console Jaguar
# Context: Jaguar machine option with its help text: how fast the CD unit reads data.
option-jag-cd-speed = Velocidade de dados do CD
    .help = Uma velocidade fixa exige um firmware de CD verificado e vale só para dados. O áudio do CD continua em 44,1 kHz.
# Context: Value of CD data speed: the game chooses the speed.
option-jag-cd-speed-native = Controlada pelo jogo
# Context: Value of CD data speed: always single speed.
option-jag-cd-speed-1x = Fixa 1×
# Context: Value of CD data speed: always double speed.
option-jag-cd-speed-2x = Fixa 2×
# Context: Jaguar machine option with its help text: overclocks the whole console.
option-jag-clock-scale = Clock do console
    .help = Ajusta juntos os clocks da CPU, do barramento, do vídeo e do áudio interno.
# Context: Value of Console clock: the original speed.
option-jag-clock-scale-1-1 = Original (1/1)
# Context: Value of Console clock: 25 percent faster, as a fraction.
option-jag-clock-scale-5-4 = 5/4
# Context: Jaguar machine option with its help text: a speed-up while the console waits. 68000 is a processor.
option-jag-idle-loop-skip = Salto de loop ocioso
    .help = Pula as leituras do barramento num desvio do 68000 para si mesmo na ROM do console. Pode alterar a disputa pelo barramento.
# Context: Jaguar option with its help text: shows the picture earlier to reduce input delay.
option-jag-run-ahead = Run-ahead
    .help = Mostra um campo previsto; o áudio e os saves continuam no campo retido.
# Context: Value of Run-ahead: disabled.
option-jag-run-ahead-0 = Desligado
# Context: Value of Run-ahead: one field, a 60th or 50th of a second.
option-jag-run-ahead-1 = 1 campo
# Context: Value of Run-ahead: two fields.
option-jag-run-ahead-2 = 2 campos

# Context: System settings, profile selector. Room: ~28 characters.
execution-profile = Perfil de execução
# Context: Reference model. Room: ~12 characters.
execution-exact = Preciso
# Context: Qualified lighter profile. Room: ~12 characters.
execution-play = Equilibrado
# Context: Lightest profile. Room: ~12 characters.
execution-fast = Mais rápido
# Context: System settings, below the profile selector.
execution-help = Preciso usa o modelo de referência. Perfis mais leves podem reduzir o uso da CPU. As alterações valem na próxima inicialização.
# Context: Slowdown banner, potential saving before listing the timing differences.
execution-fast-saving = Pode reduzir o uso da CPU.
# Context: Slowdown banner, potential saving of Balanced. That profile has no timing differences to list.
execution-play-saving = Pode reduzir o uso da CPU.
# Context: Settings and slowdown banner, approximate timing on a 32X cartridge. Keep TAS/FRC.
execution-fast-note-s32x = No 32X, o perfil Mais rápido usa escalonamento cooperativo e aproxima a arbitragem de TAS/FRC e a temporização do preenchimento automático.
# Context: Settings and slowdown banner, approximate timing on 32X CD. Keep TAS/FRC.
execution-fast-note-x32cd = No 32X CD, o perfil Mais rápido usa escalonamento cooperativo e aproxima a arbitragem de TAS/FRC e a temporização do preenchimento automático.
# Context: Settings and slowdown banner, approximate 3DO device and CEL rendering timing.
execution-fast-note-tdo = No 3DO, o perfil Mais rápido executa os dispositivos em turnos de 64 ciclos e usa a média dos slots de espera de CEL. A imagem pode adiantar ou atrasar um campo.
# Context: Settings and slowdown banner, approximate Jaguar and Jaguar CD bus and blitter timing.
execution-fast-note-jag = No Jaguar e no Jaguar CD, o perfil Mais rápido aproxima a disputa pelo barramento em turnos de 64 ciclos e executa o blitter na mesma rotina, o que pode alterar o momento da conclusão.
# Context: 32X cartridge or 32X CD launch refused because Strict video needs the reference model.
execution-strict-video-requires-exact = No 32X e no 32X CD, Vídeo estrito exige o perfil Preciso. Desative Vídeo estrito para usar o perfil Mais rápido.
# Context: Debugger refusal when the current profile cannot expose precise timing.
execution-debugger-requires-exact = O depurador exige o perfil Preciso. Selecione Preciso nas configurações do jogo e abra o jogo novamente.
# Context: Integrity claim refused because the current session does not run the reference model.
execution-claim-requires-exact = As validações de integridade exigem que o jogo esteja em execução com o perfil Preciso.
# Context: Disabled selector or stale request during a locked session.
execution-locked = Antes de mudar de perfil, saia do modo Hardcore, pare a gravação ou reprodução e encerre a partida em rede.
# Context: Warning before a cold restart. Only durable in-game saves survive.
execution-restart-help = Só os dados salvos no jogo serão mantidos. O progresso não salvo e o histórico de retrocesso serão perdidos.
# Context: Button that flushes save media before a cold restart.
execution-restart = Salvar bateria e reiniciar agora
# Context: Button that stores a game preference without restarting.
execution-next = Aplicar ao iniciar de novo
# Context: System-wide checkbox. $system is the console name.
execution-mute = Não sugerir perfis mais leves para { $system }
# Context: Explicit launch refusal. $profile is the requested profile.
execution-unavailable = O perfil “{ $profile }” não está disponível para este hardware nesta versão. Escolha Preciso ou use uma versão compatível.
# Context: Config warning. $profile is the localized profile name or an unknown stored value and $key is the setting key.
execution-fallback = O perfil “{ $profile }” salvo para { $key } não está disponível. A preferência foi mantida. Será usado o perfil Preciso.
# Context: Banner during play after sustained slowdown or audio underruns.
execution-slowdown = O jogo não consegue manter a velocidade normal.
# Context: Button proposing the next lighter profile. $profile is its localized name.
execution-switch = Mudar para { $profile }
# Context: Dismiss suggestions until the game closes.
execution-not-now = Agora não
# Context: Disable suggestions for this system across games.
execution-do-not-ask = Não perguntar de novo
# Context: Return from the restart choices to the suggestion.
execution-back = Voltar
# Context: The running session refused a live switch.
execution-switch-failed = Não foi possível mudar de perfil. Confira a sessão atual nas configurações.
