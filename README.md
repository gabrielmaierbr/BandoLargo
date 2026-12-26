# Nekoyobu

Até a 0.20.0 ele se chamava BandoLargo. É o mesmo programa: quem já usava continua com a conta, os amigos e as conversas.

Voz e tela entre amigos, direto entre os computadores. Sem conta, sem cadastro e sem servidor no meio da conversa.

> **Em desenvolvimento.** As versões 0.x mudam rápido e podem não conversar entre si. A 1.0.0 sai quando tudo estiver estável.

## O que já faz

- Chamada de voz de até 15 pessoas, com convite para colar
- Compartilhamento de janela, monitor ou região, até 4K e 90 quadros por segundo, com o áudio só do programa escolhido e o tamanho ajustado à conexão
- Janela flutuante, por cima do jogo, com a tela de alguém ou quem está falando
- Salas com nome, fixadas na tela inicial, foto de perfil e um código para reconhecer cada pessoa
- A sala continua quando quem a criou sai ou cai, e reabre outro dia com o mesmo convite. Quem a cria decide se os participantes também podem abri-la
- A tela do computador não apaga enquanto você assiste ou compartilha
- Webcam, com prévia antes de aparecer para os outros
- Telas e câmeras em mosaico: arraste para trocar de lugar, puxe o canto para mudar o tamanho e use o botão direito para as opções
- Chat de grupo e privado, com imagens, vídeos e prévia dos links na conversa, até dez por mensagem, que não passa por servidor
- Servidor de grupo opcional, no seu próprio PC com um clique, em Docker, no Windows ou no Linux, com canais de texto e de voz, cargos, convites, canais fechados, histórico, busca, imagens, vídeos e arquivos
- [Bots](BOTS.md) de música, avisos e moderação nos servidores de grupo
- Os últimos 30 segundos da tela a que você assiste, em vídeo e com o som, com aviso a quem está na chamada
- Lista de amigos pelo ID, que mostra quem está online, com conversa particular e chamada com toque
- Vários perfis no mesmo computador, cada um com PIN se quiser
- Nos servidores de grupo em uma VPS, só amigos se ligam direto: os outros não veem o seu IP. Com verificação em duas etapas e registro da administração
- Perfil com nome, foto, também animada, e um efeito em volta dela: alguns prontos, ou o que você criar
- Registro das conversas só no computador de quem participou, por 6 meses, com botões para denunciar e bloquear
- Envio de arquivos com pausa e retomada, que cede a vez à voz
- Cancelamento de eco e redução de ruído, feitos no próprio computador
- Ganho automático no microfone e no que você ouve, e volume de até 250% para cada pessoa
- Áudio total reduzido em 25, 50 ou 75%, com um aviso que os outros veem
- Apertar para falar e atalhos que funcionam com o jogo na frente
- Uso completo pelo teclado
- Português, inglês e espanhol, em tema escuro, claro e de alto contraste
- Atualização automática, com cada versão assinada

## Usar

