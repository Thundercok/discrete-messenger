import type { Chat, Person } from '../backend';
import { backend } from '../backend';

function indexToLetters(index: number): string {
  let n = index;
  let result = '';
  do {
    result = String.fromCharCode(97 + (n % 26)) + result;
    n = Math.floor(n / 26) - 1;
  } while (n >= 0);
  return result;
}

export interface PrivacyNameResolver {
  getChatLabel: (chat: Chat) => string;
  getPersonLabel: (personId: string) => string;
}

export function createPrivacyNameResolver(
  chats: Chat[],
  people: Record<string, Person>,
  selfId: string,
  hideNames: boolean,
): PrivacyNameResolver {
  if (!hideNames) {
    return {
      getChatLabel: (chat) => backend.getChatDisplayName(chat),
      getPersonLabel: (personId) => people[personId]?.name ?? personId,
    };
  }

  const chatAlias = new Map<string, string>();
  chats.forEach((chat, idx) => {
    chatAlias.set(chat.id, `chat ${idx + 1}`);
  });

  const personAlias = new Map<string, string>();
  let letterIdx = 0;
  for (const person of Object.values(people)) {
    if (person.id === selfId || person.isSelf) {
      personAlias.set(person.id, 'you');
    } else {
      personAlias.set(person.id, indexToLetters(letterIdx++));
    }
  }

  return {
    getChatLabel: (chat) => chatAlias.get(chat.id) ?? 'chat',
    getPersonLabel: (personId) =>
      personAlias.get(personId) ?? (personId === selfId ? 'you' : '?'),
  };
}
