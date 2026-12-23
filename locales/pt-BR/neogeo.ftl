# SPDX-License-Identifier: MPL-2.0
### Neo Geo family.

# Context: Neo Geo Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-neo-fault-start = Iniciar detectores
# Context: Neo Geo Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-neo-fault-stop = Parar detectores
# Context: Neo Geo Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-neo-fault-clear = Limpar resultados
# Context: Neo Geo Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-neo-fault-hint = Depois de iniciar os detectores, execute ou avance passo a passo para encontrar falhas de hardware.
# Context: Neo Geo Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-neo-fault-coverage = Cada regra mantém um resultado e conta as repetições. Parar os detectores descarta os resultados.
# Context: Neo Geo Guest faults panel: how many times the detectors lost sight of the game, for example after loading a state. Room: one line.
debug-neo-fault-gaps = Lacunas na observação: { $count }
# Context: Neo Geo Guest faults panel: empty state while the detectors run. Room: one line.
debug-neo-fault-empty = Nada encontrado até agora.
# Context: Neo Geo Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-neo-fault-copy = Copiar prompt
# Context: Neo Geo Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-neo-fault-pc = Instrução do 68000 { $pc }
# Context: Neo Geo Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-neo-fault-count = Ocorrências: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-neo-fault-prompt = Me ajude a encontrar a causa deste resultado no Neo Geo e sugira uma mudança, se for preciso.
# Context: Neo Geo Guest faults panel, title: the game used the video memory ports too quickly. Room: ~48 characters.
debug-neo-fault-vram-spacing = Acessos à VRAM próximos demais
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): all three values are CPU cycle counts; $bound is the minimum SNK documents. Register and chip names stay as written. Room: a paragraph.
debug-neo-fault-vram-spacing-text = O 68000 usou de novo as portas de memória de vídeo do LSPC depois de { $measured } ciclos de CPU. A SNK documenta um mínimo de { $bound }. Menor intervalo visto: { $worst }. O hardware real pode perder o acesso.
# Context: Neo Geo Guest faults panel, title: the reset timer that the game must keep restarting nearly ran out. Room: ~48 characters.
debug-neo-fault-watchdog = Watchdog perto de reiniciar o console
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): both values are percentages of the timer period. Room: a paragraph.
debug-neo-fault-watchdog-text = O jogo deixou o watchdog correr por { $percent }% do período. Maior espera vista: { $worst }%. Escreva em $300001 com mais frequência, ou o console reinicia.
# Context: Neo Geo Guest faults panel, title: too many sprites on one line of the picture. Room: ~48 characters.
debug-neo-fault-sprites = Sprites demais em uma linha
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $worst is the highest number of sprites, $line the picture line, $bound the hardware limit. Room: a paragraph.
debug-neo-fault-sprites-text = Até { $worst } sprites cobriram a linha { $line } da imagem. O hardware desenha os primeiros { $bound } e descarta o resto.
# Context: Neo Geo Guest faults panel, title: a sound command may not have been noticed. Room: ~48 characters.
debug-neo-fault-command = Comando de som enviado com a NMI desativada
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $value is the command byte in hex. NMI is the name of a CPU signal. Room: a paragraph.
debug-neo-fault-command-text = O 68000 enviou o comando de som { $value } enquanto a NMI do Z80 estava desativada, então o comando não interrompeu o programa de som. Verifique antes se o programa de som está pronto.
# Context: Neo Geo Guest faults panel, title: a write to a video chip register had no effect. LSPC is the chip name. Room: ~48 characters.
debug-neo-fault-low-byte = Escrita de byte em meio registrador do LSPC
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is the hex address of the ignored write. Room: a paragraph.
debug-neo-fault-low-byte-text = O 68000 escreveu um byte em { $address }, a metade baixa de um registrador do LSPC. O chip ignora essa escrita. Escreva o registrador inteiro como palavra de 16 bits.
# Context: Neo Geo Guest faults panel, title: the game changed or read colours while the picture was drawn. Room: ~48 characters.
debug-neo-fault-palette = Paleta usada durante o desenho da imagem
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address, $line the picture line. Room: a paragraph.
debug-neo-fault-palette-text = O 68000 acessou a RAM de paleta em { $address } na linha { $line } da imagem. No console, a cor pode piscar na tela por um instante. Atualize a paleta durante o apagamento vertical.
# Context: Neo Geo Guest faults panel, title: the game read an address where no hardware answers. Room: ~48 characters.
debug-neo-fault-open = Leitura de endereço sem resposta
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address. Room: a paragraph.
debug-neo-fault-open-text = O 68000 leu { $address }, que nenhum dispositivo responde. Cada emulador retorna um valor diferente, e o que um console retorna não está confirmado. Confira o ponteiro ou guarde na RAM uma cópia dos registradores somente de escrita.
