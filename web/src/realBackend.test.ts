import { describe, expect, it, vi } from 'vitest';
import { applyServerMsg, emptyBridgeState, type WireMsg } from './wire';
import {
  KEY_REFUSED_CLOSE,
  KEY_STORAGE_KEY,
  NO_KEY_ERROR,
  RealBackend,
  STALE_KEY_ERROR,
  resolveKey,
  type SocketLike,
} from './realBackend';

function makeFakeSocket() {
  const sent: string[] = [];
  let closed = false;
  const socket: SocketLike = {
    readyState: 0,
    send(data: string) {
      sent.push(data);
    },
    close() {
      closed = true;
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
    isClosed: () => closed,
    open() {
      (socket as { readyState: number }).readyState = 1;
      socket.onopen?.();
    },
    receive(obj: unknown) {
      socket.onmessage?.({ data: JSON.stringify(obj) });
    },
    drop(code?: number) {
      (socket as { readyState: number }).readyState = 3;
      socket.onclose?.(code === undefined ? undefined : { code });
    },
  };
}

function makeMemoryStorage() {
  const map = new Map<string, string>();
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => {
      map.set(k, v);
    },
    map,
  };
}

describe('applyServerMsg', () => {
  it('snapshot_fills_state', () => {
    const s = applyServerMsg(emptyBridgeState(), {
      type: 'snapshot',
      self_id: 'me1',
      chats: [
        {
          id: 'messenger:1',
          title: 'Lan',
          is_group: false,
          participants: [{ id: 'p1', name: 'Lan' }],
          last_activity_ms: 1000,
          unread: 2,
          muted_until_ms: 0,
          e2ee: false,
          can_send: true,
          pinned: true,
        },
      ],
      pins: ['messenger:1'],
      connection: 'connected',
      has_more_chats: true,
    });

    expect(s.selfId).toBe('me1');
    expect(s.connectionState).toBe('connected');
    expect(s.hasMoreChats).toBe(true);
    expect(s.pins).toEqual(['messenger:1']);
    expect(s.chats).toHaveLength(1);
    expect(s.chats[0].name).toBe('Lan');
    expect(s.chats[0].pinned).toBe(true);
    expect(s.people['p1']?.name).toBe('Lan');
  });

  it('messages_replace_the_chat_list', () => {
    let s = applyServerMsg(emptyBridgeState(), {
      type: 'snapshot',
      self_id: 'me1',
      chats: [
        {
          id: 'messenger:1',
          title: 'Lan',
          is_group: false,
          participants: [{ id: 'p1', name: 'Lan' }],
          last_activity_ms: 1000,
          unread: 0,
          muted_until_ms: 0,
          e2ee: false,
          can_send: true,
          pinned: false,
        },
      ],
      pins: [],
      connection: 'connected',
      has_more_chats: false,
    });
    const m1: WireMsg = {
      id: 'm1',
      sender_id: 'p1',
      sender_name: 'Lan',
      from_me: false,
      ts_ms: 100,
      kind: 'text',
      text: 'first',
      delivery: 'sent',
      edited: false,
      reactions: [{ who: 'direct:me', emoji: '👍' }],
      seen_by: ['Lan'],
    };
    s = applyServerMsg(s, {
      type: 'messages',
      chat: 'messenger:1',
      messages: [m1],
      reached_start: true,
    });
    expect(s.messagesByChat['messenger:1']).toHaveLength(1);
    expect(s.messagesByChat['messenger:1'][0].reactions).toEqual([
      { emoji: '👍', userIds: ['me1'] },
    ]);
    expect(s.messagesByChat['messenger:1'][0].seenBy).toEqual(['p1']);
    expect(s.chats[0].hasOlderMessages).toBe(false);

    s = applyServerMsg(s, {
      type: 'messages',
      chat: 'messenger:1',
      messages: [{ ...m1, id: 'm2', text: 'replaced' }],
      reached_start: false,
    });
    expect(s.messagesByChat['messenger:1'].map((m) => m.id)).toEqual(['m2']);
    expect(s.chats[0].hasOlderMessages).toBe(true);
  });

  it('pending_send_shows_sending_then_sent', async () => {
    const fake = makeFakeSocket();
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'abc123');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => fake.socket,
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    fake.open();
    // Hello must contain exactly type and key.
    expect(JSON.parse(fake.sent[0])).toEqual({ type: 'hello', key: 'abc123' });

    await backend.sendMessage('messenger:1', 'hello world');
    expect(backend.getSnapshot().messagesByChat['messenger:1'][0].status).toBe(
      'sending',
    );
    const sendFrame = JSON.parse(fake.sent[1]);
    expect(sendFrame.type).toBe('send');
    expect(typeof sendFrame.local).toBe('string');

    fake.receive({
      type: 'messages',
      chat: 'messenger:1',
      messages: [
        {
          id: 'srv1',
          sender_id: 'me',
          sender_name: 'you',
          from_me: true,
          ts_ms: 200,
          kind: 'text',
          text: 'hello world',
          delivery: 'sent',
          edited: false,
          reactions: [],
          seen_by: [],
        },
      ],
      reached_start: true,
    });
    expect(backend.getSnapshot().messagesByChat['messenger:1'][0].status).toBe(
      'sent',
    );
    backend.dispose();
  });

  it('error_with_chat_marks_failed_send', () => {
    const s0 = {
      ...emptyBridgeState(),
      messagesByChat: {
        'messenger:1': [
          {
            id: 'local:1',
            chatId: 'messenger:1',
            senderId: 'me',
            timestamp: 100,
            text: 'hi',
            status: 'sending' as const,
            reactions: [],
            seenBy: [],
          },
        ],
      },
    };
    const s1 = applyServerMsg(s0, {
      type: 'error',
      code: 'send_failed',
      text: 'rate limited',
      chat: 'messenger:1',
    });
    expect(s1.messagesByChat['messenger:1'][0].status).toBe('failed');
    expect(s1.messagesByChat['messenger:1'][0].error).toBe('rate limited');
  });

  it('replaced_stops_reconnecting', () => {
    vi.useFakeTimers();
    const sockets: ReturnType<typeof makeFakeSocket>[] = [];
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'secret');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => {
        const s = makeFakeSocket();
        sockets.push(s);
        return s.socket;
      },
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    sockets[0].open();
    sockets[0].receive({ type: 'replaced' });
    sockets[0].drop();
    expect(backend.getSnapshot().replaced).toBe(true);
    vi.advanceTimersByTime(60_000);
    expect(sockets).toHaveLength(1);
    backend.dispose();
    vi.useRealTimers();
  });

  it('a_refused_key_stops_reconnecting_and_asks_for_the_new_link', () => {
    vi.useFakeTimers();
    const sockets: ReturnType<typeof makeFakeSocket>[] = [];
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'from-an-earlier-start');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => {
        const s = makeFakeSocket();
        sockets.push(s);
        return s.socket;
      },
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    // An ordinary drop is retried…
    sockets[0].open();
    sockets[0].drop();
    vi.advanceTimersByTime(1_000);
    expect(sockets).toHaveLength(2);
    // …a refused key is not: the bridge was restarted with a new one.
    sockets[1].open();
    sockets[1].drop(KEY_REFUSED_CLOSE);
    vi.advanceTimersByTime(60_000);
    expect(sockets).toHaveLength(2);
    const snap = backend.getSnapshot();
    expect(snap.connectionState).toBe('signed_out');
    expect(snap.statusText).toBe(STALE_KEY_ERROR);
    expect(backend.hasKey()).toBe(false);
    expect(storage.getItem(KEY_STORAGE_KEY)).toBe('');
    // A reload of this tab does not try the old key again.
    const again = new RealBackend({
      createSocket: () => {
        throw new Error('must not connect');
      },
      keyEnv: { hash: '', search: '', pathname: '/', storage, replaceState: () => {} },
    });
    expect(again.getSnapshot().statusText).toBe(NO_KEY_ERROR);
    void backend.reconnect();
    vi.advanceTimersByTime(60_000);
    expect(sockets).toHaveLength(2);
    backend.dispose();
    again.dispose();
    vi.useRealTimers();
  });

  it('key_from_hash_moves_to_sessionStorage_and_hash_is_cleared', () => {
    const storage = makeMemoryStorage();
    const replaceState = vi.fn();
    const res = resolveKey({
      hash: '#k=deadbeef',
      search: '?x=1',
      pathname: '/',
      storage,
      replaceState,
    });
    expect(res).toEqual({ key: 'deadbeef', hadKeyInUrl: true });
    expect(storage.getItem(KEY_STORAGE_KEY)).toBe('deadbeef');
    expect(replaceState).toHaveBeenCalledWith('/?x=1');
  });

  it('no_key_shows_signed_out', () => {
    const storage = makeMemoryStorage();
    const backend = new RealBackend({
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    const snap = backend.getSnapshot();
    expect(snap.connectionState).toBe('signed_out');
    expect(snap.statusCode).toBe('bad_request');
    expect(snap.statusText).toBe(NO_KEY_ERROR);
    backend.dispose();
  });

  it('login_and_logout_send_wire_commands', () => {
    const fake = makeFakeSocket();
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'secret');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => fake.socket,
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    fake.open();
    expect(backend.login()).toBe(true);
    expect(JSON.parse(fake.sent[1])).toEqual({ type: 'login' });
    expect(backend.logout()).toBe(true);
    expect(JSON.parse(fake.sent[2])).toEqual({ type: 'logout' });
    backend.dispose();
  });

  it('setupEncryption_and_setTyping_send_wire_commands', () => {
    const fake = makeFakeSocket();
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'secret');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => fake.socket,
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    fake.open();
    expect(backend.setupEncryption()).toBe(true);
    expect(JSON.parse(fake.sent[1])).toEqual({ type: 'setup_encryption' });
    expect(backend.setTyping('messenger:1', true)).toBe(true);
    expect(JSON.parse(fake.sent[2])).toEqual({
      type: 'typing',
      chat: 'messenger:1',
      typing: true,
    });
    expect(backend.setTyping('messenger:1', false)).toBe(true);
    expect(JSON.parse(fake.sent[3])).toEqual({
      type: 'typing',
      chat: 'messenger:1',
      typing: false,
    });
    backend.dispose();
  });

  it('failed_logout_keeps_user_signed_in_until_signed_out_status', () => {
    const fake = makeFakeSocket();
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'secret');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => fake.socket,
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    fake.open();
    fake.receive({
      type: 'snapshot',
      self_id: 'me',
      chats: [
        {
          id: 'messenger:1',
          title: 'Lan',
          is_group: false,
          participants: [{ id: 'p1', name: 'Lan' }],
          last_activity_ms: 1000,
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
    backend.openChat('messenger:1');
    expect(backend.logout()).toBe(true);

    fake.receive({
      type: 'error',
      code: 'action_failed',
      text: 'Unlink timed out; try again.',
    });
    const snap = backend.getSnapshot();
    expect(snap.connectionState).toBe('connected');
    expect(snap.lastErrors?.at(-1)).toMatchObject({
      code: 'action_failed',
      text: 'Unlink timed out; try again.',
    });
    backend.dispose();
  });
});

describe('refused send', () => {
  const sending = (id: string, text: string) => ({
    id,
    chatId: 'messenger:1',
    senderId: 'me',
    timestamp: 100,
    text,
    status: 'sending' as const,
    reactions: [],
    seenBy: [],
  });
  const state = () => ({
    ...emptyBridgeState(),
    messagesByChat: {
      'messenger:1': [sending('web:1', 'one'), sending('web:2', 'two')],
    },
  });
  const refusal = {
    type: 'error' as const,
    code: 'refused' as const,
    text: 'no',
    chat: 'messenger:1',
  };

  it('a_refusal_of_something_else_fails_no_pending_row', () => {
    const s = applyServerMsg(state(), refusal);
    expect(s.messagesByChat['messenger:1'].map((m) => m.status)).toEqual([
      'sending',
      'sending',
    ]);
  });

  it('the_refused_row_is_the_one_named_and_it_survives_the_next_page', () => {
    let s = applyServerMsg(state(), { ...refusal, local: 'web:1' });
    expect(s.messagesByChat['messenger:1'].map((m) => m.status)).toEqual([
      'failed',
      'sending',
    ]);
    s = applyServerMsg(s, {
      type: 'messages',
      chat: 'messenger:1',
      messages: [],
      reached_start: true,
    });
    expect(s.messagesByChat['messenger:1']).toMatchObject([
      { id: 'web:1', text: 'one', status: 'failed' },
    ]);
  });

  it('a_failed_copy_kept_by_the_core_is_not_doubled', () => {
    let s = applyServerMsg(state(), { ...refusal, local: 'web:1' });
    s = applyServerMsg(s, {
      type: 'messages',
      chat: 'messenger:1',
      messages: [
        {
          id: 'local:7',
          sender_id: 'me',
          sender_name: '',
          from_me: true,
          ts_ms: 101,
          kind: 'text',
          text: 'one',
          delivery: 'failed',
          edited: false,
          reactions: [],
          seen_by: [],
        },
      ],
      reached_start: true,
    });
    expect(s.messagesByChat['messenger:1'].map((m) => m.id)).toEqual([
      'local:7',
    ]);
  });

  it('retrying_a_refused_row_sends_its_text_again', async () => {
    const fake = makeFakeSocket();
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'secret');
    const backend = new RealBackend({
      wsUrl: 'ws://127.0.0.1:47913/ws',
      createSocket: () => fake.socket,
      keyEnv: {
        hash: '',
        search: '',
        pathname: '/',
        storage,
        replaceState: () => {},
      },
    });
    fake.open();
    const first = await backend.sendMessage('messenger:1', 'hello');
    fake.receive({ ...refusal, local: first.id });
    await backend.retryMessage('messenger:1', first.id);
    expect(JSON.parse(fake.sent[2])).toMatchObject({
      type: 'send',
      text: 'hello',
    });
    expect(
      backend.getSnapshot().messagesByChat['messenger:1'],
    ).toMatchObject([{ text: 'hello', status: 'sending' }]);
    backend.dispose();
  });
});

