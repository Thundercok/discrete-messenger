import { describe, expect, it } from 'vitest';
import type { Chat, Message } from '../backendTypes';
import {
  cellText,
  filterRows,
  formulaText,
  messageRows,
  sheetTabs,
} from './rows';

function msg(overrides: Partial<Message> & { id: string }): Message {
  return {
    chatId: 'c1',
    senderId: 'u1',
    timestamp: 1700000000000,
    text: 'hello',
    status: 'sent',
    reactions: [],
    seenBy: [],
    ...overrides,
  };
}

function chat(overrides: Partial<Chat> & { id: string }): Chat {
  return {
    kind: 'dm',
    name: overrides.id,
    memberIds: ['me', 'u1'],
    unreadCount: 0,
    pinned: false,
    mutedUntil: null,
    e2ee: false,
    typingUserIds: [],
    hasOlderMessages: false,
    lastActivityAt: 100,
    ...overrides,
  };
}

describe('rows', () => {
  it('rows_start_at_2_with_header', () => {
    const rows = messageRows([msg({ id: 'a' }), msg({ id: 'b' })], (id) => id);
    expect(rows.map((r) => r.n)).toEqual([2, 3]);
  });

  it('reply_points_to_loaded_row', () => {
    const rows = messageRows(
      [msg({ id: 'a' }), msg({ id: 'b', replyToId: 'a' })],
      (id) => id,
    );
    expect(rows[1].replyToRow).toBe(2);
  });

  it('seen_when_seen_by_non_empty', () => {
    const rows = messageRows(
      [
        msg({ id: 'a', seenBy: [] }),
        msg({ id: 'b', seenBy: ['u1'] }),
        msg({ id: 'c', status: 'sending', seenBy: ['u1'] }),
        msg({ id: 'd', status: 'failed' }),
      ],
      (id) => id,
    );
    expect(rows.map((r) => r.status)).toEqual([
      'sent',
      'seen',
      'sending',
      'failed',
    ]);
  });

  it('cellText_single_line_formulaText_full', () => {
    const viText = 'Chào bạn\nHôm nay tiến độ sao rồi?\nCảm ơn nhiều!';
    expect(cellText(viText)).not.toContain('\n');
    expect(cellText(viText)).toContain('⏎');
    expect(formulaText(viText)).toBe(viText);
  });

  it('tabs_pinned_first_then_recent', () => {
    const tabs = sheetTabs(
      [
        chat({ id: 'old', lastActivityAt: 10 }),
        chat({ id: 'new', lastActivityAt: 50 }),
        chat({ id: 'pin', lastActivityAt: 5 }),
      ],
      ['pin'],
      {},
      false,
    );
    expect(tabs.map((t) => t.id)).toEqual(['pin', 'new', 'old']);
  });

  it('unread_tab_bold_with_count', () => {
    const tabs = sheetTabs(
      [chat({ id: 'lan', name: 'Lan' })],
      [],
      { lan: 3 },
      false,
    );
    expect(tabs[0]).toEqual({ id: 'lan', label: 'Lan (3)', bold: true });
  });

  it('hideNames_gives_SheetN', () => {
    const tabs = sheetTabs(
      [
        chat({ id: 'a', name: 'Lan', lastActivityAt: 20 }),
        chat({ id: 'b', name: 'Minh', lastActivityAt: 10 }),
      ],
      [],
      {},
      true,
    );
    expect(tabs.map((t) => t.label)).toEqual(['Sheet1', 'Sheet2']);
  });

  it('filterRows_matches_vietnamese_without_accents', () => {
    const rows = messageRows(
      [
        msg({ id: 'a', text: 'Báo cáo tiến độ quý 1' }),
        msg({ id: 'b', text: 'Meeting at 3pm' }),
      ],
      (id) => id,
    );
    expect(filterRows(rows, 'tien do').map((r) => r.id)).toEqual(['a']);
    expect(filterRows(rows, '').map((r) => r.id)).toEqual(['a', 'b']);
  });

  it('unsent_and_undecryptable_rows_are_muted', () => {
    const rows = messageRows(
      [
        msg({ id: 'a', text: 'normal' }),
        msg({ id: 'b', text: 'old', unsent: true }),
        msg({
          id: 'c',
          text: "Waiting for this message… it appears when the sender's phone resends it",
          undecryptable: true,
        }),
      ],
      (id) => id,
    );
    expect(rows[0].muted).toBe(false);
    expect(rows[1].text).toBe('Message unsent');
    expect(rows[1].muted).toBe(true);
    expect(rows[2].text).toBe(
      "Waiting for this message… it appears when the sender's phone resends it",
    );
    expect(rows[2].muted).toBe(true);
  });

  it('e2ee_tabs_have_no_icon_or_extra_marker', () => {
    const tabs = sheetTabs(
      [chat({ id: 'e1', name: 'Duc', e2ee: true })],
      [],
      {},
      false,
    );
    expect(tabs[0]).toEqual({ id: 'e1', label: 'Duc', bold: false });
  });
});