Baixe o `.zip` do seu sistema nos [lançamentos](https://github.com/gabrielmaierbr/Nekoyobu/releases/latest) e extraia a pasta `Nekoyobu` onde quiser. Não precisa instalar. Ele se atualiza sozinho. A conta e as preferências ficam na sua pasta de usuário, então qualquer cópia do programa abre a mesma conta. Para tê-las ao lado do programa, como em um pen drive, crie ali um arquivo vazio chamado `portatil.txt`. Quem está no Windows, no Linux e no Mac conversam na mesma sala.

### Windows

Abra o `Nekoyobu.exe`. Precisa de Windows 10 ou 11 de 64 bits. O Windows pode avisar que não conhece o programa, porque ele ainda não tem certificado da Microsoft.

Quem prefere instalar usa o `Nekoyobu_Setup.exe`, da mesma página: só para você, sem pedir administrador, ou para todas as contas do computador. A conta é a mesma do programa portátil.

### Mac

Arraste o `Nekoyobu.app` para Aplicativos e abra. Serve aos Macs com chip da Apple e aos com Intel, com o macOS 13 ou mais novo. Ainda não há assinatura da Apple, e por isso na primeira vez o sistema o barra: em Ajustes do Sistema, Privacidade e Segurança, clique em **Abrir Mesmo Assim**.

Para compartilhar a tela ou o som, permita o Nekoyobu em Gravação da Tela, no mesmo lugar, e abra o programa de novo. No Mac, por enquanto, os vídeos do chat abrem no programa que você usa para vídeos, e o jogo aberto não é reconhecido.

### Linux

Abra o `Nekoyobu.AppImage`. Se nada acontecer, ele perdeu a permissão ao ser extraído: nas propriedades do arquivo, marque que ele pode ser executado, ou use `chmod +x Nekoyobu.AppImage`.

Precisa de um sistema de 64 bits de 2022 ou mais novo (Ubuntu 22.04, Fedora 36, Debian 12 ou equivalente), placa de vídeo com Vulkan e PipeWire. No Linux, por enquanto:

- quem mostra a lista de janelas e monitores é o próprio sistema;
- a placa de vídeo comprime a sua tela, se for da NVIDIA, da AMD ou da Intel, com o driver instalado. Se ela falhar, o processador assume, e dá para escolhê-lo em Preferências, Transmissão;
- o áudio compartilhado é o de um programa ou o do computador, sem a opção de só uma janela;
- no Wayland, os atalhos podem não funcionar enquanto a janela da frente for de um programa próprio do Wayland;
- os vídeos do chat abrem no programa que você usa para vídeos;
- a janela flutuante aparece para quem assiste à sua tela.

## Como as pessoas se encontram

Um [ponto de encontro](meeting-point), com outro de reserva, apresenta quem tem o convite a quem criou a sala, e os amigos uns aos outros. Ele recebe os pedidos lacrados e não vê senha, voz nem tela. Depois disso, a chamada vai direto entre os computadores. O programa não abre portas no roteador.

No Windows, clique em **Permitir** quando o firewall perguntar, ao entrar na primeira sala. Sem isso, a chamada pode não se formar em algumas redes. A situação aparece em Preferências, Conexão.

O que cada parte enxerga e salva está na [política de privacidade](PRIVACY.md). As regras de uso estão nos [termos](TERMS.md). Há uma página [para autoridades](AUTHORITIES.md).

## Compilar

No Windows, com [Rust](https://rustup.rs) e as ferramentas de C++ do Visual Studio, com CMake. No Linux, os pacotes necessários estão em [linux.yml](.github/workflows/linux.yml), e `tools/appimage.sh` monta o AppImage. No Mac, `tools/mac-app.sh` monta o `Nekoyobu.app`, como em [mac.yml](.github/workflows/mac.yml).

```powershell
cargo run --release -p nekoyobu
cargo test --workspace
```

| Pasta | Conteúdo |
|---|---|
| `apps/desktop` | O programa |
| `crates` | Rede, áudio, vídeo, atualização e o resto, em módulos separados |
| `apps/server` | Servidor de grupo, opcional, com chat e arquivos que ficam. Como hospedar: [LEIA-ME](apps/server/docker/LEIA-ME.txt) |
| `meeting-point` | Servidor do ponto de encontro |
| `tools` | O que o GitHub usa para montar e provar o AppImage |
| `vendor` | Duas bibliotecas com pequenas mudanças, explicadas lá |

## Licença

[GPL-3.0](LICENSE). Quem distribuir uma versão modificada precisa oferecer o código dela com a mesma licença, e usar [outro nome e outra marca](TRADEMARK.md). Os componentes de terceiros estão em [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

---

**English:** peer-to-peer voice and screen sharing for friends, with no account. Work in progress for Windows, Linux and Mac; the interface is available in Portuguese, English and Spanish.
