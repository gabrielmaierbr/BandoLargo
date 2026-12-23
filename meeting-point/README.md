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
