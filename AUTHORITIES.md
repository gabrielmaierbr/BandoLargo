# Para autoridades

Informações para polícia, Ministério Público e Judiciário sobre o Nekoyobu, versão 0.10.0 ou mais nova. Até a 0.20.0 ele se chamava **BandoLargo**.

**As pastas:** onde este texto diz `Nekoyobu`, procure também `BandoLargo`, no mesmo lugar. Quem já usava o programa antes da 0.21.0 continua com a pasta antiga.

**Em resumo:** as conversas e os IPs de quem participou ficam salvos nos computadores dos próprios participantes, por 6 meses. O autor do projeto não os recebe e não tem como lê-los nem entregá-los.

## O que é o programa

Um programa gratuito e de código aberto para conversar por voz, tela, câmera e texto, feito por uma pessoa física, sem fins comerciais. Não há cadastro, conta, e-mail nem telefone. A comunicação vai direto entre os computadores, cifrada.

## O que o autor não tem

- Mensagens, imagens, arquivos, voz, telas ou câmeras.
- Lista de usuários, de salas ou de amigos.
- Nome, e-mail, telefone ou documento de quem usa.
- Histórico de acessos ou de IPs.

## O que passa pelos servidores do projeto

Dois servidores, hospedados na Cloudflare, apresentam os computadores uns aos outros na entrada de uma sala ou entre amigos. Eles veem o IP de quem se conecta enquanto a conexão existe, e **não o salvam**. Fica salva só uma marca técnica de quem abriu a sala, sem nome nem IP, apagada cerca de dez minutos depois que ela fecha. Um pedido de amizade a quem está com o programa fechado espera ali, cifrado, por até um mês. O autor não consegue abri-lo.

A Cloudflare pode ter registros técnicos próprios, aos quais o autor não tem acesso.

O funcionamento pode ser conferido no [código dos servidores](meeting-point/src/index.js).

## Onde estão as provas

No computador de **cada participante** da conversa, em `%APPDATA%\Nekoyobu\Data\Record` no Windows `~/.local/share/Nekoyobu/Record` no Linux e `~/Library/Application Support/Nekoyobu/Record` no Mac. Até a versão 0.12.3, e em cópias com um arquivo `portatil.txt` ao lado do programa, fica em `Data/Record`, junto dele. Se um deles apagar a própria cópia, a dos outros continua.

| | |
|---|---|
| **O que há** | Mensagens, autor, data e hora, quem entrou e saiu, IP e porta de cada um, e o nome, o tamanho e o SHA-256 dos arquivos enviados |
| **O que não há** | Voz, telas, câmeras e o conteúdo de imagens e arquivos |
| **Por quanto tempo** | 6 meses. O que passa disso é apagado quando o programa é aberto |
| **Como está salvo** | Cifrado. No Windows, só a conta do usuário naquele computador abre. No Linux, a chave está em `~/.config/Nekoyobu/key` |

Em `Data/Settings` ficam também a lista de amigos (`friends.toml`) e a das pessoas com quem o usuário já falou (`people.toml`).

### Cuidados ao preservar

- **Não abra o programa** no computador apreendido: ele apaga o que passou de 6 meses.
- Preserve a pasta de dados indicada acima e também a pasta do programa. No Windows, preserve também a conta do usuário, sem trocar a senha por fora dela. No Linux, também `~/.config/Nekoyobu`.
- Sem isso, o registro pode não ser mais aberto.

## O arquivo de denúncia

Qualquer participante pode gerar, pelo programa, um arquivo HTML com a conversa, os IPs, as portas, as horas e as assinaturas. Basta orientar a vítima: botão direito na mensagem ou na pessoa, **Denunciar**. Para uma conversa que já acabou, Preferências, Privacidade.

- **Assinatura:** cada mensagem leva uma assinatura Ed25519 do computador que a escreveu. O fim do arquivo traz a chave pública, a assinatura e o texto assinado, para a perícia conferir sem depender do programa.
- **O que ela prova:** que a mensagem saiu do computador com aquela chave e não foi alterada. Não prova quem o estava usando.
- **IP, porta e hora:** permitem pedir a identificação do assinante à operadora de internet. As horas são do relógio do computador que gerou o arquivo, com o fuso indicado.
- **Carimbo de horário:** nas versões 0.12.0 ou mais novas, os servidores assinam a hora em que o registro já existia, pelo relógio deles. O fim do arquivo traz as assinaturas e como conferir. Os servidores não guardam nada sobre isso.
- **Código do computador:** 12 letras calculadas da chave, como `ABCD-EFGH-JKLM`. É também o ID usado na lista de amigos.

## Servidores de grupo

Um grupo pode ter um servidor próprio, em uma máquina alugada ou no computador de um dos membros. **Quem o hospeda não é o autor do programa**, e só essa pessoa tem o que está guardado: mensagens, arquivos e a lista de membros. No computador de um membro, fica na pasta que essa pessoa escolheu. Em geral, uma com o nome do servidor, em `%APPDATA%\Nekoyobu\Data\Servers` no Windows `~/.local/share/Nekoyobu/Servers` no Linux e `~/Library/Application Support/Nekoyobu/Servers` no Mac, com os arquivos `servidor.db` e `codigo.txt`.

## Pedidos ao autor

O autor pode explicar o funcionamento do programa, apontar os trechos do código e ajudar a interpretar um registro ou uma denúncia. Ordens judiciais são cumpridas dentro do que for tecnicamente possível.

Contato: a [página do projeto](https://github.com/gabrielmaierbr/Nekoyobu/issues). **Ela é pública.** Não escreva nela nomes, números de processo nem detalhes de uma investigação: peça só um contato reservado, e o autor responde por outro meio.

Para emergências com risco à vida, o autor não tem dados que ajudem a localizar alguém. Procure a operadora de internet, com o IP do arquivo de denúncia.

---

Veja também os [termos de uso](TERMS.md) e a [política de privacidade](PRIVACY.md).
