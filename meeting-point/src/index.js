// Ponto de encontro do BandoLargo.
//
// Apresenta quem quer entrar a quem criou a sala, e sai do caminho: a chamada vai direto entre
// os computadores. As mensagens chegam lacradas com a senha do convite, que nunca passa por
// aqui. O servidor só vê um número de sala, que não revela a senha, e o tamanho das mensagens.
//
// Um pedido de amizade a quem está com o programa fechado espera aqui, ainda lacrado, e é apagado
// assim que a pessoa o recebe.

import { DurableObject } from "cloudflare:workers";

const MAX_MESSAGE = 64 * 1024;
const MAX_GUESTS = 16;
/** Pedido de entrada e pouco mais. */
const MAX_GUEST_MESSAGES = 4;
/** O anfitrião tem dois minutos para decidir sobre quem chega. */
const GUEST_LIMIT = 3 * 60 * 1000;
/** Por quanto tempo a sala continua sendo de quem a criou depois que ele some. */
const KEEP_OWNER = 10 * 60 * 1000;

/** Um pedido à espera, e quantos cabem em cada porta. */
const MAX_LETTER = 4 * 1024;
const MAX_LETTERS = 32;
const KEEP_LETTER = 30 * 24 * 60 * 60 * 1000;

/** Outro anfitrião assumiu a sala. */
const REPLACED = 4001;
const TOO_MUCH = 4002;
const EXPIRED = 4003;
const HOST_GONE = 4004;
/** O pedido ficou à espera. */
const LEFT = 4005;

/**
 * Carimbo de horário: assina que um resumo (SHA-256) já existia agora. Nada é guardado, e o resumo
 * não revela o que foi resumido. Só existe com a chave no segredo `STAMP_KEY`.
 */
const STAMP = /^\/v1\/stamp\/([0-9a-f]{64})$/;
const PATH = /^\/v1\/room\/([0-9a-f]{64})$/;
const OWNER = /^[0-9a-f]{64}$/;
/** De quem é o pedido. O mesmo remetente tem sempre um só, e o número não diz quem ele é. */
const LETTER = /^[0-9a-f]{64}$/;

/** Quantos programas estão abertos agora. Cada um deixa uma ligação aqui, sem dizer de quem é. */
const ONLINE = "/v1/online";
/** Várias mudanças seguidas viram um aviso só. */
const TELL_AFTER = 30 * 1000;
/** De tempos em tempos, desconta quem sumiu sem se despedir. */
const RECOUNT = 5 * 60 * 1000;
/** O programa dá sinal a cada 25 segundos. */
const SILENCE = 90 * 1000;

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    const path = PATH.exec(pathname);
    const hash = STAMP.exec(pathname);
    const isCount = pathname === ONLINE && env.ONLINE !== undefined;
    if ((!path && !hash && !isCount) || request.headers.get("Upgrade") !== "websocket") {
      return new Response("Ponto de encontro do BandoLargo\n", { status: path ? 426 : 200 });
    }
    // A Cloudflare sempre informa o endereço. Só em testes neste computador ele é local.
    const visitor = request.headers.get("CF-Connecting-IP") ?? "127.0.0.1";
    const isTest = visitor === "127.0.0.1" || visitor === "::1";
    if (!isTest && !(await env.LIMIT.limit({ key: visitor })).success) {
      return new Response(null, { status: 429 });
    }
    if (hash) return stamp(env, hash[1]);
    if (isCount) return env.ONLINE.get(env.ONLINE.idFromName("todos")).fetch(request);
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

/**
 * Conta as ligações abertas e diz o total a cada uma. Não guarda de quem são: só o último total
 * avisado. Dorme entre um aviso e outro.
 */
