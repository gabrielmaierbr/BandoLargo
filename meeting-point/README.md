# Ponto de encontro do BandoLargo

Apresenta quem tem o convite a quem criou a sala. A chamada não passa por aqui, e as mensagens chegam lacradas com a senha do convite.

Roda no plano gratuito da Cloudflare. Precisa do [Node.js](https://nodejs.org).

```powershell
npm.cmd install
npx.cmd wrangler login
npx.cmd wrangler deploy
```

O último comando mostra o endereço, como `bandolargo.seu-nome.workers.dev`. Coloque-o em Preferências, Conexão, Ponto de encontro. Só quem cria a sala precisa dele: os outros o recebem no convite.

Para usar um domínio seu, ele precisa estar ativo na sua conta da Cloudflare. Veja `routes` em `wrangler.jsonc`.
