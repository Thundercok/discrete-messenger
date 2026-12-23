export interface Person { id: string; name: string; isSelf?: boolean }
export interface Attachment { id: string; name: string; mimeType: string; sizeBytes: number; contentText: string }
export interface Sticker { id: string; label: string; glyph: string }
export interface SharedLink { url: string; title: string; domain: string }
export interface Reaction { emoji: string; userIds: string[] }
export type MessageStatus = 'sending' | 'sent' | 'failed';
export type ConnectionState = 'connected' | 'reconnecting' | 'disconnected' | 'signed_out';
export interface Message {
  id: string; chatId: string; senderId: string; timestamp: number; text: string;
  status: MessageStatus; error?: string; editedAt?: number; unsent?: boolean;
  replyToId?: string; replyToSnapshot?: { senderId: string; text: string };
  reactions: Reaction[]; attachment?: Attachment; sticker?: Sticker;
  sharedLink?: SharedLink; seenBy: string[];
}
export interface Chat {
  id: string; kind: 'dm' | 'group'; name: string | null; memberIds: string[];
  unreadCount: number; pinned: boolean; mutedUntil: number | null;
  e2eeReadOnly?: boolean; e2eeReason?: string; typingUserIds: string[];
  hasOlderMessages: boolean; lastActivityAt: number;
}
export interface NormalViewProps {
  selfId: string;
  chats: Chat[];
  messages: Message[];
  activeChatId: string;
  connectionState: ConnectionState;
  hasMoreChats: boolean;
  loadingMoreChats: boolean;
  loadingOlder: boolean;
  theme: 'light' | 'dark';
  getChatLabel: (chat: Chat) => string;
  getPersonLabel: (personId: string) => string;
  onSelectChat: (chatId: string) => void;
  onLoadMoreChats: () => void;
  onLoadOlder: () => void;
  onSend: (text: string, replyToId?: string) => void;
  onEdit: (messageId: string, text: string) => void;
  onRetry: (messageId: string) => void;
  onReact: (messageId: string, emoji: string) => void;
  onUnreact: (messageId: string) => void;
  onUnsend: (messageId: string) => void;
  onDeleteForMe: (messageId: string) => void;
  onTogglePin: (chatId: string) => void;
  onMute: (chatId: string, durationMs: number | null) => void;
  onUnmute: (chatId: string) => void;
  onReconnect: () => void;
  onOpenSettings: () => void;
  onToggleTheme: () => void;
}
