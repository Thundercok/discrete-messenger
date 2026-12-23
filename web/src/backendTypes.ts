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
  lastErrors?: BackendErrorEntry[];
  replaced?: boolean;
}

export type BackendListener = (snapshot: BackendSnapshot) => void;
export type IncomingMessageListener = (message: Message, chat: Chat) => void;
