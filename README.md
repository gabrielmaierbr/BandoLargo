# BandoLargo

Voz e tela entre amigos, direto entre os computadores. Sem conta, sem cadastro e sem servidor no meio da conversa.

> **Em desenvolvimento.** As versões 0.x mudam rápido e podem não conversar entre si. A 1.0.0 sai quando tudo estiver estável.

## O que já faz

- Chamada de voz de até 15 pessoas, com convite para colar
- Compartilhamento de janela, monitor ou região, até 4K e 60 quadros por segundo, com o áudio só do programa escolhido e o tamanho ajustado à conexão
- Janela flutuante, por cima do jogo, com a tela de alguém ou quem está falando
- Salas com nome, favoritas e um código para reconhecer cada pessoa
- A sala continua quando quem a criou sai ou cai, e qualquer um que esteve nela a reabre com o mesmo convite
- Webcam, com prévia antes de aparecer para os outros
- Chat de grupo e privado, que não passa por servidor nem é gravado
- Envio de arquivos com pausa e retomada, que cede a vez à voz
- Cancelamento de eco e redução de ruído, feitos no próprio computador
- Ganho automático no microfone e volume de até 250% para cada pessoa
- Apertar para falar e atalhos que funcionam com o jogo na frente
- Uso completo pelo teclado
- Português, inglês e espanhol, em tema escuro, claro e de alto contraste
- Atualização automática, com cada versão assinada

## Usar

Baixe o `.zip` nos [lançamentos](https://github.com/gabrielmaierbr/BandoLargo/releases/latest), extraia a pasta `BandoLargo` onde quiser e abra o `BandoLargo.exe`. Não precisa instalar. As preferências ficam na pasta `Data`, ao lado do programa.

Precisa de Windows 10 ou 11 de 64 bits. O Windows pode avisar que não conhece o programa, porque ele ainda não tem certificado da Microsoft.

## Como as pessoas se encontram

Um [ponto de encontro](meeting-point) apresenta quem tem o convite a quem criou a sala. Ele recebe os pedidos lacrados e não vê senha, voz nem tela. Há um já configurado, e você pode [publicar o seu](meeting-point/README.md) e trocá-lo em Preferências, Conexão. O que cada parte enxerga está em [PRIVACY.md](PRIVACY.md).

## Compilar

Com [Rust](https://rustup.rs) e as ferramentas de C++ do Visual Studio, com CMake:

```powershell
cargo run --release -p bandolargo
cargo test --workspace
```

| Pasta | Conteúdo |
|---|---|
| `apps/desktop` | O programa |
| `crates` | Rede, áudio, vídeo, atualização e o resto, em módulos separados |
| `meeting-point` | Servidor do ponto de encontro |
| `prototypes` | Experimentos que serviram para decidir como fazer |
| `tools` | Testes do ponto de encontro, licenças e lançamento |

## Licença

[GPL-3.0](LICENSE). Quem distribuir uma versão modificada precisa oferecer o código dela com a mesma licença. Os componentes de terceiros estão em [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

---

**English:** peer-to-peer voice and screen sharing for friends, with no account. Work in progress for Windows; the interface is available in Portuguese, English and Spanish.
