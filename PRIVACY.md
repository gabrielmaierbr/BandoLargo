# Política de privacidade

Vale desde 23 de dezembro de 2026, para a versão 0.10.0 ou mais nova do Nekoyobu, que se chamava BandoLargo até a 0.20.0. Foi escrita seguindo a Lei Geral de Proteção de Dados (LGPD, Lei 13.709/2018).

**Em poucas palavras:** não há conta, propaganda nem coleta de uso. A chamada vai direto entre os computadores, cifrada. O que fica salvo fica no seu computador e no de quem conversou com você, por 6 meses.

## Quem é o responsável

O autor do projeto, [@gabrielmaierbr](https://github.com/gabrielmaierbr), pessoa física, sem fins comerciais. O contato é a [página do projeto](https://github.com/gabrielmaierbr/Nekoyobu/issues). Ela é pública: não escreva dados pessoais nela. Se precisar tratar de algo reservado, diga só isso, e combinamos outro meio.

## O que passa pelos servidores do projeto

Dois servidores, um principal e um de reserva, apresentam quem tem o convite a quem abriu a sala, e os amigos uns aos outros. Eles não recebem voz, tela, câmera, mensagens nem arquivos.

| | |
|---|---|
| **O que veem** | O IP de quem se conecta, um número de sala que não revela o convite, os horários e o tamanho das mensagens de entrada. Com a lista de amigos ligada, também um número fixo, calculado do seu ID, enquanto o programa está aberto. O mesmo vale para o código de um servidor que você hospeda ou visita |
| **O que não veem** | A senha do convite, apelidos, IDs, quem é amigo de quem e o conteúdo dos pedidos, que chegam cifrados |
| **Para quê** | Ligar as pessoas que pediram para entrar na mesma sala, ou que são amigas, e barrar excesso de conexões |
| **Base legal** | Execução do serviço pedido por você (LGPD, art. 7º, V) e segurança (art. 7º, IX) |
| **O que fica salvo neles** | Só uma marca de quem abriu a sala ou atende pelo ID, sem nome nem IP, apagada cerca de dez minutos depois. **Um pedido de amizade** para quem está com o programa fechado espera ali, cifrado, até a pessoa abrir o programa, até quem pediu desistir ou por um mês. Não há registro de visitas |

Os servidores também **carimbam a hora** do registro das conversas. O seu computador manda só um resumo (SHA-256), que não revela o conteúdo, e recebe a hora assinada. Nada disso fica salvo neles.

Com a lista de amigos ligada, o programa aberto também deixa uma ligação no servidor principal, só para **contar quantas pessoas estão online**. Ela não leva nome, ID nem nada que diga de quem é, e só o último total fica salvo. Quem desliga a lista de amigos não é contado e não vê o número.

## Outros serviços

- **Cloudflare:** hospeda os dois servidores e responde ao seu computador qual é o seu IP público, para a ligação direta funcionar.
- **GitHub:** o programa procura versões novas ao abrir e a cada seis horas. Dá para desligar em Preferências, Atualizações.
- **Sites dos links que você manda:** o seu computador abre a página para montar a prévia, como se você a visitasse. Quem recebe não se conecta ao site. Dá para desligar em Preferências, Conexão.

Todos veem o seu IP, e podem tratá-lo fora do Brasil, conforme as políticas deles.

## Quem está na sua chamada

Voz, tela, câmera, mensagens e arquivos vão direto entre os computadores, cifrados. Para isso, **as pessoas da sala recebem o IP umas das outras**, além do nome, da foto, do banner, do efeito em volta da foto e do ID. Quando quem cria a sala tem um servidor de grupo na internet, ela passa por ele, já cifrada, e só recebe o seu IP quem é seu amigo ou quem você conferiu, se a pessoa também fez o mesmo com você. Entre apenas em salas de gente em quem você confia. Nas salas que você abre, quem você não conhece espera a sua resposta antes de entrar. Dá para desligar em Preferências, Privacidade.

No computador de cada participante ficam salvos, por **6 meses**:

- as mensagens do chat, quem as escreveu e a hora;
- quem entrou e saiu, com apelido, código do computador, IP e porta;
- o nome, o tamanho e o resumo (SHA-256) dos arquivos enviados, nunca o conteúdo.

Mensagens particulares ficam só nos dois computadores da conversa. **Para quê:** para quem sofrer uma ameaça ou um crime ter como provar (LGPD, art. 7º, VI). O autor do projeto não tem acesso. O que cada pessoa faz com a cópia dela é responsabilidade dela.

Cada mensagem leva uma assinatura feita com a chave do seu computador. Ela permite conferir depois que a mensagem saiu dali e não foi alterada.

## Servidores de grupo

Um grupo pode ter um servidor próprio, que guarda o chat, os arquivos, a foto, o banner e o efeito de cada membro, e as imagens do servidor e dos canais. **Quem o hospeda não é o autor do programa**, e é quem responde pelos dados que estão lá.

- Quem hospeda pode ler os canais e os arquivos, e vê o seu IP, o seu ID, o seu nome e quando você está com o programa aberto.
- Nos canais de voz, quem hospeda e os membros veem quem está em cada um. Em um servidor na internet, como uma VPS, voz, tela e câmera passam por ele, já cifradas, para um membro não ver o IP do outro, e nada disso fica salvo nele. **Duas pessoas que são amigas, ou que se conferiram uma à outra,** se ligam direto, e uma pode ver o IP da outra, como na lista de amigos. Os dois lados precisam ter escolhido.
- **Em um servidor na casa de alguém**, voz, tela e câmera vão direto entre os computadores de quem está no canal, e **os membros podem ver o IP uns dos outros**. O mesmo vale se quem hospeda desligar o repasse. Um programa anterior à versão 0.21.0 continua passando pelo servidor.
- A conversa escrita de cada canal de voz fica salva no servidor, como a dos outros canais. A administração pode silenciar alguém, e o servidor lembra disso até ser desfeito.
- O que você escreve leva a sua assinatura, e o programa de quem lê a confere: quem hospeda não consegue trocar as suas palavras.
- Ao editar uma mensagem, as versões anteriores continuam no servidor, e quem vê o canal pode lê-las. Apagar a mensagem apaga todas.
- A prévia de um link é feita pelo seu computador, que abre a página, e fica salva no servidor com a mensagem. Quem lê não se conecta ao site. Dá para desligar nas Preferências.
- Ao sair, você escolhe entre deixar o que escreveu ou apagar tudo daquele servidor. Cópias de segurança de quem hospeda podem continuar existindo.
- O servidor anota por 180 dias o que a administração faz e quem entra ou sai dele: nome, ID, ação e hora. Só a administração lê. O texto de uma mensagem apagada não fica.
- Se você ligar a verificação em duas etapas, o servidor guarda o segredo que gera os códigos e um resumo que reconhece os seus computadores.
- Uma sala que passa pelo servidor de quem a criou não deixa nele mensagens, nomes nem IDs: só a senha dela e a data em que foi aberta, por até 90 dias. Quem hospeda vê o IP de quem está na sala.
- O autor do programa não tem acesso a esses servidores.
- **Um servidor pode ficar no computador de um membro**, dentro do próprio programa. Os outros entram por um código, e a ligação vai direto entre os dois computadores. Quem hospeda e quem entra veem o IP um do outro. Quem ainda não foi aceito não recebe o IP de quem hospeda.
- **Se você hospeda**, tudo fica na pasta que você escolher. Sem escolha, é uma com o nome do servidor, dentro de `Servers`, na sua pasta de usuário. Ela continua lá se você parar. Os arquivos e as mensagens não são cifrados no disco. Para apagar, pare de hospedar e apague a pasta.

## Amigos

Cada pessoa tem um **ID permanente**, que sai da chave do computador dela. Com a lista de amigos ligada:

- **Os seus amigos** veem o seu status (online, ausente ou ocupado), o jogo aberto e há quanto tempo você joga. O status **Ausente** entra sozinho depois de 10 minutos sem ninguém mexer no computador. Dá para não mostrar o jogo em Preferências, Transmissão.
- **A frase do perfil**, se você escrever uma, aparece para os amigos, para quem está em uma sala com você e para os membros dos seus servidores.
- **Invisível:** você aparece como offline para os amigos e nos servidores, e continua recebendo mensagens. O programa dos seus amigos sabe que você está ligado, e só não mostra. Quem hospeda um servidor em que você está também pode saber.
- **Os seus amigos** veem quando você está com o programa aberto, e os computadores de vocês ficam ligados direto. Por isso, **eles podem ver o seu IP mesmo fora de uma sala**.
- **Um amigo** pode chamar você para conversar. Se você estiver com outro programa na frente, o aviso aparece por cima dele. A chamada vai direto ao seu computador, e quem chama sabe se você recusou.
- **Quem só tem o seu ID** pode mandar um pedido, e consegue descobrir se o programa está aberto. Não vê o seu IP nem o seu nome.
- As mensagens vão direto entre os dois computadores e ficam no registro dos dois, por 6 meses. O programa as mostra de novo ao abrir: quem usar o seu computador com ele aberto pode lê-las.

Dá para remover um amigo a qualquer hora, e desligar a lista em Preferências, Privacidade. Desligada, ninguém encontra você pelo ID.

## O que fica no seu computador

Tudo fica na sua pasta de usuário: `%APPDATA%\Nekoyobu` no Windows, `~/.local/share/Nekoyobu` no Linux, e `~/Library/Application Support/Nekoyobu` no Mac. Quem já usava o programa antes da 0.21.0 continua na pasta de sempre, `BandoLargo`, no mesmo lugar. Até a versão 0.12.3 ficava em `Data`, ao lado do programa, e ele leva de lá na primeira vez. Com um arquivo `portatil.txt` ao lado do programa, continua ali.

- **Perfis:** cada um tem os próprios dados. Com um PIN, a identidade, as conversas e os servidores dele também ficam cifrados com o PIN.
- **Jogo aberto:** o programa olha quais janelas estão abertas para mostrar o nome e o ícone do jogo a você e aos seus amigos, com o tempo de jogo. Vai direto ao computador deles, e não é salvo. Dá para desligar os dois nas Preferências.
- **O que toca no Spotify:** o programa pergunta ao sistema (no Mac, o próprio Spotify avisa) o que o Spotify deste computador está tocando (título, artista, álbum, capa e em que ponto está) para mostrar a você e aos seus amigos. Só o Spotify, e só enquanto toca: outros programas não são olhados, e nada é pedido à internet nem à sua conta. Vai direto ao computador dos amigos, e não é salvo. Dá para desligar nas Preferências.
- **Preferências:** nome, status, frase do perfil, foto, banner, efeito, idioma, tema, aparelhos de som, qualidade e o tamanho da janela.
- **Salas:** nome, apelidos, códigos de quem já esteve nela e data. O convite e a senha ficam cifrados.
- **Amigos:** ID, chaves públicas e último nome. As mensagens que ainda esperam por alguém ficam cifradas, e saem daqui quando chegam.
- **Servidores de grupo:** endereço, nome, chave pública e a última mensagem lida de cada canal. Dos que você criou, também a configuração, cifrada.
- **Pessoas com quem você falou:** último apelido, data, volume, código e se está bloqueada.
- **Registro das conversas:** cifrado, em `Record`, apagado sozinho depois de 6 meses.
- **Registro das conexões:** cada passo ao entrar em uma chamada, em `conexao.log`, para descobrir por que uma ligação falhou. Tem só a primeira metade dos endereços, e nenhum nome, convite ou mensagem. Não é enviado a ninguém.
- **Registro de falha:** se o programa cair, o motivo e os últimos comandos usados, em `falha.txt`. Sai sem mensagens, nomes, convites nem IP, e só vai a alguém se você o mandar.
- **A chave deste computador:** cifrada. Quem conversa com você recebe só a parte pública, e com ela reconhece você da próxima vez.

No Windows, quem cifra é o próprio sistema, e só a sua conta abre. No Linux e no Mac, é uma chave em `~/.config/Nekoyobu/key`, ou `~/.config/BandoLargo/key` para quem já usava, que só a sua conta lê.

Voz, telas e câmeras não são gravadas. Um arquivo só é recebido se você aceitar. A exceção são as imagens de até 10 MB que amigos e pessoas já conhecidas mandam no chat. Elas chegam sozinhas para aparecer na conversa, em uma pasta temporária apagada quando você sai da sala.

## Seus direitos

A LGPD (art. 18) garante que você possa confirmar, ver, corrigir, levar e apagar os seus dados. Como eles ficam com você, dá para fazer isso sem pedir a ninguém:

- **Ver e copiar:** Preferências, Privacidade, Abrir pasta.
- **Levar para outro computador:** Preferências, Meu perfil, Exportar perfil. O arquivo é cifrado e leva o ID, o nome, a foto, o banner, o efeito, os amigos, os bloqueios e as salas. Quem tiver o arquivo e o código pode se passar por você.
- **Usar em mais de um computador:** Preferências, Meu perfil, Vincular computador. O arquivo é cifrado e leva o mesmo que o de exportar. O nome de cada computador fica só nos seus. Seus amigos e os servidores recebem uma chave de cada um, que não diz o nome nem o modelo, para recusar o que você desvincular. Desvincular não apaga o que já está salvo no outro computador.
- **Corrigir:** nome, foto, banner e efeito em Preferências, Meu perfil.
- **Apagar o registro:** feche o programa e apague a pasta `Record`, que fica com os outros dados. Não há botão para apagar tudo, para ninguém perder uma prova sem querer.
- **Apagar a conversa com um amigo:** botão direito no amigo, Apagar conversa. Ela sai da tela e do registro deste computador, e deixa de servir de prova.
- **Apagar tudo:** feche o programa e apague a pasta `Nekoyobu` ou `BandoLargo` indicada acima.

Não é possível apagar, daqui, a cópia que está no computador de outra pessoa: ela some sozinha em 6 meses. Para pedidos sobre os servidores do projeto, use o contato acima. A resposta vem em até 15 dias. Você também pode reclamar à Autoridade Nacional de Proteção de Dados (ANPD).

## Crianças e adolescentes

O programa não é feito para crianças. Menores de 18 anos só podem usar com autorização e acompanhamento de um responsável.

## Segurança

A chamada é cifrada entre os computadores, os convites passam lacrados pelos servidores, e as atualizações são assinadas. Se houver um incidente que possa causar dano, o autor avisa na página do projeto e comunica a ANPD.

## Mudanças

A história deste texto fica no [repositório](https://github.com/gabrielmaierbr/Nekoyobu/commits/main/PRIVACY.md). Mudanças importantes aparecem no programa antes de você continuar usando.