export class Online extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch() {
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment(Date.now());
    server.send(String(this.present().length));
    await this.tellIn(TELL_AFTER);
    return new Response(null, { status: 101, webSocket: client });
  }

  present() {
    return this.ctx.getWebSockets().filter((socket) => {
      if (socket.readyState !== WebSocket.OPEN) return false;
      const heard = this.ctx.getWebSocketAutoResponseTimestamp(socket)?.getTime();
      return Date.now() - (heard ?? socket.deserializeAttachment()) < SILENCE;
    });
  }

  async tellIn(delay) {
    const at = Date.now() + delay;
    const current = await this.ctx.storage.getAlarm();
    if (current === null || current > at) await this.ctx.storage.setAlarm(at);
  }

  /** Aqui ninguém tem o que dizer. */
  async webSocketMessage(socket) {
    close(socket, TOO_MUCH);
  }

  async webSocketClose(socket) {
    close(socket, 1000);
    await this.tellIn(TELL_AFTER);
  }

  async webSocketError() {
    await this.tellIn(TELL_AFTER);
  }

  async alarm() {
    const present = this.present();
    for (const socket of this.ctx.getWebSockets()) {
      if (!present.includes(socket)) close(socket, EXPIRED);
    }
    const total = present.length;
    if (total === 0) return this.ctx.storage.deleteAll();
    if ((await this.ctx.storage.get("told")) !== total) {
      for (const socket of present) {
        try {
          socket.send(String(total));
        } catch {
          // Saiu agora: a próxima conta desconta.
        }
      }
      await this.ctx.storage.put("told", total);
    }
    await this.tellIn(RECOUNT);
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
    if (owner !== null) return this.receiveHost(owner, request);
    const letter = request.headers.get("X-Bando-Letter");
    if (letter === null || !LETTER.test(letter)) return this.receiveGuest();
    // Só para desistir do pedido, ou para quem não está.
    return this.host() ? this.receiveGuest(letter) : this.accept("writer", { letter });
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
    const answer = this.accept("host", { epoch });
    for (const [name, letter] of await this.letters()) {
      if (letter.at + KEEP_LETTER > Date.now()) this.tellHost(numberOf(name), letter.data);
    }
    return answer;
  }

  /** Os pedidos à espera, pelo nome em que foram gravados. */
  letters(prefix = "") {
    return this.ctx.storage.list({ prefix: `letter:${prefix}` });
  }

  /** Grava, troca ou, sem conteúdo, apaga o pedido deste remetente. */
  async write(letter, message) {
    const name = `letter:${letter}`;
    if (message.byteLength === 0) {
      await this.ctx.storage.delete(name);
      return true;
    }
    const all = await this.letters();
    if (message.byteLength > MAX_LETTER || (all.size >= MAX_LETTERS && !all.has(name))) return false;
    await this.ctx.storage.put(name, { at: Date.now(), data: message });
    await this.wakeIn(KEEP_LETTER);
    // Pode ter chegado enquanto isso gravava.
    if (this.host()) this.tellHost(numberOf(name), message);
    return true;
  }

  async receiveGuest(letter) {
    if (!this.host()) return new Response(null, { status: 404, headers: { "X-Bando": "1" } });
    const isOpen = (socket) => socket.readyState === WebSocket.OPEN;
    if (this.ctx.getWebSockets("guest").filter(isOpen).length >= MAX_GUESTS) {
      return new Response(null, { status: 503 });
    }
    const number = crypto.getRandomValues(new Uint32Array(1))[0];
    await this.wakeIn(GUEST_LIMIT);
    return this.accept("guest", { number, since: Date.now(), sent: 0, letter });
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

  async webSocketMessage(socket, message) {
    if (typeof message === "string") return;
    if (this.ctx.getTags(socket).includes("writer")) {
      const { letter } = socket.deserializeAttachment();
      return close(socket, (await this.write(letter, message)) ? LEFT : TOO_MUCH);
    }
    if (this.isHost(socket)) {
      if (message.byteLength > MAX_MESSAGE) return close(socket, TOO_MUCH);
      // Número do convidado na frente. Sem mais nada, é para desligar.
      if (message.byteLength < 4) return;
      const number = new DataView(message).getUint32(0);
      const guest = this.guest(number);
      if (!guest) {
        // A resposta a um pedido que esperava: já foi lido.
        const read = message.byteLength > 4 ? await this.letters(prefixOf(number)) : new Map();
        if (read.size > 0) await this.ctx.storage.delete([...read.keys()]);
        return;
      }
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
    else if (details.letter) {
      await this.write(details.letter, message);
      close(socket, LEFT);
    }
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
    const tags = this.ctx.getTags(socket);
    if (tags.includes("writer")) return;
    if (tags.includes("guest")) {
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
      const since = await this.ctx.storage.get("empty");
      const left = (since ?? 0) + KEEP_OWNER - now;
      if (left > 0) next = Math.min(next ?? left, left);
      else await this.ctx.storage.delete(["owner", "empty"]);
    }
    for (const [name, letter] of await this.letters()) {
      const left = letter.at + KEEP_LETTER - now;
      if (left <= 0) await this.ctx.storage.delete(name);
      else next = Math.min(next ?? left, left);
    }
    if (next !== null) await this.ctx.storage.setAlarm(now + next + 1000);
    else if (!this.host()) await this.ctx.storage.deleteAll();
  }
}

/** O número de um pedido à espera sai do começo do nome dele, para a resposta achar o caminho. */
function numberOf(name) {
  return Number.parseInt(name.slice("letter:".length, "letter:".length + 8), 16);
}

function prefixOf(number) {
  return number.toString(16).padStart(8, "0");
}

function close(socket, code) {
  try {
    socket.close(code);
  } catch {
    // Já estava fechado.
  }
}
