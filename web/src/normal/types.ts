import type { Chat, ConnectionState, Message } from '../backendTypes';

export type {
  Attachment,
  Chat,
  ConnectionState,
  Message,
  MessageStatus,
  Person,
  Reaction,
  SharedLink,
  Sticker,
} from '../backendTypes';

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
  statusNote?: string | null;
  signingOut?: boolean;
  settingUpEncryption?: boolean;
  onSetupEncryption?: () => void;
  onTyping?: (chatId: string, typing: boolean) => void;
}
