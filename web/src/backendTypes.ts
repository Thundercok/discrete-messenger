export interface Person {
  id: string;
  name: string;
  isSelf?: boolean;
}

export interface Attachment {
  id: string;
  name: string;
  mimeType: string;
  sizeBytes: number;
  contentText: string;
}

export interface Sticker {
  id: string;
  label: string;
  glyph: string;
}

export interface SharedLink {
  url: string;
  title: string;
  domain: string;
}

export interface Reaction {
  emoji: string;
  userIds: string[];
}

export type MessageStatus = 'sending' | 'sent' | 'failed';

export type ConnectionState =
  | 'connected'
  | 'reconnecting'
  | 'disconnected'
  | 'signed_out';

export interface Message {
  id: string;
  chatId: string;
  senderId: string;
  timestamp: number;
  text: string;
  status: MessageStatus;
  error?: string;
  editedAt?: number;
  unsent?: boolean;
  undecryptable?: boolean;
  replyToId?: string;
  replyToSnapshot?: {
    senderId: string;
    text: string;
  };
  reactions: Reaction[];
  attachment?: Attachment;
  sticker?: Sticker;
  sharedLink?: SharedLink;
  seenBy: string[];
}

export interface Chat {
  id: string;
  kind: 'dm' | 'group';
  name: string | null;
  memberIds: string[];
  unreadCount: number;
  pinned: boolean;
  mutedUntil: number | null;
  e2ee: boolean;
  e2eeReadOnly?: boolean;
  e2eeReason?: string;
  typingUserIds: string[];
  hasOlderMessages: boolean;
  lastActivityAt: number;
}

export interface BackendErrorEntry {
  ts: number;
  code?: string;
  text: string;
  chat?: string;
  local?: string;
}

export interface BackendCapabilities {
  attachments: boolean;
  stickers: boolean;
  rateLimit: boolean;
  devTools: boolean;
  auth: boolean;
}

export interface BackendSnapshot {
  selfId: string;
  people: Record<string, Person>;
  chats: Chat[];
  messagesByChat: Record<string, Message[]>;
  hasMoreChats: boolean;
  connectionState: ConnectionState;
  statusCode?: string;
  statusText?: string;
  linkNote?: string | null;
  lastErrors?: BackendErrorEntry[];
  replaced?: boolean;
}

export type BackendListener = (snapshot: BackendSnapshot) => void;
export type IncomingMessageListener = (message: Message, chat: Chat) => void;

export interface Backend {
  readonly capabilities: BackendCapabilities;
  readonly hadKeyInUrl: boolean;
  getSnapshot(): BackendSnapshot;
  subscribe(listener: BackendListener): () => void;
  subscribeIncoming(listener: IncomingMessageListener): () => void;
  openChat(chatId: string): void;
  getChatDisplayName(chat: Chat): string;
  isChatMuted(chat: Chat, now?: number): boolean;
  getRateLimitStatus(): {
    last5s: number;
    limit5s: number;
    last60s: number;
    limit60s: number;
  };
  markChatRead(chatId: string, sendReadReceipt?: boolean): void;
  sendMessage(
    chatId: string,
    rawText: string,
    replyToId?: string,
  ): Promise<Message>;
  retryMessage(chatId: string, messageId: string): Promise<Message>;
  addReaction(chatId: string, messageId: string, emoji: string): void;
  removeReaction(chatId: string, messageId: string): boolean;
  editMessage(chatId: string, messageId: string, newText: string): void;
  unsendMessage(chatId: string, messageId: string): void;
  deleteMessage(chatId: string, messageId: string): void;
  pinChat(chatId: string): boolean;
  unpinChat(chatId: string): boolean;
  muteChat(chatId: string, durationMs: number | null): void;
  unmuteChat(chatId: string): boolean;
  setConnectionState(next: ConnectionState): void;
  reconnect(): Promise<ConnectionState>;
  loadOlderMessages(chatId: string): Promise<number>;
  loadMoreChats(): Promise<number>;
  hasKey(): boolean;
  login(): boolean;
  logout(): boolean;
  setupEncryption(): boolean;
  setTyping(chatId: string, typing: boolean): boolean;
  dispose(): void;
}
