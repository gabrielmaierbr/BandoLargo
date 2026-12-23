// Ponto de encontro do BandoLargo.
//
// Apresenta quem quer entrar a quem criou a sala, e sai do caminho: a chamada vai direto entre
// os computadores. As mensagens chegam lacradas com a senha do convite, que nunca passa por
// aqui. O servidor só vê um número de sala, que não revela a senha, e o tamanho das mensagens.

import { DurableObject } from "cloudflare:workers";

const MAX_MESSAGE = 64 * 1024;
const MAX_GUESTS = 16;
/** Pedido de entrada e pouco mais. */
const MAX_GUEST_MESSAGES = 4;
/** O anfitrião tem dois minutos para decidir sobre quem chega. */
const GUEST_LIMIT = 3 * 60 * 1000;
/** Por quanto tempo a sala continua sendo de quem a criou depois que ele some. */
const KEEP_OWNER = 10 * 60 * 1000;

/** Outro anfitrião assumiu a sala. */
const REPLACED = 4001;
const TOO_MUCH = 4002;
const EXPIRED = 4003;
const HOST_GONE = 4004;

/**
 * Retransmissor (TURN), para quando duas redes não se ligam direto. Só existe com os segredos
 * `TURN_KEY_ID`, `TURN_KEY_SECRET`, `ACCOUNT_ID` e `USAGE_TOKEN`: sem poder medir o gasto, não
 * entrega senha nenhuma.
 */
const RELAY_SERVER = "turn.cloudflare.com:3478";
const RELAY_API = "https://rtc.live.cloudflare.com/v1/turn/keys";
const USAGE_API = "https://api.cloudflare.com/client/v4/graphql";
/** Cada senha vale por estas horas. */
const RELAY_SECONDS = 12 * 3600;
/**
 * O que pode ser gasto em 31 dias corridos, na conta toda. São 1.000 GB grátis por mês. A folga
 * cobre o que ainda passa entre a medição e o corte.
 */
const RELAY_GB = 500;
/** Senhas valendo ao mesmo tempo. Todas precisam caber em um corte só. */
const RELAY_PASSES = 40;
/** Intervalo entre as medições, enquanto houver senha valendo. */
const MEASURE = 60 * 1000;
/** Tantas medições perdidas seguidas valem como limite atingido. */
const BLIND = 3;

const PATH = /^\/v1\/room\/([0-9a-f]{64})$/;
const OWNER = /^[0-9a-f]{64}$/;

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    const isRelay = pathname === "/v1/relay";
    const path = PATH.exec(pathname);
    if ((!path && !isRelay) || request.headers.get("Upgrade") !== "websocket") {
      return new Response("Ponto de encontro do BandoLargo\n", { status: path ? 426 : 200 });
    }
    // A Cloudflare sempre informa o endereço. Só em testes neste computador ele é local.
    const visitor = request.headers.get("CF-Connecting-IP") ?? "127.0.0.1";
    const isTest = visitor === "127.0.0.1" || visitor === "::1";
    if (!isTest && !(await env.LIMIT.limit({ key: visitor })).success) {
      return new Response(null, { status: 429 });
    }
    if (isRelay) return relay(env);
    return env.ROOMS.get(env.ROOMS.idFromName(path[1])).fetch(request);
  },
};

/** Entrega uma senha nos cabeçalhos. Nada sobre quem pediu é salvo, nem contado à Cloudflare. */
async function relay(env) {
  const isReady =
    env.RELAY && env.TURN_KEY_ID && env.TURN_KEY_SECRET && env.ACCOUNT_ID && env.USAGE_TOKEN;
  const pass = isReady && (await env.RELAY.get(env.RELAY.idFromName("relay")).issue());
  if (!pass) return new Response(null, { status: 404, headers: { "X-Bando": "1" } });
  const headers = {
    "X-Bando": "1",
    "X-Bando-Relay": RELAY_SERVER,
    "X-Bando-User": pass.user,
    "X-Bando-Password": pass.password,
    "X-Bando-Seconds": String(RELAY_SECONDS),
    "Cache-Control": "no-store",
  };
  return new Response(null, { status: 404, headers });
}

/** Um só para todos: entrega as senhas, mede o gasto e cancela tudo quando chega no limite. */
export class Relay extends DurableObject {
  /** O fim da fila. Um pedido por vez, para dois não passarem pela mesma vaga. */
  last = Promise.resolve();

  issue() {
    const next = this.last.then(() => this.issueNow());
    this.last = next.catch(() => null);
    return this.last;
  }

