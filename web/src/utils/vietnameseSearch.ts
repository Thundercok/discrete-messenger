interface CharToken {
  base: string;
  marks: Set<string>;
}

const COMBINING_MARK_RE = /[\u0300-\u036f]/;

function tokenizeVietnamese(input: string): CharToken[] {
  const nfc = input.normalize('NFC').toLowerCase();
  const tokens: CharToken[] = [];

  for (const ch of nfc) {
    if (COMBINING_MARK_RE.test(ch) && tokens.length > 0) {
      tokens[tokens.length - 1].marks.add(ch);
      continue;
    }

    if (ch === 'đ') {
      tokens.push({ base: 'd', marks: new Set(['stroke']) });
      continue;
    }

    const nfd = ch.normalize('NFD');
    const base = nfd[0] ?? ch;
    const marks = new Set<string>();
    for (let i = 1; i < nfd.length; i += 1) {
      marks.add(nfd[i]);
    }
    tokens.push({ base, marks });
  }

  return tokens;
}

function tokenMatches(target: CharToken, query: CharToken): boolean {
  if (target.base !== query.base) return false;
  for (const mark of query.marks) {
    if (!target.marks.has(mark)) return false;
  }
  return true;
}

/**
 * Matches `query` inside `target` while ignoring missing Vietnamese diacritics
 * in `query`. Any diacritic explicitly typed in `query` must exist in `target`.
 * Examples:
 * - "lan" matches "Lan" and "Lân"
 * - "lân" matches "Lân" but not "Lan"
 * - "duc" matches "Đức"; "đức" matches "Đức" but not "Duc"
 */
export function vietnameseIncludes(target: string, query: string): boolean {
  const trimmed = query.trim();
  if (!trimmed) return true;

  const tTokens = tokenizeVietnamese(target);
  const qTokens = tokenizeVietnamese(trimmed);
  if (qTokens.length === 0) return true;
  if (qTokens.length > tTokens.length) return false;

  const limit = tTokens.length - qTokens.length;
  for (let i = 0; i <= limit; i += 1) {
    let matched = true;
    for (let j = 0; j < qTokens.length; j += 1) {
      if (!tokenMatches(tTokens[i + j], qTokens[j])) {
        matched = false;
        break;
      }
    }
    if (matched) return true;
  }

  return false;
}

/**
 * Prefix match variant used for @mention Tab completion in groups.
 */
export function vietnameseStartsWith(target: string, query: string): boolean {
  const trimmed = query.trim();
  if (!trimmed) return true;

  const tTokens = tokenizeVietnamese(target);
  const qTokens = tokenizeVietnamese(trimmed);
  if (qTokens.length > tTokens.length) return false;

  for (let i = 0; i < qTokens.length; i += 1) {
    if (!tokenMatches(tTokens[i], qTokens[i])) return false;
  }
  return true;
}

/**
 * The chats whose label contains `query`, by `vietnameseIncludes`: the chat list
 * search of every view finds "Đức" by "duc", like the chat picker and the sheet.
 */
export function filterChatsByLabel<T>(
  chats: T[],
  query: string,
  label: (chat: T) => string,
): T[] {
  if (!query.trim()) return chats;
  return chats.filter((chat) => vietnameseIncludes(label(chat), query));
}
