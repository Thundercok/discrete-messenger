import { describe, expect, it } from 'vitest';
import {
  filterChatsByLabel,
  vietnameseIncludes,
  vietnameseStartsWith,
} from './vietnameseSearch';

describe('vietnameseIncludes', () => {
  it('ignores marks the query leaves out, keeps the ones it types', () => {
    expect(vietnameseIncludes('Đức Anh', 'duc')).toBe(true);
    expect(vietnameseIncludes('Đức Anh', 'DUC')).toBe(true);
    expect(vietnameseIncludes('Lân', 'lan')).toBe(true);
    expect(vietnameseIncludes('Lan', 'lân')).toBe(false);
    expect(vietnameseIncludes('Duc', 'đức')).toBe(false);
    expect(vietnameseIncludes('Nguyễn Văn A', 'nguyen van')).toBe(true);
    expect(vietnameseIncludes('anything', '   ')).toBe(true);
  });

  it('matches decomposed text (Unikey "Unicode tổ hợp", macOS file names)', () => {
    const nfd = 'Nguye\u0302\u0303n';
    expect(vietnameseIncludes(nfd, 'nguyen')).toBe(true);
    expect(vietnameseIncludes(nfd, 'nguyễn')).toBe(true);
    expect(vietnameseIncludes('Nguyễn', 'nguye\u0302\u0303n')).toBe(true);
  });

  it('prefix variant', () => {
    expect(vietnameseStartsWith('Đức Anh', 'du')).toBe(true);
    expect(vietnameseStartsWith('Đức Anh', 'anh')).toBe(false);
  });
});

describe('filterChatsByLabel', () => {
  const chats = [{ name: 'Đức Anh' }, { name: 'Nhóm Lớp' }, { name: 'Lan' }];
  const label = (c: { name: string }) => c.name;

  it('finds Vietnamese names typed without marks (chat list search)', () => {
    expect(filterChatsByLabel(chats, 'duc', label)).toEqual([{ name: 'Đức Anh' }]);
    expect(filterChatsByLabel(chats, 'nhom lop', label)).toEqual([
      { name: 'Nhóm Lớp' },
    ]);
  });

  it('an empty query keeps every chat', () => {
    expect(filterChatsByLabel(chats, ' ', label)).toBe(chats);
  });
});
