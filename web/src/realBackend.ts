import type {
  Backend,
  BackendCapabilities,
  BackendListener,
  BackendSnapshot,
  Chat,
  ConnectionState,
  IncomingMessageListener,
  Message,
} from './backendTypes';
import {
  applyServerMsg,
  emptyBridgeState,
  pushError,
  WEB_ID_PREFIX,
  type BridgeState,
  type ClientMsg,
  type ServerMsg,
} from './wire';

export const KEY_STORAGE_KEY = 'dm.key';
export const NO_KEY_ERROR =
  'open the link printed by ./discreet-messenger web';
export const STALE_KEY_ERROR =
  "this page's link is from an earlier start of the web app: open the link ./discreet-messenger web printed last";
/** Close code the bridge sends when the hello's key is not this run's (tui/src/web/server.rs). */
export const KEY_REFUSED_CLOSE = 4001;

/** The connector drops a command line over 1 MiB without an answer
 * (docs/connector-protocol.md); room is left for the ids around the text. */
const MAX_COMMAND_BYTES = 1024 * 1024;

/** Why `text` cannot be sent, when its command would not fit in one line; else null.
 * Same rule and words as the TUI (tui/src/direct.rs, `text_fits`). */
export function tooLongToSend(text: string): string | null {
  const bytes = new TextEncoder().encode(JSON.stringify(text.trim())).length;
  if (bytes + 4096 <= MAX_COMMAND_BYTES) return null;
  const mb = (bytes / (1024 * 1024)).toFixed(1);
  return `message too long to send (${mb} MB); split it into parts under about 1 MB`;
}

export interface SocketLike {
  readonly readyState: number;
  send(data: string): void;
  close(): void;
  onopen: (() => void) | null;
  onmessage: ((ev: { data: string }) => void) | null;
  onclose: ((ev?: { code?: number }) => void) | null;
  onerror: (() => void) | null;
}

export interface KeyEnv {
  hash: string;
  search: string;
  pathname: string;
  storage: Pick<Storage, 'getItem' | 'setItem'> | null;
  replaceState: (url: string) => void;
}

export interface ResolvedKey {
  key: string | null;
  hadKeyInUrl: boolean;
}

export function resolveKey(env: KeyEnv): ResolvedKey {
  const hash = env.hash.startsWith('#') ? env.hash.slice(1) : env.hash;
  const params = new URLSearchParams(hash);
  const urlKey = params.get('k');
  if (urlKey && urlKey.length > 0) {
    try {
      env.storage?.setItem(KEY_STORAGE_KEY, urlKey);
    } catch {
      // sessionStorage may be disabled in strict environments
    }
    env.replaceState(`${env.pathname}${env.search}`);
    return { key: urlKey, hadKeyInUrl: true };
  }

  let saved: string | null = null;
  try {
    saved = env.storage?.getItem(KEY_STORAGE_KEY) ?? null;
  } catch {
    saved = null;
  }
  return { key: saved && saved.length > 0 ? saved : null, hadKeyInUrl: false };
}

function defaultWsUrl(): string {
  if (typeof location === 'undefined') return 'ws://127.0.0.1:47913/ws';
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${proto}//${location.host}/ws`;
}

function defaultKeyEnv(): KeyEnv {
  return {
    hash: typeof location !== 'undefined' ? location.hash : '',
    search: typeof location !== 'undefined' ? location.search : '',
    pathname: typeof location !== 'undefined' ? location.pathname : '/',
    storage:
      typeof sessionStorage !== 'undefined' ? sessionStorage : null,
    replaceState: (url: string) => {
      if (typeof history !== 'undefined' && history.replaceState) {
        history.replaceState(null, '', url);
      }
    },
  };
}

export interface RealBackendOptions {
  wsUrl?: string;
  createSocket?: (url: string) => SocketLike;
  keyEnv?: KeyEnv;
  autoConnect?: boolean;
}

export class RealBackend implements Backend {
  public readonly capabilities: BackendCapabilities = {
    attachments: false,
    stickers: false,
    rateLimit: false,
    devTools: false,
    auth: true,
  };

  public readonly hadKeyInUrl: boolean;

