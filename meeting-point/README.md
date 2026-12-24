# Ponto de encontro do BandoLargo

Apresenta quem tem o convite a quem criou a sala. A chamada não passa por aqui, e as mensagens chegam lacradas com a senha do convite.

Roda no plano gratuito da Cloudflare. Precisa do [Node.js](https://nodejs.org).

```powershell
npm.cmd install
npx.cmd wrangler login
npx.cmd wrangler deploy
```

O programa usa dois, um principal e um de reserva, na lista `MEETING_POINTS` de `crates/network/src/lib.rs`. O anfitrião atende nos dois, e quem entra usa o que responder. Os do projeto são publicados assim, e não com o comando acima, que criaria outro servidor:

```powershell
npx.cmd wrangler deploy --config wrangler.reserva.jsonc
npx.cmd wrangler deploy --config wrangler.principal.jsonc
```

Quem distribuir uma versão própria precisa publicar os seus e trocar a lista. O domínio precisa estar ativo na conta da Cloudflare: veja `routes`.

## Pedidos de amizade à espera

Com o cabeçalho `X-Bando-Letter: <64 letras hexadecimais>`, quem bate em uma porta sem anfitrião deixa o pedido, lacrado, de até 4 KB. O anfitrião o recebe ao se ligar, e a resposta o apaga. Cabem 32 por porta, um por remetente, por 30 dias. Uma mensagem vazia desiste dele.

## Quantos estão online

`/v1/online` aceita uma ligação de cada programa aberto e manda a todas quantas são, em texto. Não pede nada que diga de quem é, e só guarda o último total avisado. Várias mudanças em 30 segundos viram um aviso só. O programa usa apenas o principal.

## Carimbo de horário

`/v1/stamp/<sha256>` devolve a hora e uma assinatura Ed25519, nos cabeçalhos, e não guarda nada. Só funciona com a chave privada, em formato JWK, no segredo `STAMP_KEY` de cada servidor. A pública fica em `crates/network/src/stamp.rs`. Sem a chave, o resto funciona igual.

As mesmas regras existem em Rust, em `crates/meeting-point`, só para os testes. Ao mudar um, mudar o outro.
