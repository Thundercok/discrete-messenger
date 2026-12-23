import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import indexHtml from '../../index.html?raw';
import { AccountButtons } from '../components/AccountButtons';
import { DISGUISE_FAVICON, DISGUISE_TITLE } from '../disguise/disguise';
import { ChatSheet } from './ChatSheet';
import { CoverSheet } from './CoverSheet';
import { SheetShell } from './SheetShell';

describe('SheetShell', () => {
  it('shell_text_has_no_banned_words', () => {
    const html = renderToStaticMarkup(
      createElement(SheetShell, {
        title: 'Budget 2027 v3',
        nameBox: 'C9',
        formula: '',
        onFormulaChange: () => {},
        onFormulaEnter: () => {},
        tabs: [
          { id: 't1', label: 'Budget', bold: false },
          { id: 't2', label: 'Q1', bold: true },
        ],
        activeTab: 't1',
        onTab: () => {},
        status: 'Ready',
        statusRight: 'Count: 7',
        onStatusClick: () => {},
        children: createElement('div', null, 'Grid'),
      }),
    );
    const text = html.replace(/<[^>]+>/g, ' ');
    expect(text).not.toMatch(/\b(Messenger|Local|Microsoft|Excel)\b/i);
  });

  it('cover_sheet_has_no_banned_words', () => {
    const html = renderToStaticMarkup(
      createElement(CoverSheet, {
        title: 'Budget 2027 v3',
        status: 'Ready',
      }),
    );
    const text = html.replace(/<[^>]+>/g, ' ');
    expect(text).not.toMatch(/\b(Messenger|Local|Microsoft|Excel)\b/i);
    expect(text).toContain('Cloud Infrastructure');
    expect(text).toContain('182,638');
  });
});

function findByClass(node: any, cls: string): any {
  if (Array.isArray(node)) {
    for (const child of node) {
      const hit = findByClass(child, cls);
      if (hit) return hit;
    }
    return null;
  }
  if (!node || typeof node !== 'object') return null;
  if (node.props?.className === cls) return node;
  return findByClass(node.props?.children, cls);
}

describe('formula bar', () => {
  it('enter_during_ime_composition_does_not_send', () => {
    const onFormulaEnter = vi.fn();
    const onFormulaEscape = vi.fn(() => true);
    const tree = SheetShell({
      title: 't',
      nameBox: 'C2',
      formula: 'xin chao',
      onFormulaChange: () => {},
      onFormulaEnter,
      onFormulaEscape,
      tabs: [],
      activeTab: '',
      onTab: () => {},
      status: 'Ready',
      children: null,
    });
    const input = findByClass(tree, 'sheet-formula-input');
    const press = (key: string, isComposing: boolean, keyCode: number) =>
      input.props.onKeyDown({
        key,
        keyCode,
        shiftKey: false,
        nativeEvent: { isComposing },
        preventDefault: () => {},
        stopPropagation: () => {},
      });
    press('Enter', true, 13);
    press('Enter', false, 229);
    press('Escape', true, 27);
    expect(onFormulaEnter).not.toHaveBeenCalled();
    expect(onFormulaEscape).not.toHaveBeenCalled();
    press('Enter', false, 13);
    expect(onFormulaEnter).toHaveBeenCalledTimes(1);
  });
});

describe('ChatSheet', () => {
  it('failed_cell_never_shows_the_core_error', () => {
    const noop = () => {};
    const html = renderToStaticMarkup(
      createElement(ChatSheet, {
        title: 'Budget 2027 v3',
        activeChat: undefined,
        messages: [
          {
            id: 'local:1',
            chatId: 'messenger:1',
            senderId: 'me',
            timestamp: 100,
            text: 'hi',
            status: 'failed',
            error: 'reply from the Messenger app',
            reactions: [],
            seenBy: [],
          },
        ],
        selfId: 'me',
        getPersonLabel: (id: string) => id,
        draft: '',
        onDraftChange: noop,
        onSend: noop,
        tabs: [],
        hasMoreTabs: false,
        onTab: noop,
        onTabContextMenu: noop,
        onMoreTabs: noop,
        onRowContextMenu: noop,
        onLoadOlder: noop,
        status: 'Ready',
        onStatusClick: noop,
        onSettingsClick: noop,
      }),
    );
    expect(html).not.toContain('Messenger');
    expect(html).toContain('save changes (click to retry)');
  });
});

describe('index.html', () => {
  it('static_page_is_already_disguised', () => {
    expect(indexHtml).toContain(`<title>${DISGUISE_TITLE}</title>`);
    expect(indexHtml).toContain(`href="${DISGUISE_FAVICON}"`);
    expect(indexHtml).not.toMatch(/Local|messenger|og:|class="dark"/i);
  });
});

describe('account buttons', () => {
  const buttons = (confirming: 'signin' | 'signout' | null) => {
    const calls = { signIn: 0, signOut: 0, confirming: [] as unknown[] };
    const tree = AccountButtons({
      signedOut: false,
      disabled: false,
      disguise: true,
      confirming,
      onConfirming: (next) => calls.confirming.push(next),
      onSignIn: () => calls.signIn++,
      onSignOut: () => calls.signOut++,
    });
    const all: any[] = [];
    const walk = (n: any) => {
      if (Array.isArray(n)) return n.forEach(walk);
      if (!n || typeof n !== 'object') return;
      if (n.type === 'button') all.push(n);
      walk(n.props?.children);
    };
    walk(tree);
    return { all, calls };
  };

  it('sign_out_and_re_sign_in_ask_first', () => {
    const first = buttons(null);
    first.all.forEach((b) => b.props.onClick());
    expect(first.calls.signIn + first.calls.signOut).toBe(0);
    expect(first.calls.confirming).toEqual(['signin', 'signout']);

    const second = buttons('signout');
    expect(second.all[1].props.children).toBe('Confirm sign out');
    second.all[1].props.onClick();
    expect(second.calls.signOut).toBe(1);
  });
});
