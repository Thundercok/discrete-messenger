import { describe, expect, it } from 'vitest';
import {
  applyServerMsg,
  E2EE_UNCONFIRMED_REASON,
  emptyBridgeState,
  KEY_CHANGED_TEXT,
  mapWireChat,
  UNDECRYPTABLE_TEXT,
  UNSENT_TEXT,
  type WireChat,
  type WireMsg,
} from './wire';

function makeWireChat(overrides: Partial<WireChat>): WireChat {
  return {
    id: 'chat-1',
    title: 'Test',
    is_group: false,
    participants: [{ id: 'p1', name: 'Lan' }],
    last_activity_ms: 1700000000000,
    unread: 0,
    muted_until_ms: 0,
    e2ee: false,
    can_send: true,
    pinned: false,
    ...overrides,
  };
}

function makeWireMsg(overrides: Partial<WireMsg> = {}): WireMsg {
  return {
    id: 'm1',
    sender_id: 'p1',
    sender_name: 'Lan',
    from_me: false,
    ts_ms: 1700000000000,
    kind: 'text',
    text: 'hello',
    delivery: 'sent',
    edited: false,
    reactions: [],
    seen_by: [],
    ...overrides,
  };
}

describe('mapWireChat', () => {
  it('e2ee true + can_send true -> e2ee true, e2eeReadOnly false, no reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: true, can_send: true }));
    expect(chat.e2ee).toBe(true);
    expect(chat.e2eeReadOnly).toBe(false);
    expect(chat.e2eeReason).toBeUndefined();
  });

  it('e2ee true + can_send false -> e2eeReadOnly true with encrypted reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: true, can_send: false }));
    expect(chat.e2ee).toBe(true);
    expect(chat.e2eeReadOnly).toBe(true);
    expect(chat.e2eeReason).toBe(E2EE_UNCONFIRMED_REASON);
  });

  it('e2ee false + can_send false -> e2eeReadOnly true with read-only reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: false, can_send: false }));
    expect(chat.e2ee).toBe(false);
    expect(chat.e2eeReadOnly).toBe(true);
    expect(chat.e2eeReason).toBe('This chat is read-only.');
  });

  it('e2ee false + can_send true -> e2eeReadOnly false, no reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: false, can_send: true }));
    expect(chat.e2ee).toBe(false);
    expect(chat.e2eeReadOnly).toBe(false);
    expect(chat.e2eeReason).toBeUndefined();
  });
});

describe('E2EE wire updates', () => {
  it('chat frame flipping can_send to true unlocks composer immediately', () => {
    let s = applyServerMsg(emptyBridgeState(), {
      type: 'snapshot',
      self_id: 'me',
      chats: [makeWireChat({ id: 'c1', e2ee: true, can_send: false })],
      pins: [],
      connection: 'connected',
      has_more_chats: false,
    });
    expect(s.chats[0].e2eeReadOnly).toBe(true);
    expect(s.chats[0].e2eeReason).toBe(E2EE_UNCONFIRMED_REASON);

    s = applyServerMsg(s, {
      type: 'chat',
      chat: makeWireChat({ id: 'c1', e2ee: true, can_send: true }),
    });
    expect(s.chats[0].e2ee).toBe(true);
    expect(s.chats[0].e2eeReadOnly).toBe(false);
    expect(s.chats[0].e2eeReason).toBeUndefined();
  });

  it('connected status text sets linkNote and clears when a status frame has no text', () => {
    let s = applyServerMsg(emptyBridgeState(), {
      type: 'status',
      connection: 'connected',
      text: 'Encrypted chats syncing…',
    });
    expect(s.linkNote).toBe('Encrypted chats syncing…');
    expect(s.lastErrors).toHaveLength(0);

    s = applyServerMsg(s, {
      type: 'status',
      connection: 'connected',
    });
    expect(s.linkNote).toBeNull();
    expect(s.statusText).toBeUndefined();
  });

  it('maps unsupported [undecryptable] and [unsent] placeholders cleanly', () => {
    const s = applyServerMsg(emptyBridgeState(), {
      type: 'messages',
      chat: 'c1',
      messages: [
        makeWireMsg({ id: 'm1', kind: 'unsupported', text: '[undecryptable]' }),
        makeWireMsg({ id: 'm2', kind: 'unsupported', text: '[unsent]' }),
        makeWireMsg({ id: 'm3', kind: 'unsupported', text: '[poll]' }),
      ],
      reached_start: true,
    });
    const list = s.messagesByChat['c1'];
    expect(list[0]).toMatchObject({
      id: 'm1',
      text: UNDECRYPTABLE_TEXT,
      undecryptable: true,
    });
    expect(list[1]).toMatchObject({
      id: 'm2',
      text: UNSENT_TEXT,
      unsent: true,
    });
    expect(list[2]).toMatchObject({
      id: 'm3',
      text: '[poll]',
    });
    expect(list[2].undecryptable).toBeUndefined();
    expect(list[2].unsent).toBeUndefined();
  });

  it("maps a contact's key change notice to readable text", () => {
    const s = applyServerMsg(emptyBridgeState(), {
      type: 'incoming',
      chat: 'c1',
      message: makeWireMsg({ id: 'm1~key', kind: 'unsupported', text: '[key_changed]' }),
    });
    const notice = s.messagesByChat['c1'][0];
    expect(notice.text).toBe(KEY_CHANGED_TEXT);
    expect(notice.undecryptable).toBeUndefined();
  });

  it('an incoming message with the id of an undecryptable placeholder replaces it', () => {
    let s = applyServerMsg(emptyBridgeState(), {
      type: 'snapshot',
      self_id: 'me',
      chats: [makeWireChat({ id: 'c1', e2ee: true, can_send: true })],
      pins: [],
      connection: 'connected',
      has_more_chats: false,
    });
    s = applyServerMsg(s, {
      type: 'messages',
      chat: 'c1',
      messages: [
        makeWireMsg({ id: 'm1', kind: 'unsupported', text: '[undecryptable]' }),
      ],
      reached_start: true,
    });
    expect(s.messagesByChat['c1']).toHaveLength(1);
    expect(s.messagesByChat['c1'][0].undecryptable).toBe(true);
    expect(s.messagesByChat['c1'][0].text).toBe(UNDECRYPTABLE_TEXT);

    s = applyServerMsg(s, {
      type: 'incoming',
      chat: 'c1',
      message: makeWireMsg({ id: 'm1', kind: 'text', text: 'Finally decrypted!' }),
    });
    expect(s.messagesByChat['c1']).toHaveLength(1);
    expect(s.messagesByChat['c1'][0].id).toBe('m1');
    expect(s.messagesByChat['c1'][0].text).toBe('Finally decrypted!');
    expect(s.messagesByChat['c1'][0].undecryptable).toBeUndefined();
  });

  it('error frame with local records local id and marks row failed with exact text', () => {
    const s0 = {
      ...emptyBridgeState(),
      messagesByChat: {
        c1: [
          {
            id: 'web:9',
            chatId: 'c1',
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
      code: 'refused',
      text: 'Encrypted chat not ready',
      chat: 'c1',
      local: 'web:9',
    });
    expect(s1.messagesByChat['c1'][0]).toMatchObject({
      status: 'failed',
      error: 'Encrypted chat not ready',
    });
    expect(s1.lastErrors.at(-1)).toMatchObject({
      code: 'refused',
      text: 'Encrypted chat not ready',
      local: 'web:9',
    });
  });
});