  private state: BridgeState = emptyBridgeState();
  private listeners = new Set<BackendListener>();
  private incomingListeners = new Set<IncomingMessageListener>();
  private ws: SocketLike | null = null;
  private wsUrl: string;
  private createSocket: (url: string) => SocketLike;
  private key: string | null;
  private storage: KeyEnv['storage'];
  private openChatId: string | null = null;
  private reconnectDelayMs = 1000;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;
  private seq = 0;

  constructor(opts: RealBackendOptions = {}) {
    this.wsUrl = opts.wsUrl ?? defaultWsUrl();
    this.createSocket =
      opts.createSocket ?? ((url: string) => new WebSocket(url) as SocketLike);

    const env = opts.keyEnv ?? defaultKeyEnv();
    const resolved = resolveKey(env);
    this.key = resolved.key;
    this.storage = env.storage;
    this.hadKeyInUrl = resolved.hadKeyInUrl;

    if (!this.key) {
      this.showNoKey(NO_KEY_ERROR);
      return;
    }

    if (opts.autoConnect !== false) {
      this.connect();
    }
  }

  private showNoKey(text: string): void {
    this.state = {
      ...this.state,
      wireConnection: 'signed_out',
      connectionState: 'signed_out',
      statusCode: 'bad_request',
      statusText: text,
      lastErrors: pushError(this.state.lastErrors, {
        ts: Date.now(),
        code: 'bad_request',
        text,
      }),
    };
  }

  /** The bridge refused this page's key: it was restarted with a new one. Retrying cannot
   * work, so stop and ask for the new link. */
  private keyRefused(): void {
    this.key = null;
    this.openChatId = null;
    try {
      this.storage?.setItem(KEY_STORAGE_KEY, '');
    } catch {
      // sessionStorage may be disabled in strict environments
    }
    this.showNoKey(STALE_KEY_ERROR);
    this.emit();
  }

  private emit(): void {
    const snap = this.getSnapshot();
    for (const listener of this.listeners) {
      listener(snap);
    }
  }

  private sendFrame(msg: ClientMsg): boolean {
    if (!this.ws || this.ws.readyState !== 1) return false;
    this.ws.send(JSON.stringify(msg));
    return true;
  }

  public connect(): void {
    if (this.disposed || this.state.replaced || !this.key) return;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.state = {
      ...this.state,
      wireConnection: 'connecting',
      connectionState: 'reconnecting',
    };
    this.emit();

    const ws = this.createSocket(this.wsUrl);
    this.ws = ws;

    ws.onopen = () => {
      if (this.ws !== ws || !this.key) return;
      this.reconnectDelayMs = 1000;
      // Hello must be exactly { type: "hello", key } with no extra fields.
      ws.send(JSON.stringify({ type: 'hello', key: this.key }));
      if (this.openChatId) {
        this.sendFrame({ type: 'open', chat: this.openChatId });
      }
    };

    ws.onmessage = (ev: { data: string }) => {
      if (this.ws !== ws) return;
      let parsed: ServerMsg;
      try {
        parsed = JSON.parse(ev.data) as ServerMsg;
      } catch {
        return;
      }
      // A frame for a message already shown (a redelivery, or the bridge naming the newest
      // message once per arrival) must not ring or notify again; a placeholder that turns
      // into the real message may.
      const alreadyShown =
        parsed.type === 'incoming' &&
        (this.state.messagesByChat[parsed.chat] ?? []).some(
          (m) => m.id === parsed.message.id && !m.undecryptable,
        );
      this.state = applyServerMsg(this.state, parsed);
      if (parsed.type === 'status' && parsed.connection === 'signed_out') {
        this.openChatId = null;
      }
      this.emit();

      if (parsed.type === 'incoming' && !alreadyShown) {
        const chat = this.state.chats.find((c) => c.id === parsed.chat);
        const list = this.state.messagesByChat[parsed.chat] ?? [];
        const msg = list.find((m) => m.id === parsed.message.id);
        if (chat && msg) {
          for (const listener of this.incomingListeners) {
            listener(msg, chat);
          }
        }
      }
    };

    ws.onclose = (ev) => {
      if (this.ws !== ws) return;
      this.ws = null;
      if (this.disposed || this.state.replaced) return;
      if (ev?.code === KEY_REFUSED_CLOSE) {
        this.keyRefused();
        return;
      }
      this.state = {
        ...this.state,
        wireConnection: 'offline',
        connectionState: 'disconnected',
      };
      this.emit();
      this.scheduleReconnect();
    };

    ws.onerror = () => {
      // onclose handles backoff
    };
  }