  async issueNow() {
    const passes = await this.passes();
    if (passes.length >= RELAY_PASSES || !(await this.hasRoom())) return null;
    const answer = await this.ask("credentials/generate-ice-servers", { ttl: RELAY_SECONDS });
    if (!answer?.ok) return null;
    const { iceServers } = await answer.json();
    const found = iceServers?.find((server) => server.username && server.credential);
    if (!found) return null;
    passes.push({ user: found.username, until: Date.now() + RELAY_SECONDS * 1000 });
    await this.ctx.storage.put("passes", passes);
    if ((await this.ctx.storage.getAlarm()) === null) await this.measureLater();
    return { user: found.username, password: found.credential };
  }

  /** As que ainda valem. */
  async passes() {
    const all = (await this.ctx.storage.get("passes")) ?? [];
    return all.filter((pass) => pass.until > Date.now());
  }

  /** Há saldo? Sem conseguir medir, não há. */
  async hasRoom() {
    let known = await this.ctx.storage.get("usage");
    if (!known || Date.now() - known.at >= MEASURE / 2) {
      known = { at: Date.now(), bytes: await this.measure() };
      await this.ctx.storage.put("usage", known);
    }
    return known.bytes !== null && known.bytes < this.limit();
  }

  limit() {
    return Number(this.env.RELAY_GB ?? RELAY_GB) * 1e9;
  }

