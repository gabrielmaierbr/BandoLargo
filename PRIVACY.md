# Privacidade

O BandoLargo não tem conta, propaganda nem coleta de uso. Este texto diz o que cada parte consegue ver.

## Quem está na sua chamada

Voz, tela, câmera, mensagens e arquivos vão direto entre os computadores, cifradas. Para isso, as pessoas da sala recebem o endereço de rede (IP) umas das outras. Entre apenas em salas de gente em quem você confia, ou use um retransmissor (TURN).

## Ponto de encontro

Apresenta quem tem o convite a quem criou a sala. O que vem configurado roda na Cloudflare, por conta do autor do projeto.

- **Vê:** o IP de quem se conecta, um número de sala que não revela o convite, os horários e o tamanho das mensagens.
- **Não vê:** a senha do convite, apelidos, voz, tela nem o conteúdo dos pedidos.
- **Guarda:** só a marca de quem criou a sala, apagada cerca de dez minutos depois que ela fecha. Não há registro de visitas no servidor. A Cloudflare trata os dados de conexão conforme a política dela.

Dá para usar outro ou nenhum, em Preferências, Conexão.

## Servidor STUN

Conta ao programa qual é o seu IP público, em chamadas pela internet. O padrão é o da Cloudflare, e dá para trocar.

## Atualizações

O programa procura versões novas no GitHub ao abrir e a cada seis horas. O GitHub vê o seu IP. Dá para desligar em Preferências, Sobre e atualizações.

## No seu computador

As preferências ficam na pasta `Data`, ao lado do programa: apelido, idioma, tema, aparelhos de som, qualidade e servidores. A senha do TURN fica cifrada pelo Windows. As salas em que você esteve ficam em “Minhas salas”, com o nome da sala, os apelidos e a data. O convite e a senha delas ficam cifrados pelo Windows, e “Esquecer” apaga tudo. O volume escolhido para cada pessoa é gravado pelo apelido. Voz, tela, câmera e mensagens não são gravadas. Um arquivo só é recebido se você aceitar, e fica na pasta que você escolher. A última pasta usada fica nas preferências. A câmera só liga quando você clica, e a prévia só você vê.
