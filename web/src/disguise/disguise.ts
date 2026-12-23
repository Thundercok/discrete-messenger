import type { BackendErrorEntry, BackendSnapshot } from '../backendTypes';
import type { WireConn } from '../wire';

export type View = 'chat' | 'cover';
export type CoverKind = 'sheet' | 'code';

export interface Settings {
  disguise: boolean;
  combo: string;
  hideNames: boolean;
  readReceipts: boolean;
  cover: CoverKind;
}

export const SETTINGS_STORAGE_KEY = 'dm.settings';
export const VIEW_STORAGE_KEY = 'dm.view';
export const DISGUISE_TITLE = 'Budget 2027 v3.xlsx';
export const DISGUISE_HEADER = 'Budget 2027 v3';
export const DISGUISE_FAVICON =
  'data:image/svg+xml,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" rx="2" fill="#107c41"/></svg>',
  );
export const CODE_COVER_TITLE = 'budget-service';
export const CODE_COVER_FAVICON =
  'data:image/svg+xml,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" rx="2" fill="#6b7280"/></svg>',
  );

export const DEFAULT_SETTINGS: Settings = {
  disguise: true,
  combo: 'Ctrl+Shift+Space',
  hideNames: false,
  readReceipts: true,
  cover: 'sheet',
};

export function initialView(hadKeyInUrl: boolean, saved: View | null): View {
  if (hadKeyInUrl) return 'chat';
  return saved ?? 'chat';
}

export function matchesCombo(
  e: {
    key: string;
    ctrlKey: boolean;
    shiftKey: boolean;
    altKey: boolean;
    metaKey: boolean;
  },
  combo: string,
): boolean {
  const parts = combo
    .split('+')
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);
  if (parts.length === 0) return false;

  const needCtrl = parts.includes('ctrl') || parts.includes('control');
  const needShift = parts.includes('shift');
  const needAlt = parts.includes('alt') || parts.includes('option');
  const needMeta =
    parts.includes('meta') ||
    parts.includes('cmd') ||
    parts.includes('command');

  if (
    e.ctrlKey !== needCtrl ||
    e.shiftKey !== needShift ||
    e.altKey !== needAlt ||
    e.metaKey !== needMeta
  ) {
    return false;
  }

  const keyToken = parts.find(
    (p) =>
      p !== 'ctrl' &&
      p !== 'control' &&
      p !== 'shift' &&
      p !== 'alt' &&
      p !== 'option' &&
      p !== 'meta' &&
      p !== 'cmd' &&
      p !== 'command',
  );
  if (!keyToken) return false;

  const pressed = e.key === ' ' ? 'space' : e.key.toLowerCase();
  return pressed === keyToken;
}

export function disguiseText(code: string | undefined, conn: WireConn): string {
  if (code === 'send_failed' || code === 'action_failed') {
    return "Couldn't save changes";
  }
  if (code === 'refused') {
    return 'Not available in this sheet';
  }
  if (code === 'signed_out' || conn === 'signed_out') {
    return 'Sign-in needed';
  }
  if (code === 'session_in_use' || code === 'offline' || conn === 'offline') {
    return 'Offline (click to retry)';
  }
  if (conn === 'connecting' || conn === 'reconnecting') {
    return 'Syncing…';
  }
  return 'Ready';
}

export function connToWireConn(
  conn: 'connected' | 'reconnecting' | 'disconnected' | 'signed_out',
): WireConn {
  switch (conn) {
    case 'connected':
      return 'connected';
    case 'reconnecting':
      return 'reconnecting';
    case 'disconnected':
      return 'offline';
    case 'signed_out':
      return 'signed_out';
  }
}

export function loadSettings(
  storage: Pick<Storage, 'getItem'> | null | undefined,
): Settings {
  if (!storage) return { ...DEFAULT_SETTINGS };
  try {
    const raw = storage.getItem(SETTINGS_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_SETTINGS };
    const parsed = JSON.parse(raw) as Partial<Settings>;
    if (!parsed || typeof parsed !== 'object') return { ...DEFAULT_SETTINGS };
    return {
      disguise:
        typeof parsed.disguise === 'boolean'
          ? parsed.disguise
          : DEFAULT_SETTINGS.disguise,
      combo:
        typeof parsed.combo === 'string' && parsed.combo.trim().length > 0
          ? parsed.combo
          : DEFAULT_SETTINGS.combo,
      hideNames:
        typeof parsed.hideNames === 'boolean'
          ? parsed.hideNames
          : DEFAULT_SETTINGS.hideNames,
      readReceipts:
        typeof parsed.readReceipts === 'boolean'
          ? parsed.readReceipts
          : DEFAULT_SETTINGS.readReceipts,
      cover:
        parsed.cover === 'sheet' || parsed.cover === 'code'
          ? parsed.cover
          : DEFAULT_SETTINGS.cover,
    };
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

export function saveSettings(
  storage: Pick<Storage, 'setItem'> | null | undefined,
  settings: Settings,
): void {
  if (!storage) return;
  try {
    storage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // ignore storage quota / privacy mode errors
  }
}

export function loadView(
  storage: Pick<Storage, 'getItem'> | null | undefined,
): View | null {
  if (!storage) return null;
  try {
    const raw = storage.getItem(VIEW_STORAGE_KEY);
    if (raw === 'chat' || raw === 'cover') return raw;
    return null;
  } catch {
    return null;
  }
}

export function saveView(
  storage: Pick<Storage, 'setItem'> | null | undefined,
  view: View,
): void {
  if (!storage) return;
  try {
    storage.setItem(VIEW_STORAGE_KEY, view);
  } catch {
    // ignore
  }
}

/** The status bar's wording. A replaced tab cannot come back, so it offers no retry. */
export function sheetStatus(
  s: Pick<BackendSnapshot, 'replaced' | 'connectionState' | 'statusCode'>,
): string {
  if (s.replaced) return 'Open in another window';
  return disguiseText(s.statusCode, connToWireConn(s.connectionState));
}

/** The notice for errors logged after `last`, or null when none has a code. */
export function newErrorNotice(
  last: BackendErrorEntry | undefined,
  errors: BackendErrorEntry[],
): string | null {
  const fresh = errors.slice(last ? errors.indexOf(last) + 1 : 0);
  const code = fresh.filter((e) => e.code).at(-1)?.code;
  if (!code) return null;
  return disguiseText(
    code === 'bad_request' ? 'action_failed' : code,
    'connected',
  );
}

/** A key that belongs to an input method still composing a character. */
export function isImeKey(e: {
  isComposing?: boolean;
  keyCode?: number;
}): boolean {
  return Boolean(e.isComposing) || e.keyCode === 229;
}
