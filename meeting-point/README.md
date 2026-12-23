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

Quando duas redes não se ligam direto, a chamada pode passar pelo TURN da Cloudflare. Sem os quatro segredos abaixo, tudo funciona como antes, só com ligação direta. Só o servidor principal o entrega, para o gasto ser contado em um lugar só.

1. No painel da Cloudflare, em **Realtime**, **TURN Server**, crie uma chave. O segredo só aparece uma vez.
2. Em **Meu perfil**, **Tokens de API**, crie um token personalizado com uma única permissão: **Conta**, **Account Analytics**, **Ler**. Ele só serve para ver o uso.
3. Guarde os valores nos segredos. O comando pergunta o valor, que não fica no código:

```powershell
npx.cmd wrangler secret put TURN_KEY_ID
npx.cmd wrangler secret put TURN_KEY_SECRET
npx.cmd wrangler secret put ACCOUNT_ID
npx.cmd wrangler secret put USAGE_TOKEN
```

### Limite de gasto

A Cloudflare não oferece um teto para o TURN, então o servidor tem o seu:

- Enquanto houver senha valendo, ele mede a cada minuto quanto a conta usou nos últimos 31 dias.
- Em 500 GB, metade do que é gratuito, ele cancela todas as senhas e não entrega outras até o uso baixar.
- Sem conseguir medir, não entrega senha. Três medições perdidas seguidas também cancelam tudo.
- Cada senha vale 12 horas, e só 40 valem ao mesmo tempo.

> [!WARNING]
> Isto reduz muito o risco de cobrança, mas não é uma garantia: a medição atrasa cerca de um minuto, e o corte depende de a Cloudflare atender ao cancelamento. Crie também um alerta de gasto em **Billing**, **Billable Usage**. Para desligar de vez, apague a chave no painel.
