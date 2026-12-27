// Message ordering, duplicate delivery and text handling in the web client's state.
// Runs under `npm test` (vitest) and `bun test`.
import { describe, expect, it } from 'vitest';
import { applyServerMsg, emptyBridgeState, UNDECRYPTABLE_TEXT, type WireMsg } from './wire';
import { KEY_STORAGE_KEY, RealBackend, type SocketLike } from './realBackend';

const CHAT = 'messenger:1';

function wm(id: string, ts_ms: number, overrides: Partial<WireMsg> = {}): WireMsg {
  return {
    id,
    sender_id: 'p1',
    sender_name: 'Lan',
    from_me: false,
    ts_ms,
    kind: 'text',
    text: `text ${id}`,
    delivery: 'sent',
    edited: false,
    reactions: [],
    seen_by: [],
    ...overrides,
  };
}

function withSnapshot() {
  return applyServerMsg(emptyBridgeState(), {
    type: 'snapshot',
    self_id: 'me',
    chats: [
      {
        id: CHAT,
        title: 'Lan',
        is_group: false,
        participants: [{ id: 'p1', name: 'Lan' }],
        last_activity_ms: 3000,
        unread: 0,
        muted_until_ms: 0,
        e2ee: true,
        can_send: true,
        pinned: false,
      },
    ],
    pins: [],
    connection: 'connected',
    has_more_chats: false,
  });
}

function fakeSocket() {
  const sent: string[] = [];
  const socket: SocketLike = {
    readyState: 0,
    send(data: string) {
      sent.push(data);
    },
    close() {
      (socket as { readyState: number }).readyState = 3;
      socket.onclose?.();
    },
    onopen: null,
    onmessage: null,
    onclose: null,
    onerror: null,
  };
  return {
    socket,
    sent,
    open() {
      (socket as { readyState: number }).readyState = 1;
      socket.onopen?.();
    },
    receive(obj: unknown) {
      socket.onmessage?.({ data: JSON.stringify(obj) });
    },
  };
}

function backendWithKey() {
  const fake = fakeSocket();
  const map = new Map<string, string>([[KEY_STORAGE_KEY, 'k']]);
  const backend = new RealBackend({
    createSocket: () => fake.socket,
    keyEnv: {
      hash: '',
      search: '',
      pathname: '/',
      storage: { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => void map.set(k, v) },
      replaceState: () => {},
    },
  });
  fake.open();
  return { fake, backend };
}

describe('incoming ordering (DM-07)', () => {
  it('an incoming message older than the newest shown is placed by its time, not at the end', () => {
    let s = withSnapshot();
    s = applyServerMsg(s, {
      type: 'messages',
      chat: CHAT,
      messages: [wm('a', 1000), wm('c', 3000)],
      reached_start: true,
    });
    // A group member's message that the server delivers late (offline backlog, retry receipt).
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('b', 2000) });
    expect(s.messagesByChat[CHAT].map((m) => m.id)).toEqual(['a', 'b', 'c']);
  });

  it('a newer incoming message still goes last', () => {
    let s = withSnapshot();
    s = applyServerMsg(s, {
      type: 'messages',
      chat: CHAT,
      messages: [wm('a', 1000)],
      reached_start: true,
    });
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('b', 2000) });
    expect(s.messagesByChat[CHAT].map((m) => m.id)).toEqual(['a', 'b']);
  });

  it('two messages with the same time keep arrival order', () => {
    let s = withSnapshot();
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('x', 5000) });
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('y', 5000) });
    expect(s.messagesByChat[CHAT].map((m) => m.id)).toEqual(['x', 'y']);
  });
});

describe('duplicate delivery (DM-08, web half)', () => {
  it('the same incoming frame twice keeps one row', () => {
    let s = withSnapshot();
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('m1', 1000) });
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('m1', 1000) });
    expect(s.messagesByChat[CHAT]).toHaveLength(1);
  });

  it('the same incoming frame twice notifies once', () => {
    const { fake, backend } = backendWithKey();
    fake.receive({
      type: 'snapshot',
      self_id: 'me',
      chats: [
        {
          id: CHAT,
          title: 'Lan',
          is_group: false,
          participants: [{ id: 'p1', name: 'Lan' }],
          last_activity_ms: 0,
          unread: 0,
          muted_until_ms: 0,
          e2ee: true,
          can_send: true,
          pinned: false,
        },
      ],
      pins: [],
      connection: 'connected',
      has_more_chats: false,
    });
    const heard: string[] = [];
    backend.subscribeIncoming((m) => heard.push(m.id));
    // tui/src/web/state.rs:621-627 sends `newest_from_others` for every Incoming event, so
    // two arrivals in one poll produce two frames that both carry the newest message.
    fake.receive({ type: 'incoming', chat: CHAT, message: wm('m2', 2000) });
    fake.receive({ type: 'incoming', chat: CHAT, message: wm('m2', 2000) });
    expect(heard).toEqual(['m2']);
    backend.dispose();
  });
});

describe('message text is data, never markup or a status', () => {
  it('HTML in a message stays the literal text the sender typed', () => {
    let s = withSnapshot();
    const evil = '<img src=x onerror="alert(1)"><script>alert(2)</script>';
    s = applyServerMsg(s, { type: 'incoming', chat: CHAT, message: wm('h1', 1000, { text: evil }) });
    expect(s.messagesByChat[CHAT][0].text).toBe(evil);
  });

  it('a peer cannot fake an undecryptable or unsent row by typing the marker', () => {
    let s = withSnapshot();
    s = applyServerMsg(s, {
      type: 'incoming',
      chat: CHAT,
      message: wm('f1', 1000, { kind: 'text', text: '[undecryptable]' }),
    });
    s = applyServerMsg(s, {
      type: 'incoming',
      chat: CHAT,
      message: wm('f2', 1001, { kind: 'text', text: '[unsent]' }),
    });
    const [a, b] = s.messagesByChat[CHAT];
    expect(a.undecryptable).toBeFalsy();
    expect(a.text).toBe('[undecryptable]');
    expect(b.unsent).toBeFalsy();
  });

  it('the core placeholder kind is still recognised', () => {
    let s = withSnapshot();
    s = applyServerMsg(s, {
      type: 'incoming',
      chat: CHAT,
      message: wm('u1', 1000, { kind: 'unsupported', text: '[undecryptable]' }),
    });
    expect(s.messagesByChat[CHAT][0].undecryptable).toBe(true);
    expect(s.messagesByChat[CHAT][0].text).toBe(UNDECRYPTABLE_TEXT);
  });
});