  /** O que a Cloudflare mandou por retransmissor nos últimos 31 dias, em bytes. */
  async measure() {
    const day = (back) => new Date(Date.now() - back * 24 * 3600 * 1000).toISOString().slice(0, 10);
    const query = `query ($account: string!, $from: Date!, $to: Date!) {
      viewer { accounts(filter: { accountTag: $account }) {
        callsTurnUsageAdaptiveGroups(limit: 1, filter: { date_geq: $from, date_leq: $to }) {
          sum { egressBytes }
        }
      } }
    }`;
    const variables = { account: this.env.ACCOUNT_ID, from: day(30), to: day(0) };
    try {
      const answer = await fetch(this.env.USAGE_API ?? USAGE_API, {
        method: "POST",
        headers: {
          Authorization: `Bearer ${this.env.USAGE_TOKEN}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ query, variables }),
        signal: AbortSignal.timeout(10_000),
      });
      const { data, errors } = await answer.json();
      const groups = data?.viewer?.accounts?.[0]?.callsTurnUsageAdaptiveGroups;
      if (!answer.ok || errors?.length || !Array.isArray(groups)) return null;
      // Sem uso nenhum, a lista vem vazia.
      const bytes = groups.length === 0 ? 0 : groups[0].sum?.egressBytes;
      return Number.isFinite(bytes) ? bytes : null;
    } catch {
      return null;
    }
  }

  ask(what, body) {
    const url = `${this.env.RELAY_API ?? RELAY_API}/${this.env.TURN_KEY_ID}/${what}`;
    return fetch(url, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${this.env.TURN_KEY_SECRET}`,
        "Content-Type": "application/json",
      },
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(10_000),
    }).catch(() => null);
  }

  measureLater() {
    return this.ctx.storage.setAlarm(Date.now() + Number(this.env.MEASURE ?? MEASURE));
  }

  /** Mede de novo. Passou do limite, ou às cegas por tempo demais: cancela todas as senhas. */
  alarm() {
    const next = this.last.then(() => this.watch());
    this.last = next.catch(() => null);
    return next;
  }

  async watch() {
    let passes = await this.passes();
    if (passes.length > 0) {
      const bytes = await this.measure();
      await this.ctx.storage.put("usage", { at: Date.now(), bytes });
      const missed = bytes === null ? ((await this.ctx.storage.get("missed")) ?? 0) + 1 : 0;
      await this.ctx.storage.put("missed", missed);
      if (missed >= BLIND || (bytes !== null && bytes >= this.limit())) {
        const cut = await Promise.all(passes.map((pass) => this.revoke(pass.user)));
        // O que não deu para cancelar fica para a próxima volta.
        passes = passes.filter((_, index) => !cut[index]);
      }
    }
    await this.ctx.storage.put("passes", passes);
    if (passes.length > 0) await this.measureLater();
  }

  async revoke(user) {
    const answer = await this.ask(`credentials/${encodeURIComponent(user)}/revoke`);
    return answer?.ok === true;
  }
}

export class Room extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    // Respondido sem acordar a sala.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(request) {
    const owner = request.headers.get("X-Bando-Owner");
    return owner === null ? this.receiveGuest() : this.receiveHost(owner, request);
  }

  /** `leaving` está de saída, mesmo que ainda pareça aberto. */
  host(leaving) {
    const isHere = (socket) => socket !== leaving && socket.readyState === WebSocket.OPEN;
    return this.ctx.getWebSockets("host").find(isHere);
  }

  guest(number) {
    return this.ctx
      .getWebSockets("guest")
      .find((socket) => socket.deserializeAttachment().number === number);
  }

  async receiveHost(owner, request) {
    const epoch = Number(request.headers.get("X-Bando-Epoch"));
    if (!OWNER.test(owner) || !Number.isSafeInteger(epoch) || epoch < 0) {
      return new Response(null, { status: 400 });
    }
    // Quem só tem o convite não consegue se passar pelo anfitrião.
    const known = await this.ctx.storage.get("owner");
    if (known !== undefined && known !== owner) return new Response(null, { status: 409 });
    // Um anfitrião antigo que voltou não derruba o que assumiu.
    const current = this.host();
    if (current && current.deserializeAttachment().epoch > epoch) {
      return new Response(null, { status: 409 });
    }
    if (known === undefined) await this.ctx.storage.put("owner", owner);
    for (const old of this.ctx.getWebSockets("host")) close(old, REPLACED);
    // Os que falavam com o anterior precisam bater de novo.
    for (const guest of this.ctx.getWebSockets("guest")) close(guest, HOST_GONE);
    return this.accept("host", { epoch });
  }

  async receiveGuest() {
    if (!this.host()) return new Response(null, { status: 404, headers: { "X-Bando": "1" } });
    const isOpen = (socket) => socket.readyState === WebSocket.OPEN;
    if (this.ctx.getWebSockets("guest").filter(isOpen).length >= MAX_GUESTS) {
      return new Response(null, { status: 503 });
    }
    const number = crypto.getRandomValues(new Uint32Array(1))[0];
    await this.wakeIn(GUEST_LIMIT);
    return this.accept("guest", { number, since: Date.now(), sent: 0 });
  }

  accept(kind, details) {
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server, [kind]);
    server.serializeAttachment(details);
    return new Response(null, { status: 101, webSocket: client });
  }

  isHost(socket) {
    return this.ctx.getTags(socket).includes("host");
  }

  webSocketMessage(socket, message) {
    if (typeof message === "string") return;
    if (this.isHost(socket)) {
      if (message.byteLength > MAX_MESSAGE) return close(socket, TOO_MUCH);
      // Número do convidado na frente. Sem mais nada, é para desligar.
      if (message.byteLength < 4) return;
      const guest = this.guest(new DataView(message).getUint32(0));
      if (!guest) return;
      if (message.byteLength === 4) close(guest, 1000);
      else guest.send(message.slice(4));
      return;
    }
    const details = socket.deserializeAttachment();
    details.sent += 1;
    socket.serializeAttachment(details);
    if (details.sent > MAX_GUEST_MESSAGES || message.byteLength > MAX_MESSAGE) {
      return this.dismiss(socket, TOO_MUCH);
    }
    if (message.byteLength > 0) this.tellHost(details.number, message);
  }

  /** Desliga um convidado e avisa já, sem esperar que ele se despeça. */
  dismiss(guest, code) {
    close(guest, code);
    this.tellHost(guest.deserializeAttachment().number, new ArrayBuffer(0));
  }

  tellHost(number, message) {
    const labelled = new Uint8Array(4 + message.byteLength);
    new DataView(labelled.buffer).setUint32(0, number);
    labelled.set(new Uint8Array(message), 4);
    this.host()?.send(labelled);
  }

  async webSocketClose(socket) {
    close(socket, 1000);
    await this.left(socket);
  }

  async webSocketError(socket) {
    await this.left(socket);
  }

  async left(socket) {
    if (!this.isHost(socket)) {
      this.tellHost(socket.deserializeAttachment().number, new ArrayBuffer(0));
    } else if (!this.host(socket)) {
      for (const guest of this.ctx.getWebSockets("guest")) close(guest, HOST_GONE);
      await this.wakeIn(KEEP_OWNER);
    }
  }

  async wakeIn(delay) {
    const at = Date.now() + delay;
    const current = await this.ctx.storage.getAlarm();
    if (current === null || current > at) await this.ctx.storage.setAlarm(at);
    if (delay === KEEP_OWNER) await this.ctx.storage.put("empty", Date.now());
  }

  /** Desliga quem esperou demais e esquece as salas abandonadas. */
  async alarm() {
    const now = Date.now();
    let next = null;
    for (const guest of this.ctx.getWebSockets("guest")) {
      const left = guest.deserializeAttachment().since + GUEST_LIMIT - now;
      if (left <= 0) this.dismiss(guest, EXPIRED);
      else next = Math.min(next ?? left, left);
    }
    if (!this.host()) {
      const left = ((await this.ctx.storage.get("empty")) ?? now) + KEEP_OWNER - now;
      if (left <= 0) {
        await this.ctx.storage.deleteAll();
        return;
      }
      next = Math.min(next ?? left, left);
    }
    if (next !== null) await this.ctx.storage.setAlarm(now + next + 1000);
  }
}

function close(socket, code) {
  try {
    socket.close(code);
  } catch {
    // Já estava fechado.
  }
}