  private scheduleReconnect(): void {
    if (this.disposed || this.state.replaced || !this.key) return;
    if (this.reconnectTimer) return;
    const delay = this.reconnectDelayMs;
    this.reconnectDelayMs = Math.min(this.reconnectDelayMs * 2, 30_000);
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connect();
    }, delay);
  }

  public getSnapshot(): BackendSnapshot {
    const sortedChats = [...this.state.chats].sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      return b.lastActivityAt - a.lastActivityAt;
    });
    const messagesCopy: Record<string, Message[]> = {};
    for (const key of Object.keys(this.state.messagesByChat)) {
      messagesCopy[key] = [...this.state.messagesByChat[key]];
    }
    return {
      selfId: this.state.selfId,
      people: { ...this.state.people },
      chats: sortedChats,
      messagesByChat: messagesCopy,
      hasMoreChats: this.state.hasMoreChats,
      connectionState: this.state.connectionState,
      statusCode: this.state.statusCode,
      statusText: this.state.statusText,
      linkNote: this.state.linkNote,
      lastErrors: [...this.state.lastErrors],
      replaced: this.state.replaced,
    };
  }

  public subscribe(listener: BackendListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  public subscribeIncoming(listener: IncomingMessageListener): () => void {
    this.incomingListeners.add(listener);
    return () => {
      this.incomingListeners.delete(listener);
    };
  }

  public openChat(chatId: string): void {
    this.openChatId = chatId;
    this.sendFrame({ type: 'open', chat: chatId });
  }

  public getChatDisplayName(chat: Chat): string {
    if (chat.name && chat.name.trim().length > 0) {
      return chat.name;
    }
    const others = chat.memberIds
      .filter((id) => id !== this.state.selfId)
      .map((id) => this.state.people[id]?.name ?? id);
    return others.length > 0 ? others.join(', ') : chat.id;
  }

  public isChatMuted(chat: Chat, now = Date.now()): boolean {
    return chat.mutedUntil !== null && chat.mutedUntil > now;
  }

  public getRateLimitStatus(): {
    last5s: number;
    limit5s: number;
    last60s: number;
    limit60s: number;
  } {
    return { last5s: 0, limit5s: 0, last60s: 0, limit60s: 0 };
  }

  public markChatRead(chatId: string, sendReadReceipt = true): void {
    if (!sendReadReceipt) return;
    this.sendFrame({ type: 'mark_read', chat: chatId });
  }

  public sendMessage(
    chatId: string,
    rawText: string,
    replyToId?: string,
  ): Promise<Message> {
    const local = `${WEB_ID_PREFIX}${++this.seq}`;
    const now = Date.now();
    const optimistic: Message = {
      id: local,
      chatId,
      senderId: this.state.selfId,
      timestamp: now,
      text: rawText,
      status: 'sending',
      replyToId,
      reactions: [],
      seenBy: [],
    };
    const existing = this.state.messagesByChat[chatId] ?? [];
    this.state = {
      ...this.state,
      messagesByChat: {
        ...this.state.messagesByChat,
        [chatId]: [...existing, optimistic],
      },
    };
    this.emit();

    const tooLong = tooLongToSend(rawText);
    const ok =
      !tooLong &&
      this.sendFrame(
        replyToId
          ? { type: 'send', chat: chatId, local, text: rawText, reply_to: replyToId }
          : { type: 'send', chat: chatId, local, text: rawText },
      );
    if (!ok) {
      const failed: Message = {
        ...optimistic,
        status: 'failed',
        error: tooLong ?? 'not connected',
      };
      this.state = {
        ...this.state,
        messagesByChat: {
          ...this.state.messagesByChat,
          [chatId]: (this.state.messagesByChat[chatId] ?? []).map((m) =>
            m.id === local ? failed : m,
          ),
        },
      };
      this.emit();
      return Promise.resolve(failed);
    }
    return Promise.resolve(optimistic);
  }

  public retryMessage(chatId: string, messageId: string): Promise<Message> {
    const target = (this.state.messagesByChat[chatId] ?? []).find(
      (m) => m.id === messageId,
    );
    // A refused row exists only here: send its text afresh.
    if (target && messageId.startsWith(WEB_ID_PREFIX)) {
      this.dropMessage(chatId, messageId);
      return this.sendMessage(chatId, target.text, target.replyToId);
    }
    this.sendFrame({ type: 'retry', chat: chatId, message: messageId });
    return Promise.resolve(
      target ?? {
        id: messageId,
        chatId,
        senderId: this.state.selfId,
        timestamp: Date.now(),
        text: '',
        status: 'sending',
        reactions: [],
        seenBy: [],
      },
    );
  }

  public addReaction(chatId: string, messageId: string, emoji: string): void {
    this.sendFrame({ type: 'react', chat: chatId, message: messageId, emoji });
  }

  public removeReaction(chatId: string, messageId: string): boolean {
    return this.sendFrame({
      type: 'react',
      chat: chatId,
      message: messageId,
      emoji: '',
    });
  }

  public editMessage(chatId: string, messageId: string, newText: string): void {
    const tooLong = tooLongToSend(newText);
    if (tooLong) {
      this.state = {
        ...this.state,
        lastErrors: pushError(this.state.lastErrors, {
          ts: Date.now(),
          code: 'refused',
          text: tooLong,
          chat: chatId,
        }),
      };
      this.emit();
      return;
    }
    this.sendFrame({
      type: 'edit',
      chat: chatId,
      message: messageId,
      text: newText,
    });
  }

  public unsendMessage(chatId: string, messageId: string): void {
    this.sendFrame({ type: 'unsend', chat: chatId, message: messageId });
  }

  private dropMessage(chatId: string, messageId: string): void {
    const list = this.state.messagesByChat[chatId] ?? [];
    this.state = {
      ...this.state,
      messagesByChat: {
        ...this.state.messagesByChat,
        [chatId]: list.filter((m) => m.id !== messageId),
      },
    };
    this.emit();
  }

  public deleteMessage(chatId: string, messageId: string): void {
    if (messageId.startsWith(WEB_ID_PREFIX)) {
      this.dropMessage(chatId, messageId);
      return;
    }
    this.sendFrame({ type: 'delete_for_me', chat: chatId, message: messageId });
  }

  public pinChat(chatId: string): boolean {
    return this.sendFrame({ type: 'pin', chat: chatId });
  }

  public unpinChat(chatId: string): boolean {
    return this.sendFrame({ type: 'unpin', chat: chatId });
  }

  public muteChat(chatId: string, durationMs: number | null): void {
    const until_ms = durationMs === null ? -1 : Date.now() + durationMs;
    this.sendFrame({ type: 'mute', chat: chatId, until_ms });
  }

  public unmuteChat(chatId: string): boolean {
    return this.sendFrame({ type: 'mute', chat: chatId, until_ms: 0 });
  }

  public setConnectionState(_next: ConnectionState): void {
    // No-op on RealBackend
  }

  public reconnect(): Promise<ConnectionState> {
    if (this.state.replaced || !this.key) {
      return Promise.resolve(this.state.connectionState);
    }
    this.reconnectDelayMs = 1000;
    if (this.ws && this.ws.readyState === 1) {
      this.sendFrame({ type: 'reconnect' });
    } else {
      this.connect();
    }
    return Promise.resolve(this.state.connectionState);
  }

  public loadOlderMessages(chatId: string): Promise<number> {
    this.sendFrame({ type: 'load_older', chat: chatId });
    return Promise.resolve(0);
  }

  public loadMoreChats(): Promise<number> {
    this.sendFrame({ type: 'load_more_chats' });
    return Promise.resolve(0);
  }

  public hasKey(): boolean {
    return Boolean(this.key);
  }

  public login(): boolean {
    if (!this.key || this.state.replaced) return false;
    return this.sendFrame({ type: 'login' });
  }

  public logout(): boolean {
    if (!this.key || this.state.replaced) return false;
    return this.sendFrame({ type: 'logout' });
  }

  public setupEncryption(): boolean {
    if (!this.key || this.state.replaced) return false;
    return this.sendFrame({ type: 'setup_encryption' });
  }

  public setTyping(chatId: string, typing: boolean): boolean {
    if (!this.key || this.state.replaced) return false;
    return this.sendFrame({ type: 'typing', chat: chatId, typing });
  }

  public dispose(): void {
    this.disposed = true;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.ws) {
      this.ws.close();
      this.ws = null;
    }
  }
}
