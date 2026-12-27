import type { Attachment, Message } from '../backend';

export type ParsedInput =
  | { kind: 'empty' }
  | { kind: 'escaped_text'; text: string }
  | { kind: 'text'; text: string }
  | { kind: 'command'; name: string; rest: string; raw: string };

export const KNOWN_COMMANDS = new Set([
  'reply',
  'react',
  'unreact',
  'edit',
  'unsend',
  'delete',
  'o',
  's',
  'link',
  'copy',
  'find',
  'mute',
  'unmute',
  'pin',
  'unpin',
  'older',
  'more',
  'retry',
  'reconnect',
  'status',
  'help',
]);

export function parseComposerInput(raw: string): ParsedInput {
  if (raw.trim().length === 0) {
    return { kind: 'empty' };
  }

  // "//" sends literal text starting with "/"
  if (raw.startsWith('//')) {
    return { kind: 'escaped_text', text: raw.slice(1) };
  }

  // Single leading "/" is always treated as a command (unknown commands are never sent)
  if (raw.startsWith('/')) {
    const trimmedStart = raw.slice(1);
    const spaceIdx = trimmedStart.search(/\s/);
    if (spaceIdx === -1) {
      return {
        kind: 'command',
        name: trimmedStart.toLowerCase(),
        rest: '',
        raw,
      };
    }
    return {
      kind: 'command',
      name: trimmedStart.slice(0, spaceIdx).toLowerCase(),
      rest: trimmedStart.slice(spaceIdx + 1).trim(),
      raw,
    };
  }

  return { kind: 'text', text: raw };
}

/**
 * Parses a positive 1-based integer index N (counting back from newest).
 */
export function parsePositiveIndex(token: string): number | null {
  if (!/^\d+$/.test(token)) return null;
  const n = Number(token);
  if (!Number.isSafeInteger(n) || n < 1) return null;
  return n;
}

/**
 * Resolves message N counting back from newest (1 = newest).
 */
export function resolveMessageFromEnd(
  messages: Message[],
  n: number,
): Message | null {
  const idx = messages.length - n;
  if (idx < 0 || idx >= messages.length) return null;
  return messages[idx];
}

/**
 * Returns the 1-based index from newest for a message in the list.
 */
export function getIndexFromNewest(messages: Message[], messageId: string): number {
  const idx = messages.findIndex((m) => m.id === messageId);
  if (idx === -1) return -1;
  return messages.length - idx;
}

export const MUTE_DURATIONS: Record<string, { ms: number; label: string }> = {
  '15m': { ms: 15 * 60_000, label: '15m' },
  '8h': { ms: 8 * 60 * 60_000, label: '8h' },
  '1d': { ms: 24 * 60 * 60_000, label: '1d' },
};

/**
 * `/mute`'s argument, as the TUI reads it: none or `forever` mutes until unmuted, else a
 * whole number of minutes, hours or days (`15m`, `1h`, `2d`) up to a year. Null: refused.
 */
export function parseMuteArg(arg: string): { ms: number | null; label: string } | null {
  const a = arg.trim().toLowerCase();
  if (a === '' || a === 'forever') return { ms: null, label: 'until you unmute' };
  const m = /^(\d+)([mhd])$/.exec(a);
  if (!m) return null;
  const unit = { m: 60_000, h: 3_600_000, d: 86_400_000 }[m[2] as 'm' | 'h' | 'd'];
  const ms = Number(m[1]) * unit;
  if (ms < 1 || ms > 365 * 86_400_000) return null;
  return { ms, label: `${Number(m[1])}${m[2]}` };
}

const URL_RE = /https?:\/\/[^\s<>"]+/gi;

const count = (s: string, c: string) => s.split(c).length - 1;

/**
 * `raw` without the punctuation that ends the sentence around it: a closing bracket stays
 * when the link opened it ("…/wiki/Foo_(bar)"). Same rule as the TUI's `links`.
 */
function trimLink(raw: string): string {
  let link = raw;
  for (;;) {
    const last = link.slice(-1);
    if (last !== '' && '.,!?;:\''.includes(last)) {
      link = link.slice(0, -1);
    } else if (last === ')' && count(link, ')') > count(link, '(')) {
      link = link.slice(0, -1);
    } else if (last === ']' && count(link, ']') > count(link, '[')) {
      link = link.slice(0, -1);
    } else {
      return link;
    }
  }
}

function firstLink(text: string): string | null {
  for (const m of text.matchAll(URL_RE)) {
    const link = trimLink(m[0]);
    if (link.replace(/^https?:\/\//i, '').length > 0) return link;
  }
  return null;
}

export function extractMessageLink(msg: Message): {
  url: string;
  title?: string;
  domain?: string;
} | null {
  if (msg.unsent) return null;
  if (msg.sharedLink) {
    return {
      url: msg.sharedLink.url,
      title: msg.sharedLink.title,
      domain: msg.sharedLink.domain,
    };
  }
  const url = firstLink(msg.text);
  return url ? { url } : null;
}

export function extractCopyableText(msg: Message): string | null {
  if (msg.unsent) return null;
  if (msg.text.trim().length > 0) return msg.text;
  if (msg.sharedLink) return msg.sharedLink.url;
  if (msg.attachment) return msg.attachment.name;
  if (msg.sticker) return `${msg.sticker.glyph} (${msg.sticker.label})`;
  return null;
}

export async function copyTextToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fallback below when clipboard API is blocked in embedded frame
  }

  try {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    ta.style.pointerEvents = 'none';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export function saveAttachmentLocally(attachment: Attachment): void {
  const blob = new Blob([attachment.contentText], {
    type: attachment.mimeType || 'text/plain;charset=utf-8',
  });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = attachment.name;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export const HELP_LINES: string[] = [
  'Commands (N counts back from newest; default N=1):',
  '  /reply TEXT            Reply to newest message (or right-click a message)',
  '  /react EMOJI [N]       Add emoji reaction to message #N',
  '  /unreact [N]           Remove your reaction from message #N',
  '  /edit TEXT             Edit your newest sent message',
  '  /unsend [N]            Unsend your message (repeat within 10s to confirm)',
  '  /delete [N]            Delete message #N locally (repeat within 10s to confirm)',
  '  /o [N]                 Open attachment on #N (or latest attachment)',
  '  /s [N]                 Save attachment on #N (or latest attachment)',
  '  /link [N]              Inspect & copy link on #N (or latest link)',
  '  /copy [N]              Copy text of message #N',
  '  /find TEXT             Search messages in current chat (Vietnamese mark-aware)',
  '  /mute [15m|1h|8h|1d]   Mute current chat (until /unmute if omitted or forever)',
  '  /unmute                Unmute current chat',
  '  /pin  /unpin           Pin or unpin current chat',
  '  /older  /more          Load older messages or load more chats',
  '  /retry                 Retry your latest failed message',
  '  /reconnect             Reconnect to backend',
  '  /status  /help         Show connection/chat status or this help',
  '  //TEXT                 Send literal text starting with "/"',
];