describe('a message too long for the connector', () => {
  it('fails at once with its size instead of being sent', async () => {
    const fake = makeFakeSocket();
    const storage = makeMemoryStorage();
    storage.setItem(KEY_STORAGE_KEY, 'abc123');
    const backend = new RealBackend({
      createSocket: () => fake.socket,
      keyEnv: { hash: '', search: '', pathname: '/', storage, replaceState: () => {} },
    });
    fake.open();
    // 400k "ở" is 1.2 MB: over the connector's 1 MiB command line (a frame over the
    // bridge's 4 MiB would even close the socket, and the row would vanish on reconnect).
    const long = 'ở'.repeat(400_000);
    const row = await backend.sendMessage('messenger:1', long);
    expect(row.status).toBe('failed');
    expect(row.error ?? '').toMatch(/too long/);
    expect(backend.getSnapshot().messagesByChat['messenger:1'][0].status).toBe('failed');
    backend.editMessage('messenger:1', 'srv1', long);
    expect(fake.sent).toHaveLength(1); // the hello only
    const errors = backend.getSnapshot().lastErrors ?? [];
    expect(errors[errors.length - 1].text).toMatch(/too long/);

    await backend.sendMessage('messenger:1', 'ở'.repeat(1000));
    expect(fake.sent).toHaveLength(2);
    backend.dispose();
  });
});
