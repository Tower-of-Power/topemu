# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/tdo.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Disc dialog detail when the 3DO volume label is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-label-unread = Não foi possível ler o rótulo de volume 3DO deste disco.
# Context: Disc dialog detail when the 3DO root directory is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-directory-unread = Não foi possível ler a lista de arquivos 3DO deste disco.
# Context: Disc dialog detail when two copies of the 3DO volume label differ; a technical line follows. Room: a paragraph.
tdo-disc-labels-disagree = As cópias do rótulo de volume 3DO deste disco não coincidem.

# Context: 3DO Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-tdo-interlace = Apresentação entrelaçada
    .help = Weave junta dois campos em uma imagem mais nítida e mostra serrilhado em movimento. Bob e Campo único mostram cada campo separadamente.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-single = Campo único

# Context: 3DO General tab (advanced), the execution profile. Room: ~24 characters.
option-tdo-execution = Perfil de execução
    .help = O perfil Mais rápido usa menos tempo de processamento, mas uma imagem pode aparecer um campo antes ou depois. Preciso segue a temporização do hardware passo a passo, é bem mais lento e é necessário para o depurador e as validações de integridade. Cada perfil tem seus próprios slots de estado. A escolha vale ao abrir o jogo.
# Context: Execution profile choice, also shown in the board's status detail.
option-tdo-execution-exact = Preciso
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-tdo-execution-play = Mais rápido

# Context: The 3DO debugger needs the reference timing model.
tdo-debugger-requires-exact = O depurador do 3DO exige o perfil Preciso. Selecione Preciso nas configurações do jogo e abra o jogo novamente.
# Context: An integrity claim is unavailable with batched 3DO device timing.
tdo-claim-requires-exact = As validações de integridade do 3DO exigem o perfil Preciso porque o perfil atual processa os eventos dos dispositivos em lotes.

# Context: 3DO Video tab, higher-internal-resolution CEL edge rendering. Room: ~24 characters.
option-tdo-cel-resolution = Resolução interna CEL
    .help = Desenha as bordas CEL do MADAM em maior resolução interna. Apenas apresentação; desligada por padrão e bloqueada durante uma validação de integridade.
# Context: CEL internal resolution choice: disabled (native picture). Room: ~16 characters.
option-tdo-cel-resolution-off = Desligada
# Context: CEL internal resolution choice: 2x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-2x = 2×
# Context: CEL internal resolution choice: 4x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-4x = 4×
