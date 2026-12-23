# Privacidade

O BandoLargo não tem conta, propaganda nem coleta de uso. Este texto diz o que cada parte consegue ver.

## Quem está na sua chamada

Voz, tela, câmera, mensagens e arquivos vão direto entre os computadores, cifradas. Para isso, as pessoas da sala recebem o endereço de rede (IP) umas das outras. Entre apenas em salas de gente em quem você confia, ou use um retransmissor (TURN).

## Como um amigo é reconhecido

Na primeira vez, o programa cria uma chave só deste computador, com a parte secreta cifrada. Quem está na sua chamada recebe a parte pública, e com ela sabe, da próxima vez, que é você, mesmo com outro apelido. Ela não vai para nenhum servidor. Para deixar de ser reconhecido, apague `Data/Settings/identity.toml`: o programa cria outra.

## Ponto de encontro

Apresenta quem tem o convite a quem criou a sala. O que vem configurado roda na Cloudflare, por conta do autor do projeto.

- **Vê:** o IP de quem se conecta, um número de sala que não revela o convite, os horários e o tamanho das mensagens.
- **Não vê:** a senha do convite, apelidos, voz, tela nem o conteúdo dos pedidos.
- **Guarda:** só a marca de quem criou a sala, apagada cerca de dez minutos depois que ela fecha. Não há registro de visitas no servidor. A Cloudflare trata os dados de conexão conforme a política dela.

Dá para usar outro ou nenhum, em Preferências, Conexão.

## Servidor STUN

Conta ao programa qual é o seu IP público, em chamadas pela internet. O padrão é o da Cloudflare, e dá para trocar.

## Links no chat

Quando você manda um link, o seu computador abre a página para montar a prévia: esse site vê o seu IP, como se você a visitasse. O título e a imagem vão prontos aos outros, e quem recebe não se conecta ao site até abrir o link. Links para aparelhos da sua rede não são abertos. Dá para desligar em Preferências, Conexão.

## Atualizações

O programa procura versões novas no GitHub ao abrir e a cada seis horas. O GitHub vê o seu IP. Dá para desligar em Preferências, Atualizações.

## No seu computador

As preferências ficam na pasta `Data`, ao lado do programa: apelido, idioma, tema, aparelhos de som, qualidade e servidores. A senha do TURN fica cifrada. As salas em que você esteve ficam em “Minhas salas”, com o nome da sala, os apelidos e a data. O convite e a senha delas ficam cifrados, e “Esquecer” apaga tudo. As pessoas com quem você falou ficam em `people.toml`, com o último apelido, a data, o volume que você escolheu e o código de cada uma. Apagar esse arquivo esquece todas. Voz, tela, câmera e mensagens não são gravadas. Um arquivo só é recebido se você aceitar, e fica na pasta que você escolher. A exceção são as imagens de até 10 MB do chat, que chegam sozinhas para aparecer na conversa: ficam em uma pasta temporária e são apagadas quando você sai da sala. A última pasta usada fica nas preferências. A câmera só liga quando você clica, e a prévia só você vê.

No Windows, quem cifra é o próprio sistema, e só a sua conta consegue abrir. No Linux, é uma chave guardada em `~/.config/BandoLargo/key`, que só a sua conta lê: copiar a pasta `Data` para outro computador não leva as senhas junto. Se a pasta do programa não aceitar escrita, os dados ficam em `~/.local/share/BandoLargo`.
