# Política de privacidade

Vale desde 23 de dezembro de 2026, para o BandoLargo 0.9.0 ou mais novo. Foi escrita seguindo a Lei Geral de Proteção de Dados (LGPD, Lei 13.709/2018).

**Em poucas palavras:** não há conta, propaganda nem coleta de uso. A chamada vai direto entre os computadores, cifrada. O que fica guardado fica no seu computador e no de quem estava na sala, por 30 dias.

## Quem é o responsável

O autor do projeto, [@gabrielmaierbr](https://github.com/gabrielmaierbr), pessoa física, sem fins comerciais. O contato é a [página do projeto](https://github.com/gabrielmaierbr/BandoLargo/issues). Ela é pública: não escreva dados pessoais nela. Se precisar tratar de algo reservado, diga só isso, e combinamos outro meio.

## O que passa pelos servidores do projeto

Dois servidores, um principal e um de reserva, apresentam quem tem o convite a quem abriu a sala. Eles não recebem voz, tela, câmera, mensagens nem arquivos.

| | |
|---|---|
| **O que veem** | O IP de quem se conecta, um número de sala que não revela o convite, os horários e o tamanho das mensagens de entrada |
| **O que não veem** | A senha do convite, apelidos e o conteúdo dos pedidos, que chegam cifrados |
| **Para quê** | Ligar as pessoas que pediram para entrar na mesma sala, e barrar excesso de conexões |
| **Base legal** | Execução do serviço pedido por você (LGPD, art. 7º, V) e segurança (art. 7º, IX) |
| **O que guardam** | Só uma marca de quem abriu a sala, sem nome nem IP, apagada cerca de dez minutos depois que ela fecha. Não há registro de visitas |

## Outros serviços

- **Cloudflare:** hospeda os dois servidores e responde ao seu computador qual é o seu IP público, para a ligação direta funcionar.
- **GitHub:** o programa procura versões novas ao abrir e a cada seis horas. Dá para desligar em Preferências, Atualizações.
- **Sites dos links que você manda:** o seu computador abre a página para montar a prévia, como se você a visitasse. Quem recebe não se conecta ao site. Dá para desligar em Preferências, Conexão.

Todos veem o seu IP, e podem tratá-lo fora do Brasil, conforme as políticas deles.

## Quem está na sua chamada

Voz, tela, câmera, mensagens e arquivos vão direto entre os computadores, cifrados. Para isso, **as pessoas da sala recebem o IP umas das outras**. Entre apenas em salas de gente em quem você confia.

Cada participante guarda no próprio computador, por **30 dias**:

- as mensagens do chat, quem as escreveu e a hora;
- quem entrou e saiu, com apelido, código do computador, IP e porta;
- o nome, o tamanho e o resumo (SHA-256) dos arquivos enviados, nunca o conteúdo.

Mensagens particulares ficam só nos dois computadores da conversa. **Para quê:** para quem sofrer uma ameaça ou um crime ter como provar (LGPD, art. 7º, VI). O autor do projeto não tem acesso. O que cada pessoa faz com a cópia dela é responsabilidade dela.

Cada mensagem leva uma assinatura feita com a chave do seu computador. Ela permite conferir depois que a mensagem saiu dali e não foi alterada.

## O que fica no seu computador

Tudo fica na pasta `Data`, ao lado do programa:

- **Preferências:** apelido, foto, idioma, tema, aparelhos de som e qualidade.
- **Salas:** nome, apelidos e data. O convite e a senha ficam cifrados.
- **Pessoas com quem você falou:** último apelido, data, volume, código e se está bloqueada.
- **Registro das conversas:** cifrado, em `Record`, apagado sozinho depois de 30 dias.
- **A chave deste computador:** cifrada. Quem conversa com você recebe só a parte pública, e com ela reconhece você da próxima vez.

No Windows, quem cifra é o próprio sistema, e só a sua conta abre. No Linux, é uma chave em `~/.config/BandoLargo/key`, que só a sua conta lê. Se a pasta do programa não aceitar escrita, os dados ficam em `~/.local/share/BandoLargo`.

Voz, telas e câmeras não são gravadas. Um arquivo só é recebido se você aceitar. A exceção são as imagens de até 10 MB do chat, que chegam sozinhas para aparecer na conversa, em uma pasta temporária apagada quando você sai da sala.

## Seus direitos

A LGPD (art. 18) garante que você possa confirmar, ver, corrigir, levar e apagar os seus dados. Como eles ficam com você, dá para fazer isso sem pedir a ninguém:

- **Ver e copiar:** Preferências, Privacidade, Abrir pasta.
- **Corrigir:** apelido e foto em Preferências, Aparência e idioma.
- **Apagar o registro:** Preferências, Privacidade, Apagar registro.
- **Apagar tudo:** feche o programa e apague a pasta `Data`.

Não é possível apagar, daqui, a cópia que está no computador de outra pessoa: ela some sozinha em 30 dias. Para pedidos sobre os servidores do projeto, use o contato acima. A resposta vem em até 15 dias. Você também pode reclamar à Autoridade Nacional de Proteção de Dados (ANPD).

## Crianças e adolescentes

O programa não é feito para crianças. Menores de 18 anos só podem usar com autorização e acompanhamento de um responsável.

## Segurança

A chamada é cifrada entre os computadores, os convites passam lacrados pelos servidores, e as atualizações são assinadas. Se houver um incidente que possa causar dano, o autor avisa na página do projeto e comunica a ANPD.

## Mudanças

A história deste texto fica no [repositório](https://github.com/gabrielmaierbr/BandoLargo/commits/main/PRIVACY.md). Mudanças importantes aparecem no programa antes de você continuar usando.
