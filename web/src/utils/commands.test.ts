import { describe, expect, it } from 'vitest';
import type { Message } from '../backend';
import { extractMessageLink } from './commands';

function msg(text: string): Message {
  return {
    id: 'm1',
    chatId: 'c1',
    senderId: 'u1',
    timestamp: 1,
    text,
    status: 'sent',
    reactions: [],
    seenBy: [],
  };
}

const url = (text: string) => extractMessageLink(msg(text))?.url ?? null;

describe('extractMessageLink', () => {
  it('leaves out the punctuation that ends the sentence (like the TUI)', () => {
    expect(url('xem https://example.com/a?b=1, nhé')).toBe('https://example.com/a?b=1');
    expect(url('link: https://abc.vn/x.')).toBe('https://abc.vn/x');
    expect(url('(http://x.vn/p).')).toBe('http://x.vn/p');
    expect(url('đây https://a.b/c! ok?')).toBe('https://a.b/c');
  });

  it('keeps brackets that belong to the link', () => {
    expect(url('see https://en.wikipedia.org/wiki/Foo_(bar) ok')).toBe(
      'https://en.wikipedia.org/wiki/Foo_(bar)',
    );
    expect(url('(https://en.wikipedia.org/wiki/Foo_(bar))')).toBe(
      'https://en.wikipedia.org/wiki/Foo_(bar)',
    );
  });

  it('no link, or only a scheme', () => {
    expect(url('no link here')).toBeNull();
    expect(url('https:// nothing')).toBeNull();
  });
});
