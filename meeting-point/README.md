# Ponto de encontro do BandoLargo

Apresenta quem tem o convite a quem criou a sala. A chamada não passa por aqui, e as mensagens chegam lacradas com a senha do convite.

Roda no plano gratuito da Cloudflare. Precisa do [Node.js](https://nodejs.org).

```powershell
npm.cmd install
npx.cmd wrangler login
npx.cmd wrangler deploy
```

O programa usa dois, um principal e um de reserva, na lista `MEETING_POINTS` de `crates/network/src/lib.rs`. O anfitrião atende nos dois, e quem entra usa o que responder. Publicar o de reserva:

```powershell
npx.cmd wrangler deploy --config wrangler.reserva.jsonc
```

Quem distribuir uma versão própria precisa publicar os seus e trocar a lista. O domínio precisa estar ativo na conta da Cloudflare: veja `routes`.

As mesmas regras existem em Rust, em `crates/meeting-point`, só para os testes. Ao mudar um, mudar o outro.

## Retransmissor

Quando duas redes não se ligam direto, a chamada pode passar pelo TURN da Cloudflare. Sem a chave, tudo funciona como antes, só com ligação direta.

1. No painel da Cloudflare, em **Realtime**, **TURN Server**, crie uma chave. O segredo só aparece uma vez.
2. Guarde os dois valores nos segredos de cada servidor. O comando pergunta o valor, que não fica no código:

```powershell
npx.cmd wrangler secret put TURN_KEY_ID
npx.cmd wrangler secret put TURN_KEY_SECRET
npx.cmd wrangler secret put TURN_KEY_ID --config wrangler.reserva.jsonc
npx.cmd wrangler secret put TURN_KEY_SECRET --config wrangler.reserva.jsonc
```

Cada programa recebe uma senha que vale 12 horas, e cada servidor entrega até 200 por dia (`RELAY_PER_DAY`). Para desligar, apague a chave no painel.

> [!WARNING]
> A Cloudflare cobra pelo que passar do limite gratuito, e não encontramos um teto de gasto para o TURN. O limite diário reduz o risco de abuso, mas não o elimina.
