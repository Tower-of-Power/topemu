# SPDX-License-Identifier: MPL-2.0
### Master System.

# Context: Master System General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-sms-tv = Padrão de vídeo
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-pal = PAL
# Context: Master System Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-sms-fault-start = Iniciar detectores
# Context: Master System Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-sms-fault-stop = Parar detectores
# Context: Master System Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-sms-fault-clear = Limpar resultados
# Context: Master System Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-sms-fault-hint = Depois de iniciar os detectores, execute ou avance passo a passo para encontrar falhas de hardware.
# Context: Master System Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-sms-fault-coverage = Cada regra mantém um resultado e conta as repetições. Parar os detectores descarta os resultados.
# Context: Master System Guest faults panel: empty state while the detectors run. Room: one line.
debug-sms-fault-empty = Nada encontrado até agora.
# Context: Master System Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-sms-fault-copy = Copiar prompt
# Context: Master System Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-sms-fault-pc = Instrução do Z80 { $pc }
# Context: Master System Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-sms-fault-count = Ocorrências: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. The panel also serves the Game Gear. Room: a paragraph.
debug-sms-fault-prompt = Me ajude a encontrar a causa deste resultado no Master System ou Game Gear e sugira uma mudança, se for preciso.
# Context: Master System Guest faults panel, title: the game sent data to the video chip too quickly. Room: ~48 characters.
debug-sms-fault-spacing = Dados enviados rápido demais ao VDP
# Context: Master System Guest faults panel, description (also in the copied prompt): $line is a picture line; the other values are CPU cycle counts, with $bound the minimum Sega documents. VDP is the video chip. Room: a paragraph.
debug-sms-fault-spacing-text = Na linha { $line } da imagem, o Z80 usou de novo a porta de dados do VDP depois de { $measured } ciclos. A Sega documenta um mínimo de { $bound } enquanto a imagem é desenhada. Menor intervalo visto: { $worst }. O hardware real pode perder os dados. Transfira no apagamento vertical ou deixe o laço mais lento.
# Context: Master System Guest faults panel, title: the game changed colours while the picture was drawn. Room: ~48 characters.
debug-sms-fault-palette = Paleta alterada dentro da imagem
# Context: Master System Guest faults panel, description (also in the copied prompt): $line and $column are the position in the picture. Room: a paragraph.
debug-sms-fault-palette-text = Na linha { $line } da imagem, perto do pixel { $column }, o Z80 escreveu na memória de cores. O manual do Game Gear da Sega diz que escrever na paleta enquanto a imagem é desenhada causa cintilação. A cor é armazenada. Escreva na paleta durante o apagamento vertical ou horizontal.
# Context: Master System Guest faults panel, title: the game read an I/O port that no device on this console answers. Room: ~48 characters.
debug-sms-fault-port = Leitura de uma porta sem resposta
# Context: Master System Guest faults panel, description (also in the copied prompt): $port is a hexadecimal port number such as $DE. $DC and $DD are port numbers, keep them. Room: a paragraph.
debug-sms-fault-port-text = O Z80 leu a porta de E/S { $port }, que nenhum dispositivo responde neste console. O valor depende do modelo do console, então o jogo pode se comportar de outra forma no hardware real. Leia os controles em $DC e $DD.

# Context: Input for the SG-1000 Graphic Board, shown after its name in the cartridge menu. Room: ~26 characters.
control-sg-tablet-pen = Caneta (mouse ou toque)
