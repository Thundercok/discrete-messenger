import { describe, expect, it } from 'vitest';
import { mapWireChat, type WireChat } from './wire';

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

describe('mapWireChat', () => {
  it('e2ee true + can_send true -> e2eeReadOnly false, no reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: true, can_send: true }));
    expect(chat.e2eeReadOnly).toBe(false);
    expect(chat.e2eeReason).toBeUndefined();
  });

  it('e2ee true + can_send false -> e2eeReadOnly true with encrypted reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: true, can_send: false }));
    expect(chat.e2eeReadOnly).toBe(true);
    expect(chat.e2eeReason).toBe(
      "Encrypted chat. Sending here isn't set up yet.",
    );
  });

  it('e2ee false + can_send false -> e2eeReadOnly true with read-only reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: false, can_send: false }));
    expect(chat.e2eeReadOnly).toBe(true);
    expect(chat.e2eeReason).toBe('This chat is read-only.');
  });

  it('e2ee false + can_send true -> e2eeReadOnly false, no reason', () => {
    const chat = mapWireChat(makeWireChat({ e2ee: false, can_send: true }));
    expect(chat.e2eeReadOnly).toBe(false);
    expect(chat.e2eeReason).toBeUndefined();
  });
});
