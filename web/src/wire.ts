import type {
  BackendErrorEntry,
  Chat,
  ConnectionState,
  Message,
  Person,
  Reaction,
} from './backendTypes';

export type WireConn =
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'offline'
  | 'signed_out';

export type WireCode =
  | 'session_in_use'
  | 'signed_out'
  | 'offline'
  | 'refused'
  | 'send_failed'
  | 'action_failed'
  | 'bad_request';

export interface WirePerson {
  id: string;
  name: string;
}

export interface WireChat {
  id: string;
  title: string;
  is_group: boolean;
  participants: WirePerson[];
  last_activity_ms: number;
  unread: number;
  muted_until_ms: number;
  e2ee: boolean;
  can_send: boolean;
  pinned: boolean;
}

export type WireKind =
  | 'text'
  | 'image'
  | 'file'
  | 'video'
  | 'audio'
  | 'unsupported';

export type WireDelivery = 'sending' | 'sent' | 'failed';

export interface WireReaction {
  who: string;
  emoji: string;
}

export interface WireMsg {
  id: string;
  sender_id: string;
  sender_name: string;
  from_me: boolean;
  ts_ms: number;
  kind: WireKind;
  text: string;
  name?: string;
  delivery: WireDelivery;
  error?: string;
  reply_to?: string;
  edited: boolean;
  reactions: WireReaction[];
  seen_by: string[];
}

export type ClientMsg =
  | { type: 'hello'; key: string }
  | { type: 'open'; chat: string }
  | {
      type: 'send';
      chat: string;
      local: string;
      text: string;
      reply_to?: string;
    }
  | { type: 'retry'; chat: string; message: string }
  | { type: 'react'; chat: string; message: string; emoji: string }
  | { type: 'edit'; chat: string; message: string; text: string }
  | { type: 'unsend'; chat: string; message: string }
  | { type: 'delete_for_me'; chat: string; message: string }
  | { type: 'mute'; chat: string; until_ms: number }
  | { type: 'mark_read'; chat: string }
  | { type: 'load_older'; chat: string }
  | { type: 'load_more_chats' }
  | { type: 'pin'; chat: string }
  | { type: 'unpin'; chat: string }
  | { type: 'reconnect' }
  | { type: 'login' }
  | { type: 'logout' }
  | { type: 'typing'; chat: string; typing: boolean }
  | { type: 'setup_encryption' };

export type ServerMsg =
  | {
      type: 'snapshot';
      self_id: string;
      chats: WireChat[];
      pins: string[];
      connection: WireConn;
      has_more_chats: boolean;
    }
  | { type: 'chat'; chat: WireChat }
  | { type: 'chat_removed'; chat: string }
  | {
      type: 'messages';
      chat: string;
      messages: WireMsg[];
      reached_start: boolean;
    }
  | { type: 'incoming'; chat: string; message: WireMsg }
  | { type: 'typing'; chat: string; names: string[] }
  | {
      type: 'status';
      connection: WireConn;
      code?: WireCode;
      text?: string;
    }
  | {
      type: 'error';
      code: WireCode;
      text: string;
      chat?: string;
      local?: string;
    }
  | { type: 'replaced' };

export interface BridgeState {
  selfId: string;
  people: Record<string, Person>;
  chats: Chat[];
  messagesByChat: Record<string, Message[]>;
  pins: string[];
  hasMoreChats: boolean;
  wireConnection: WireConn;
  connectionState: ConnectionState;
  statusCode?: WireCode;
  statusText?: string;
  linkNote: string | null;
  lastErrors: BackendErrorEntry[];
  replaced: boolean;
}

export const UNDECRYPTABLE_TEXT =
  "Waiting for this message… it appears when the sender's phone resends it";
export const UNSENT_TEXT = 'Message unsent';
export const KEY_CHANGED_TEXT =
  "Their encryption key changed (new phone, reinstall, or someone else's key). Check with them another way before sending anything private.";
export const E2EE_UNCONFIRMED_REASON =
  'Encrypted chat. Not confirmed yet: open it again in a moment, or set up encrypted chats in Settings.';

const MAX_ERRORS = 20;

