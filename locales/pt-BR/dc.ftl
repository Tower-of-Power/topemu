# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = ROM de boot do Dreamcast
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = Este disco precisa da ROM de boot do console, que não foi encontrada: { $slot }, { $size } bytes, com um destes digests SHA-1: { $sha1 }. Adicione em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = O arquivo escolhido para { $slot } não pode ser usado. Ele precisa ter { $size } bytes e um destes digests SHA-1: { $sha1 }. Escolha o arquivo correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = O Dreamcast inicia com um disco. Abra uma imagem de disco.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = Um disco deste conjunto pertence a outro sistema.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Região do console
    .help = A opção automática usa a região do disco quando disponível. Caso contrário, usa a América do Norte. As alterações valem a partir da próxima vez que o jogo iniciar.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automático
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japão
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = América do Norte
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europa
# Context: Dreamcast TV standard in the console profile. Room: ~28 characters.
option-dc-broadcast = Padrão de TV
    .help = O modo automático segue a região do console. Cada padrão tem configurações de console separadas. VGA usa 60 Hz. Reinicie o jogo para aplicar as alterações.
# Context: Use the retail TV standard of the selected region. Room: ~28 characters.
option-dc-broadcast-auto = Automático
# Context: PAL television standard. Room: ~28 characters.
option-dc-broadcast-pal = 50 Hz (PAL)
# Context: NTSC television standard. Room: ~28 characters.
option-dc-broadcast-ntsc = 60 Hz (NTSC)
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Cabo de vídeo
    .help = O cabo de vídeo ligado ao console. VGA seleciona varredura progressiva 480p; alguns títulos exigem composto ou RGB. Passa a valer na próxima vez que o jogo iniciar.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Composto
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Dreamcast Video tab: selects the PowerVR2 3D renderer backend. Room: ~28 characters.
option-dc-renderer = Renderizador 3D
    .help = Escolhe o renderizador 3D do PowerVR2. A GPU é usada em Equilibrado e desenha em 1× a mesma imagem que Software. Preciso sempre usa Software.
# Context: Dreamcast renderer choice: exact software reference renderer (top-pvr2). Room: ~28 characters.
option-dc-renderer-software = Software
# Context: Dreamcast renderer choice: host GPU renderer in Balanced profile. Room: ~28 characters.
option-dc-renderer-gpu = GPU
# Context: Dreamcast Video tab: Play-only internal rendering resolution multiplier (1× to 8×). Room: ~28 characters.
option-dc-internal-resolution = Resolução interna
    .help = Desenha o 3D com mais pixels que o console. Vale só para o renderizador GPU em Equilibrado. Valores maiores exigem uma GPU mais rápida. Suspensa no modo de integridade.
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
dc-render-fallback-exact = Preciso força a renderização por software em 1×.
# Context: Dreamcast board status fallback note when GPU rendering or internal resolution >1× is requested outside Balanced profile. Room: ~72 characters.
dc-render-fallback-play-only = GPU e escalas acima de 1× exigem Equilibrado; usando software 1×.
# Context: Dreamcast board status fallback note when >1× scale is configured with the software reference renderer. Room: ~72 characters.
dc-render-fallback-software-native = O renderizador por software opera em 1× nativa.
# Context: Dreamcast board status fallback note when no host GPU 3D backend is available. Room: ~72 characters.
dc-render-fallback-gpu-unavailable = Renderizador GPU indisponível; usando software.
# Context: Dreamcast board status fallback note when the host GPU lacks required PowerVR2 features. Room: ~72 characters.
dc-render-fallback-gpu-features = A GPU não tem recursos necessários do PowerVR2; usando software.
# Context: Dreamcast board status fallback note when the requested internal resolution exceeds GPU limits. Room: ~72 characters.
dc-render-fallback-gpu-limits = A escala excede os limites da GPU; usando software.
# Context: Dreamcast board status note when the GPU renderer draws at a lower internal resolution than requested. Room: ~72 characters.
dc-render-fallback-gpu-scale = O renderizador GPU não aceita esta resolução; usando uma menor.
# Context: Dreamcast board status line. $device is the name of the graphics device that draws, such as Apple M4. Room: ~72 characters.
dc-renderer-device = GPU: { $device }
# Context: Notice and Dreamcast board status line when the GPU renderer cannot start or stops during a game. $reason is a technical text in English. Room: ~120 characters.
dc-renderer-stopped = O renderizador GPU parou ({ $reason }). Desenhando por software.
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Flash do console
# Context: Dreamcast settings category for four controller ports and eight VMU sockets. Room: ~32 characters.
option-category-dc-ports = Controles e unidades de memória
# Context: Connect the standard Dreamcast controller to port A at launch. Room: ~28 characters.
option-dc-port-a = Controle A
    .help = Conecta um controle na próxima inicialização. As unidades de memória dele só ficam disponíveis enquanto ele estiver conectado.
# Context: Enable the shared VMU in controller socket A1 at launch. Room: ~30 characters.
option-dc-vmu-a1 = Unidade de memória em A1
    .help = Todos os jogos compartilham uma unidade de memória neste encaixe. Para carregar um estado, use a mesma configuração de encaixes usada ao salvar. Reinicie o jogo para aplicar as alterações.
# Context: Enable the shared VMU in controller socket A2 at launch. Room: ~30 characters.
option-dc-vmu-a2 = Unidade de memória em A2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port B at launch. Room: ~28 characters.
option-dc-port-b = Controle B
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket B1 at launch. Room: ~30 characters.
option-dc-vmu-b1 = Unidade de memória em B1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket B2 at launch. Room: ~30 characters.
option-dc-vmu-b2 = Unidade de memória em B2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port C at launch. Room: ~28 characters.
option-dc-port-c = Controle C
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket C1 at launch. Room: ~30 characters.
option-dc-vmu-c1 = Unidade de memória em C1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket C2 at launch. Room: ~30 characters.
option-dc-vmu-c2 = Unidade de memória em C2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port D at launch. Room: ~28 characters.
option-dc-port-d = Controle D
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket D1 at launch. Room: ~30 characters.
option-dc-vmu-d1 = Unidade de memória em D1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket D2 at launch. Room: ~30 characters.
option-dc-vmu-d2 = Unidade de memória em D2
    .help = { option-dc-vmu-a1.help }
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-1 = Entrada de memória A1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-2 = Entrada de memória A2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-3 = Entrada de memória B1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-4 = Entrada de memória B2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-5 = Entrada de memória C1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-6 = Entrada de memória C2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-7 = Entrada de memória D1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-8 = Entrada de memória D2
