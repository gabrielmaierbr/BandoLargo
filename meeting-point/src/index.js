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
 * Carimbo de horário: assina que um resumo (SHA-256) já existia agora. Nada é guardado, e o resumo
 * não revela o que foi resumido. Só existe com a chave no segredo `STAMP_KEY`.
 */
const STAMP = /^\/v1\/stamp\/([0-9a-f]{64})$/;
const PATH = /^\/v1\/room\/([0-9a-f]{64})$/;
const OWNER = /^[0-9a-f]{64}$/;

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    const path = PATH.exec(pathname);
    const hash = STAMP.exec(pathname);
    if ((!path && !hash) || request.headers.get("Upgrade") !== "websocket") {
      return new Response("Ponto de encontro do BandoLargo\n", { status: path ? 426 : 200 });
    }
    // A Cloudflare sempre informa o endereço. Só em testes neste computador ele é local.
    const visitor = request.headers.get("CF-Connecting-IP") ?? "127.0.0.1";
    const isTest = visitor === "127.0.0.1" || visitor === "::1";
    if (!isTest && !(await env.LIMIT.limit({ key: visitor })).success) {
      return new Response(null, { status: 429 });
    }
    if (hash) return stamp(env, hash[1]);
    return env.ROOMS.get(env.ROOMS.idFromName(path[1])).fetch(request);
  },
};

async function stamp(env, hash) {
  const headers = { "X-Bando": "1", "Cache-Control": "no-store" };
  if (env.STAMP_KEY) {
    const now = String(Date.now());
    const key = await crypto.subtle.importKey(
      "jwk",
      { ...JSON.parse(env.STAMP_KEY), key_ops: ["sign"] },
      "Ed25519",
      false,
      ["sign"],
    );
    const signed = new TextEncoder().encode(`BandoLargo carimbo 1\0${now}\0${hash}`);
    const signature = new Uint8Array(await crypto.subtle.sign("Ed25519", key, signed));
    headers["X-Bando-Time"] = now;
    headers["X-Bando-Signature"] = [...signature]
      .map((byte) => byte.toString(16).padStart(2, "0"))
      .join("");
  }
  return new Response(null, { status: 404, headers });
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