export function emptyBridgeState(): BridgeState {
  return {
    selfId: 'me',
    people: { me: { id: 'me', name: 'you', isSelf: true } },
    chats: [],
    messagesByChat: {},
    pins: [],
    hasMoreChats: false,
    wireConnection: 'connecting',
    connectionState: 'reconnecting',
    linkNote: null,
    lastErrors: [],
    replaced: false,
  };
}

export function mapWireConn(conn: WireConn): ConnectionState {
  switch (conn) {
    case 'connected':
      return 'connected';
    case 'connecting':
    case 'reconnecting':
      return 'reconnecting';
    case 'offline':
      return 'disconnected';
    case 'signed_out':
      return 'signed_out';
  }
}

export function mapWireChat(wc: WireChat, prev?: Chat): Chat {
  return {
    id: wc.id,
    kind: wc.is_group ? 'group' : 'dm',
    name: wc.title || null,
    memberIds: wc.participants.map((p) => p.id),
    unreadCount: wc.unread,
    pinned: wc.pinned,
    mutedUntil: wc.muted_until_ms > 0 ? wc.muted_until_ms : null,
    e2ee: wc.e2ee,
    e2eeReadOnly: !wc.can_send,
    e2eeReason: !wc.can_send
      ? wc.e2ee
        ? E2EE_UNCONFIRMED_REASON
        : 'This chat is read-only.'
      : undefined,
    typingUserIds: prev?.typingUserIds ?? [],
    hasOlderMessages: prev?.hasOlderMessages ?? true,
    lastActivityAt: wc.last_activity_ms,
  };
}

function mergeParticipants(
  people: Record<string, Person>,
  selfId: string,
  participants: WirePerson[],
): Record<string, Person> {
  const next = { ...people };
  next[selfId] = { id: selfId, name: 'you', isSelf: true };
  for (const p of participants) {
    if (p.id === selfId) continue;
    next[p.id] = { id: p.id, name: p.name };
  }
  return next;
}

function groupReactions(
  reactions: WireReaction[],
  selfId: string,
): Reaction[] {
  const byEmoji = new Map<string, string[]>();
  for (const r of reactions) {
    const uid = r.who === 'direct:me' ? selfId : r.who;
    const list = byEmoji.get(r.emoji) ?? [];
    if (!list.includes(uid)) {
      list.push(uid);
      byEmoji.set(r.emoji, list);
    }
  }
  return Array.from(byEmoji.entries()).map(([emoji, userIds]) => ({
    emoji,
    userIds,
  }));
}

function mapWireMsgContent(wm: WireMsg): {
  text: string;
  unsent?: boolean;
  undecryptable?: boolean;
} {
  if (wm.kind === 'unsupported') {
    if (wm.text === '[undecryptable]') {
      return { text: UNDECRYPTABLE_TEXT, undecryptable: true };
    }
    if (wm.text === '[unsent]') {
      return { text: UNSENT_TEXT, unsent: true };
    }
    if (wm.text === '[key_changed]') {
      return { text: KEY_CHANGED_TEXT };
    }
  }
  return { text: wm.text };
}

function mapWireMsg(
  chatId: string,
  wm: WireMsg,
  selfId: string,
  people: Record<string, Person>,
  allLoaded: WireMsg[],
): Message {
  const senderId = wm.from_me ? selfId : wm.sender_id;
  if (!wm.from_me && wm.sender_name && !people[wm.sender_id]) {
    people[wm.sender_id] = { id: wm.sender_id, name: wm.sender_name };
  }

  let replyToSnapshot: Message['replyToSnapshot'];
  if (wm.reply_to) {
    const target = allLoaded.find((m) => m.id === wm.reply_to);
    if (target) {
      const targetContent = mapWireMsgContent(target);
      replyToSnapshot = {
        senderId: target.from_me ? selfId : target.sender_id,
        text: targetContent.text,
      };
    }
  }

  const seenBy = wm.seen_by.map((name) => {
    const found = Object.values(people).find((p) => p.name === name);
    return found ? found.id : name;
  });

  const content = mapWireMsgContent(wm);

  return {
    id: wm.id,
    chatId,
    senderId,
    timestamp: wm.ts_ms,
    text: content.text,
    status: wm.delivery,
    error: wm.error,
    editedAt: wm.edited ? wm.ts_ms : undefined,
    unsent: content.unsent,
    undecryptable: content.undecryptable,
    replyToId: wm.reply_to,
    replyToSnapshot,
    reactions: groupReactions(wm.reactions, selfId),
    seenBy,
  };
}

