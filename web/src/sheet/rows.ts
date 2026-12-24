import type { Chat, Message } from '../backendTypes';
import { vietnameseIncludes } from '../utils/vietnameseSearch';
import type { SheetTabItem } from './SheetShell';

export interface Row {
  n: number;
  time: string;
  from: string;
  text: string;
  fullText: string;
  status: 'sending' | 'sent' | 'seen' | 'failed';
  edited: boolean;
  mine: boolean;
  muted?: boolean;
  reactions: Array<{ emoji: string; userIds: string[] }>;
  replyToRow?: number;
  id: string;
  error?: string;
}

function formatTime(ts: number): string {
  const d = new Date(ts);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

export function cellText(text: string): string {
  if (!text) return '';
  return text.replace(/\r?\n/g, ' ⏎ ');
}

export function formulaText(text: string): string {
  return text;
}

export function messageRows(
  msgs: Message[],
  label: (id: string) => string,
  selfId = 'me',
): Row[] {
  const rowById = new Map<string, number>();
  msgs.forEach((m, idx) => {
    rowById.set(m.id, idx + 2);
  });

  return msgs.map((m, idx) => {
    const n = idx + 2;
    const raw = m.unsent
      ? 'Message unsent'
      : m.text.length > 0
        ? m.text
        : m.attachment
          ? `[file] ${m.attachment.name}`
          : m.sticker
            ? `[sticker] ${m.sticker.label}`
            : m.sharedLink
              ? m.sharedLink.url
              : '';
    const status: Row['status'] =
      m.status === 'failed'
        ? 'failed'
        : m.status === 'sending'
          ? 'sending'
          : m.seenBy.length > 0
            ? 'seen'
            : 'sent';
    return {
      n,
      time: formatTime(m.timestamp),
      from: label(m.senderId),
      text: cellText(raw),
      fullText: formulaText(raw),
      status,
      edited: Boolean(m.editedAt),
      mine: m.senderId === selfId,
      muted: Boolean(m.unsent || m.undecryptable),
      reactions: m.reactions,
      replyToRow: m.replyToId ? rowById.get(m.replyToId) : undefined,
      id: m.id,
      error: m.error,
    };
  });
}

export function filterRows(rows: Row[], query: string): Row[] {
  const q = query.trim();
  if (!q) return rows;
  return rows.filter(
    (r) =>
      vietnameseIncludes(r.fullText, q) || vietnameseIncludes(r.from, q),
  );
}

export function sheetTabs(
  chats: Chat[],
  pins: string[],
  unread: Record<string, number>,
  hideNames: boolean,
  getLabel: (chat: Chat) => string = (c) => c.name || c.id,
): SheetTabItem[] {
  const pinSet = new Set(pins);
  const sorted = [...chats].sort((a, b) => {
    const ap = pinSet.has(a.id) || a.pinned;
    const bp = pinSet.has(b.id) || b.pinned;
    if (ap !== bp) return ap ? -1 : 1;
    return b.lastActivityAt - a.lastActivityAt;
  });

  return sorted.map((c, idx) => {
    const count = unread[c.id] ?? c.unreadCount;
    const base = hideNames ? `Sheet${idx + 1}` : getLabel(c);
    return {
      id: c.id,
      label: count > 0 ? `${base} (${count})` : base,
      bold: count > 0,
    };
  });
}
