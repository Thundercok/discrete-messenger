import { describe, expect, it } from 'vitest';
import type { WireConn } from '../wire';
import {
  DEFAULT_SETTINGS,
  disguiseText,
  initialView,
  loadSettings,
  matchesCombo,
  saveSettings,
  SETTINGS_STORAGE_KEY,
} from './disguise';

import { isImeKey, newErrorNotice, sheetStatus } from './disguise';

describe('disguise', () => {
  it('initialView handles all 4 cases', () => {
    expect(initialView(true, null)).toBe('chat');
    expect(initialView(true, 'cover')).toBe('chat');
    expect(initialView(false, 'cover')).toBe('cover');
    expect(initialView(false, null)).toBe('chat');
  });

  it('matchesCombo requires exact modifiers', () => {
    expect(
      matchesCombo(
        {
          key: ' ',
          ctrlKey: true,
          shiftKey: true,
          altKey: false,
          metaKey: false,
        },
        'Ctrl+Shift+Space',
      ),
    ).toBe(true);
    expect(
      matchesCombo(
        {
          key: ' ',
          ctrlKey: true,
          shiftKey: false,
          altKey: false,
          metaKey: false,
        },
        'Ctrl+Shift+Space',
      ),
    ).toBe(false);
    expect(
      matchesCombo(
        {
          key: ' ',
          ctrlKey: true,
          shiftKey: true,
          altKey: true,
          metaKey: false,
        },
        'Ctrl+Shift+Space',
      ),
    ).toBe(false);
  });

  it('disguiseText_never_names_the_platform', () => {
    const codes = [
      undefined,
      'session_in_use',
      'signed_out',
      'offline',
      'refused',
      'send_failed',
      'action_failed',
      'bad_request',
    ];
    const conns: WireConn[] = [
      'connecting',
      'connected',
      'reconnecting',
      'offline',
      'signed_out',
    ];
    for (const code of codes) {
      for (const conn of conns) {
        const text = disguiseText(code, conn);
        expect(text).not.toMatch(/messenger|local|microsoft|excel|discreet|discrete/i);
      }
    }
  });

  it('settings round trip and defaults on empty or corrupt storage', () => {
    const map = new Map<string, string>();
    const storage = {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => {
        map.set(k, v);
      },
    };
    expect(loadSettings(storage)).toEqual(DEFAULT_SETTINGS);
    map.set(SETTINGS_STORAGE_KEY, '{not json');
    expect(loadSettings(storage)).toEqual(DEFAULT_SETTINGS);

    const custom = {
      disguise: false,
      combo: 'Alt+Shift+X',
      hideNames: true,
      readReceipts: false,
      cover: 'sheet' as const,
    };
    saveSettings(storage, custom);
    expect(loadSettings(storage)).toEqual(custom);
  });

  it('old saved settings without cover load as sheet and preserve other fields', () => {
    const map = new Map<string, string>();
    const storage = {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => {
        map.set(k, v);
      },
    };
    map.set(
      SETTINGS_STORAGE_KEY,
      JSON.stringify({
        disguise: false,
        combo: 'Ctrl+Alt+K',
        hideNames: true,
        readReceipts: false,
      }),
    );
    expect(loadSettings(storage)).toEqual({
      disguise: false,
      combo: 'Ctrl+Alt+K',
      hideNames: true,
      readReceipts: false,
      cover: 'sheet',
    });
  });

  it('cover code round-trips and unknown cover falls back to sheet', () => {
    const map = new Map<string, string>();
    const storage = {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => {
        map.set(k, v);
      },
    };
    const withCode = {
      ...DEFAULT_SETTINGS,
      cover: 'code' as const,
    };
    saveSettings(storage, withCode);
    expect(loadSettings(storage)).toEqual(withCode);

    map.set(
      SETTINGS_STORAGE_KEY,
      JSON.stringify({
        disguise: true,
        combo: 'Ctrl+Shift+Space',
        hideNames: true,
        readReceipts: false,
        cover: 'terminal',
      }),
    );
    expect(loadSettings(storage)).toEqual({
      disguise: true,
      combo: 'Ctrl+Shift+Space',
      hideNames: true,
      readReceipts: false,
      cover: 'sheet',
    });
  });
});

describe('disguise status and notices', () => {
  it('replaced_tab_says_so_and_offers_no_retry', () => {
    expect(
      sheetStatus({ replaced: true, connectionState: 'disconnected' }),
    ).toBe('Open in another window');
    expect(
      sheetStatus({ replaced: false, connectionState: 'disconnected' }),
    ).toBe('Offline (click to retry)');
  });

  it('each_new_error_with_a_code_is_noticed_in_neutral_words', () => {
    const old = { ts: 1, code: 'refused', text: 'old Messenger text' };
    const fresh = { ts: 2, code: 'action_failed', text: 'Messenger said no' };
    expect(newErrorNotice(old, [old])).toBeNull();
    expect(newErrorNotice(old, [old, fresh])).toBe("Couldn't save changes");
    expect(newErrorNotice(undefined, [old])).toBe(
      'Not available in this sheet',
    );
    expect(newErrorNotice(old, [old, { ts: 3, text: 'progress' }])).toBeNull();
    expect(
      newErrorNotice(old, [old, { ts: 3, code: 'bad_request', text: 'x' }]),
    ).toBe("Couldn't save changes");
  });

  it('ime_composition_keys_are_recognised', () => {
    expect(isImeKey({ isComposing: true, keyCode: 27 })).toBe(true);
    expect(isImeKey({ isComposing: false, keyCode: 229 })).toBe(true);
    expect(isImeKey({ isComposing: false, keyCode: 27 })).toBe(false);
  });
});