/** Marks a row the browser made itself; the core's own ids start `local:`. */
export const WEB_ID_PREFIX = 'web:';

/**
 * A refused send may leave nothing in the core. Its failed row stays in the page,
 * unless the core kept a failed copy of its own, so the text is not lost.
 */
function keepRefused(
  prev: Message[],
  page: Message[],
  selfId: string,
): Message[] {
  const known = new Set(prev.map((m) => m.id));
  const copies = page.filter(
    (m) => m.senderId === selfId && m.status === 'failed' && !known.has(m.id),
  );
  const kept = prev.filter((m) => {
    if (!m.id.startsWith(WEB_ID_PREFIX) || m.status !== 'failed') return false;
    const i = copies.findIndex((c) => c.text === m.text.trim());
    if (i < 0) return true;
    copies.splice(i, 1);
    return false;
  });
  if (kept.length === 0) return page;
  return [...page, ...kept].sort((a, b) => a.timestamp - b.timestamp);
}

export function pushError(
  errors: BackendErrorEntry[],
  entry: BackendErrorEntry,
): BackendErrorEntry[] {
  const next = [...errors, entry];
  if (next.length > MAX_ERRORS) {
    return next.slice(next.length - MAX_ERRORS);
  }
  return next;
}

export function applyServerMsg(
  state: BridgeState,
  msg: ServerMsg,
  now = Date.now(),
): BridgeState {
  switch (msg.type) {
    case 'snapshot': {
      const selfId = msg.self_id || 'me';
      let people: Record<string, Person> = {
        [selfId]: { id: selfId, name: 'you', isSelf: true },
      };
      const chats: Chat[] = msg.chats.map((wc) => {
        people = mergeParticipants(people, selfId, wc.participants);
        const prev = state.chats.find((c) => c.id === wc.id);
        return mapWireChat(wc, prev);
      });
      const validIds = new Set(chats.map((c) => c.id));
      const messagesByChat: Record<string, Message[]> = {};
      for (const [cid, list] of Object.entries(state.messagesByChat)) {
        if (validIds.has(cid)) messagesByChat[cid] = list;
      }
      return {
        ...state,
        selfId,
        people,
        chats,
        messagesByChat,
        pins: [...msg.pins],
        hasMoreChats: msg.has_more_chats,
        wireConnection: msg.connection,
        connectionState: mapWireConn(msg.connection),
        linkNote: msg.connection === 'connected' ? state.linkNote : null,
      };
    }

    case 'chat': {
      const people = mergeParticipants(
        state.people,
        state.selfId,
        msg.chat.participants,
      );
      const prev = state.chats.find((c) => c.id === msg.chat.id);
      const mapped = mapWireChat(msg.chat, prev);
      const exists = Boolean(prev);
      const chats = exists
        ? state.chats.map((c) => (c.id === msg.chat.id ? mapped : c))
        : [...state.chats, mapped];
      const pins = mapped.pinned
        ? state.pins.includes(mapped.id)
          ? state.pins
          : [...state.pins, mapped.id]
        : state.pins.filter((id) => id !== mapped.id);
      return { ...state, people, chats, pins };
    }

    case 'chat_removed': {
      const messagesByChat = { ...state.messagesByChat };
      delete messagesByChat[msg.chat];
      return {
        ...state,
        chats: state.chats.filter((c) => c.id !== msg.chat),
        pins: state.pins.filter((id) => id !== msg.chat),
        messagesByChat,
      };
    }

    case 'messages': {
      const people = { ...state.people };
      const mapped = msg.messages.map((wm) =>
        mapWireMsg(msg.chat, wm, state.selfId, people, msg.messages),
      );
      const merged = keepRefused(
        state.messagesByChat[msg.chat] ?? [],
        mapped,
        state.selfId,
      );
      const chats = state.chats.map((c) =>
        c.id === msg.chat
          ? { ...c, hasOlderMessages: !msg.reached_start }
          : c,
      );
      return {
        ...state,
        people,
        chats,
        messagesByChat: {
          ...state.messagesByChat,
          [msg.chat]: merged,
        },
      };
    }

    case 'incoming': {
      const people = { ...state.people };
      const incoming = mapWireMsg(
        msg.chat,
        msg.message,
        state.selfId,
        people,
        [msg.message],
      );
      const existing = state.messagesByChat[msg.chat] ?? [];
      let deduped: Message[];
      if (existing.some((m) => m.id === incoming.id)) {
        deduped = existing.map((m) => (m.id === incoming.id ? incoming : m));
      } else {
        // Late deliveries (offline backlog, a retried decrypt, another group member's slow
        // device) go where their time puts them, not under newer messages.
        let at = existing.length;
        while (at > 0 && existing[at - 1].timestamp > incoming.timestamp) at -= 1;
        deduped = [...existing.slice(0, at), incoming, ...existing.slice(at)];
      }
      const chats = state.chats.map((c) =>
        c.id === msg.chat
          ? {
              ...c,
              lastActivityAt: Math.max(c.lastActivityAt, incoming.timestamp),
            }
          : c,
      );
      return {
        ...state,
        people,
        chats,
        messagesByChat: {
          ...state.messagesByChat,
          [msg.chat]: deduped,
        },
      };
    }

    case 'typing': {
      const typingUserIds = msg.names.map((name) => {
        const found = Object.values(state.people).find((p) => p.name === name);
        return found ? found.id : name;
      });
      const chats = state.chats.map((c) =>
        c.id === msg.chat ? { ...c, typingUserIds } : c,
      );
      return { ...state, chats };
    }

    case 'status': {
      const text = msg.text && msg.text.length > 0 ? msg.text : undefined;
      const isConnected = msg.connection === 'connected';
      const linkNote = isConnected && text ? text : null;
      const lastErrors = isConnected
        ? msg.code
          ? pushError(state.lastErrors, {
              ts: now,
              code: msg.code,
              text: text ?? msg.code,
            })
          : state.lastErrors
        : text
          ? pushError(state.lastErrors, {
              ts: now,
              code: msg.code,
              text,
            })
          : msg.code
            ? pushError(state.lastErrors, {
                ts: now,
                code: msg.code,
                text: msg.code,
              })
            : state.lastErrors;
      return {
        ...state,
        wireConnection: msg.connection,
        connectionState: mapWireConn(msg.connection),
        statusCode: msg.code,
        statusText: text,
        linkNote,
        lastErrors,
      };
    }

    case 'error': {
      const lastErrors = pushError(state.lastErrors, {
        ts: now,
        code: msg.code,
        text: msg.text,
        chat: msg.chat,
        local: msg.local,
      });
      let messagesByChat = state.messagesByChat;
      const list = msg.chat ? state.messagesByChat[msg.chat] : undefined;
      if (msg.chat && list) {
        // A refused send names its row. A later send failure names none: it is
        // the newest one still sending. Other refusals concern no row.
        let at = -1;
        if (msg.local) {
          at = list.findIndex((m) => m.id === msg.local);
        } else if (msg.code === 'send_failed') {
          at = list.map((m) => m.status).lastIndexOf('sending');
        }
        if (at >= 0) {
          const nextList = [...list];
          nextList[at] = { ...nextList[at], status: 'failed', error: msg.text };
          messagesByChat = { ...messagesByChat, [msg.chat]: nextList };
        }
      }
      return {
        ...state,
        lastErrors,
        messagesByChat,
      };
    }

    case 'replaced': {
      return {
        ...state,
        replaced: true,
        wireConnection: 'offline',
        connectionState: 'disconnected',
        statusText: 'replaced',
        linkNote: null,
        lastErrors: pushError(state.lastErrors, {
          ts: now,
          code: 'offline',
          text: 'Replaced by another tab',
        }),
      };
    }
  }
}
