import { useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, MouseEvent } from 'react';
import { ActionMenu } from './ActionMenu';
import type { ActionMenuItem } from './ActionMenu';
import {
  ChevronDownIcon,
  CloseIcon,
  GearIcon,
  LockIcon,
  MoonIcon,
  MoreIcon,
  MuteIcon,
  PaperclipIcon,
  PinIcon,
  SearchIcon,
  SendIcon,
  SunIcon,
} from './icons';
import { TypingController } from '../utils/typing';
import './normal.css';
import type { Chat, Message, NormalViewProps } from './types';

const QUICK_REACTIONS = ['👍', '❤️', '😂', '😮', '😢', '🙏'] as const;
const MUTE_15M = 15 * 60 * 1000;
const MUTE_8H = 8 * 60 * 60 * 1000;
const MUTE_1D = 24 * 60 * 60 * 1000;
const GROUP_WINDOW_MS = 5 * 60 * 1000;

type OpenMenuState =
  | { kind: 'chat'; chatId: string; x: number; y: number }
  | { kind: 'message'; messageId: string; x: number; y: number };

interface EditingState {
  chatId: string;
  messageId: string;
  originalText: string;
  draft: string;
}

function getInitials(label: string): string {
  const parts = label.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) {
    return '?';
  }
  if (parts.length === 1) {
    const chars = Array.from(parts[0]);
    return chars.slice(0, 2).join('').toUpperCase();
  }
  const first = Array.from(parts[0])[0] ?? '';
  const last = Array.from(parts[parts.length - 1])[0] ?? '';
  return `${first}${last}`.toUpperCase();
}

function getAvatarTone(seed: string): number {
  let hash = 0;
  for (let i = 0; i < seed.length; i += 1) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  return Math.abs(hash) % 6;
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : String(n);
}

function getDayKey(timestamp: number): string {
  const d = new Date(timestamp);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

function formatDateLabel(timestamp: number): string {
  const d = new Date(timestamp);
  return `${pad2(d.getDate())}/${pad2(d.getMonth() + 1)}/${d.getFullYear()}`;
}

function formatTimeHM(timestamp: number): string {
  const d = new Date(timestamp);
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

function formatChatTime(timestamp: number, referenceDayKey: string): string {
  if (getDayKey(timestamp) === referenceDayKey) {
    return formatTimeHM(timestamp);
  }
  const d = new Date(timestamp);
  return `${pad2(d.getDate())}/${pad2(d.getMonth() + 1)}`;
}

function isSafeHttpUrl(url: string): boolean {
  return /^https?:\/\//i.test(url.trim());
}

function copyText(text: string): void {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    void navigator.clipboard.writeText(text).catch(() => {
      fallbackCopyText(text);
    });
    return;
  }
  fallbackCopyText(text);
}

function fallbackCopyText(text: string): void {
  if (typeof document === 'undefined') {
    return;
  }
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.select();
  try {
    document.execCommand('copy');
  } catch {
    // Ignore copy failures in restricted environments.
  }
  document.body.removeChild(area);
}

function getMessageCopyContent(msg: Message): string {
  if (msg.text) {
    return msg.text;
  }
  if (msg.sharedLink) {
    return msg.sharedLink.url;
  }
  if (msg.attachment) {
    return `[file] ${msg.attachment.name}`;
  }
  if (msg.sticker) {
    return `[sticker] ${msg.sticker.glyph} ${msg.sticker.label}`;
  }
  return '';
}

function getMessagePreviewSnippet(msg: Message): string {
  if (msg.unsent) {
    return 'Message unsent';
  }
  if (msg.text) {
    return msg.text.replace(/\s+/g, ' ').trim();
  }
  if (msg.attachment) {
    return `[file] ${msg.attachment.name}`;
  }
  if (msg.sticker) {
    return `[sticker] ${msg.sticker.glyph} ${msg.sticker.label}`;
  }
  if (msg.sharedLink) {
    return msg.sharedLink.title || msg.sharedLink.url;
  }
  return '';
}

export function NormalView(props: NormalViewProps) {
  const {
    selfId,
    chats,
    messages,
    activeChatId,
    connectionState,
    hasMoreChats,
    loadingMoreChats,
    loadingOlder,
    theme,
    getChatLabel,
    getPersonLabel,
    onSelectChat,
    onLoadMoreChats,
    onLoadOlder,
    onSend,
    onEdit,
    onRetry,
    onReact,
    onUnreact,
    onUnsend,
    onDeleteForMe,
    onTogglePin,
    onMute,
    onUnmute,
    onReconnect,
    onOpenSettings,
    onToggleTheme,
    statusNote = null,
    signingOut = false,
    settingUpEncryption = false,
    onSetupEncryption,
    onTyping,
  } = props;

  const [searchQuery, setSearchQuery] = useState('');
  const [draftsByChat, setDraftsByChat] = useState<Record<string, string>>({});
  const [replyByChat, setReplyByChat] = useState<Record<string, string>>({});
  const [editing, setEditing] = useState<EditingState | null>(null);
  const [openMenu, setOpenMenu] = useState<OpenMenuState | null>(null);
  const [hasNewBelow, setHasNewBelow] = useState(false);

  const threadRef = useRef<HTMLDivElement | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const onTypingRef = useRef(onTyping);
  onTypingRef.current = onTyping;
  const typingControllerRef = useRef<TypingController | null>(null);
  if (!typingControllerRef.current) {
    typingControllerRef.current = new TypingController((chatId, typing) => {
      onTypingRef.current?.(chatId, typing);
    });
  }
  const wasAtBottomRef = useRef(true);
  const olderTriggerLockRef = useRef(false);
  const prevThreadStateRef = useRef<{
    chatId: string;
    firstId: string | null;
    lastId: string | null;
    count: number;
    scrollHeight: number;
  }>({
    chatId: '',
    firstId: null,
    lastId: null,
    count: 0,
    scrollHeight: 0,
  });

  const activeChat = useMemo(
    () => chats.find((chat) => chat.id === activeChatId) ?? null,
    [chats, activeChatId]
  );

  const referenceDayKey = useMemo(() => {
    let newest = 0;
    for (const chat of chats) {
      if (chat.lastActivityAt > newest) {
        newest = chat.lastActivityAt;
      }
    }
    return getDayKey(newest);
  }, [chats]);

  const filteredChats = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) {
      return chats;
    }
    return chats.filter((chat) => getChatLabel(chat).toLowerCase().includes(q));
  }, [chats, searchQuery, getChatLabel]);

  const threadMessages = useMemo(() => {
    if (!activeChat) {
      return [];
    }
    return messages.filter((msg) => msg.chatId === activeChat.id);
  }, [messages, activeChat]);

  const messageById = useMemo(() => {
    const map = new Map<string, Message>();
    for (const msg of threadMessages) {
      map.set(msg.id, msg);
    }
    return map;
  }, [threadMessages]);

  const lastOwnSeenMessageId = useMemo(() => {
    for (let i = threadMessages.length - 1; i >= 0; i -= 1) {
      const msg = threadMessages[i];
      if (
        msg.senderId === selfId &&
        msg.status === 'sent' &&
        !msg.unsent &&
        msg.seenBy.some((uid) => uid !== selfId)
      ) {
        return msg.id;
      }
    }
    return null;
  }, [threadMessages, selfId]);

  const activeEditing =
    activeChat && editing && editing.chatId === activeChat.id ? editing : null;
  const activeReplyId = activeChat ? replyByChat[activeChat.id] : undefined;
  const activeReplyTarget = activeReplyId ? messageById.get(activeReplyId) ?? null : null;
  const composerValue = activeChat
    ? activeEditing
      ? activeEditing.draft
      : draftsByChat[activeChat.id] ?? ''
    : '';

  useEffect(() => {
    typingControllerRef.current?.onSwitchChat(activeChatId);
    if (activeChat?.e2eeReadOnly) {
      typingControllerRef.current?.stop();
    }
    setOpenMenu(null);
    setEditing((prev) => (prev && prev.chatId === activeChatId ? prev : null));
    setHasNewBelow(false);
    olderTriggerLockRef.current = false;
    if (activeChatId && activeChat && !activeChat.e2eeReadOnly) {
      textareaRef.current?.focus();
    }
  }, [activeChatId, activeChat?.e2eeReadOnly]);

  useEffect(() => {
    return () => {
      typingControllerRef.current?.stop();
    };
  }, []);

  useEffect(() => {
    if (!loadingOlder) {
      olderTriggerLockRef.current = false;
    }
  }, [loadingOlder, threadMessages.length]);

  useEffect(() => {
    const el = threadRef.current;
    if (!el || !activeChat) {
      prevThreadStateRef.current = {
        chatId: activeChatId,
        firstId: null,
        lastId: null,
        count: 0,
        scrollHeight: 0,
      };
      return;
    }

    const firstId = threadMessages.length > 0 ? threadMessages[0].id : null;
    const lastMsg =
      threadMessages.length > 0 ? threadMessages[threadMessages.length - 1] : null;
    const lastId = lastMsg ? lastMsg.id : null;
    const prev = prevThreadStateRef.current;

    if (prev.chatId !== activeChat.id) {
      el.scrollTop = el.scrollHeight;
      wasAtBottomRef.current = true;
      setHasNewBelow(false);
    } else if (
      threadMessages.length > prev.count &&
      prev.firstId !== null &&
      firstId !== prev.firstId &&
      lastId === prev.lastId
    ) {
      const delta = el.scrollHeight - prev.scrollHeight;
      if (delta > 0) {
        el.scrollTop += delta;
      }
    } else if (lastId !== prev.lastId && lastMsg !== null) {
      if (wasAtBottomRef.current || lastMsg.senderId === selfId) {
        el.scrollTop = el.scrollHeight;
        wasAtBottomRef.current = true;
        setHasNewBelow(false);
      } else {
        setHasNewBelow(true);
      }
    }

    prevThreadStateRef.current = {
      chatId: activeChat.id,
      firstId,
      lastId,
      count: threadMessages.length,
      scrollHeight: el.scrollHeight,
    };
  }, [activeChat, activeChatId, threadMessages, selfId]);

  useEffect(() => {
    const area = textareaRef.current;
    if (!area) {
      return;
    }
    area.style.height = 'auto';
    area.style.height = `${Math.min(area.scrollHeight, 132)}px`;
  }, [composerValue, activeChatId]);

  const handleThreadScroll = () => {
    const el = threadRef.current;
    if (!el || !activeChat) {
      return;
    }
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    const nearBottom = distanceFromBottom <= 48;
    wasAtBottomRef.current = nearBottom;
    if (nearBottom) {
      setHasNewBelow(false);
    }
    if (el.scrollTop > 80) {
      olderTriggerLockRef.current = false;
    }
    if (
      el.scrollTop <= 60 &&
      activeChat.hasOlderMessages &&
      !loadingOlder &&
      !olderTriggerLockRef.current
    ) {
      olderTriggerLockRef.current = true;
      onLoadOlder();
    }
  };

  const scrollToBottom = () => {
    const el = threadRef.current;
    if (!el) {
      return;
    }
    el.scrollTop = el.scrollHeight;
    wasAtBottomRef.current = true;
    setHasNewBelow(false);
  };

  const handleComposerChange = (value: string) => {
    if (!activeChat) {
      return;
    }
    if (activeEditing) {
      setEditing((prev) => (prev ? { ...prev, draft: value } : null));
      return;
    }
    setDraftsByChat((prev) => ({ ...prev, [activeChat.id]: value }));
    typingControllerRef.current?.onInput(
      activeChat.id,
      value,
      !activeChat.e2eeReadOnly,
    );
  };

  const handleSubmit = () => {
    if (!activeChat || activeChat.e2eeReadOnly) {
      return;
    }
    const trimmed = composerValue.trim();
    if (!trimmed) {
      return;
    }
    if (activeEditing) {
      onEdit(activeEditing.messageId, trimmed);
      setEditing(null);
      return;
    }
    typingControllerRef.current?.onSend();
    onSend(trimmed, activeReplyTarget ? activeReplyTarget.id : undefined);
    setDraftsByChat((prev) => ({ ...prev, [activeChat.id]: '' }));
    if (activeReplyTarget) {
      setReplyByChat((prev) => {
        const next = { ...prev };
        delete next[activeChat.id];
        return next;
      });
    }
  };

  const handleComposerKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Escape' || e.ctrlKey || e.altKey || e.metaKey) {
      return;
    }
    if (e.nativeEvent.isComposing || e.keyCode === 229) {
      return;
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      handleSubmit();
    }
  };

  const openChatMenuAt = (chatId: string, x: number, y: number) => {
    setOpenMenu({ kind: 'chat', chatId, x, y });
  };

  const openChatMenuFromContext = (e: MouseEvent, chatId: string) => {
    e.preventDefault();
    openChatMenuAt(chatId, e.clientX, e.clientY);
  };

  const openChatMenuFromButton = (e: MouseEvent<HTMLButtonElement>, chatId: string) => {
    e.stopPropagation();
    const rect = e.currentTarget.getBoundingClientRect();
    openChatMenuAt(chatId, rect.right - 180, rect.bottom + 4);
  };

  const openMessageMenuAt = (messageId: string, x: number, y: number) => {
    setOpenMenu({ kind: 'message', messageId, x, y });
  };

  const openMessageMenuFromContext = (e: MouseEvent, messageId: string) => {
    e.preventDefault();
    openMessageMenuAt(messageId, e.clientX, e.clientY);
  };

  const openMessageMenuFromButton = (
    e: MouseEvent<HTMLButtonElement>,
    messageId: string
  ) => {
    e.stopPropagation();
    const rect = e.currentTarget.getBoundingClientRect();
    openMessageMenuAt(messageId, rect.left, rect.bottom + 4);
  };

  const startReply = (chatId: string, messageId: string) => {
    setEditing(null);
    setReplyByChat((prev) => ({ ...prev, [chatId]: messageId }));
    textareaRef.current?.focus();
  };

  const startEdit = (chatId: string, msg: Message) => {
    setEditing({
      chatId,
      messageId: msg.id,
      originalText: msg.text,
      draft: msg.text,
    });
    textareaRef.current?.focus();
  };

  const renderMenu = () => {
    if (!openMenu) {
      return null;
    }

    if (openMenu.kind === 'chat') {
      const chat = chats.find((c) => c.id === openMenu.chatId);
      if (!chat) {
        return null;
      }
      const isMuted = chat.mutedUntil !== null;
      const items: ActionMenuItem[] = [
        {
          id: 'pin',
          label: chat.pinned ? 'Unpin' : 'Pin',
          onSelect: () => onTogglePin(chat.id),
        },
      ];
      if (isMuted) {
        items.push({
          id: 'unmute',
          label: 'Unmute',
          onSelect: () => onUnmute(chat.id),
        });
      }
      items.push(
        {
          id: 'mute-15m',
          label: 'Mute for 15 minutes',
          onSelect: () => onMute(chat.id, MUTE_15M),
        },
        {
          id: 'mute-8h',
          label: 'Mute for 8 hours',
          onSelect: () => onMute(chat.id, MUTE_8H),
        },
        {
          id: 'mute-1d',
          label: 'Mute for 1 day',
          onSelect: () => onMute(chat.id, MUTE_1D),
        },
        {
          id: 'mute-forever',
          label: 'Mute until unmuted',
          onSelect: () => onMute(chat.id, null),
        }
      );

      return (
        <ActionMenu
          x={openMenu.x}
          y={openMenu.y}
          title={getChatLabel(chat)}
          items={items}
          onClose={() => setOpenMenu(null)}
        />
      );
    }

    if (!activeChat) {
      return null;
    }
    const msg = messageById.get(openMenu.messageId);
    if (!msg) {
      return null;
    }

    const isOwn = msg.senderId === selfId;
    const isReadOnly = Boolean(activeChat.e2eeReadOnly);
    const canInteract = !isReadOnly && !msg.unsent;
    const userReacted = msg.reactions.some((r) => r.userIds.includes(selfId));
    const copyContent = msg.unsent ? '' : getMessageCopyContent(msg);

    const items: ActionMenuItem[] = [];
    if (canInteract && userReacted) {
      items.push({
        id: 'unreact',
        label: 'Remove reaction',
        onSelect: () => onUnreact(msg.id),
      });
    }
    if (canInteract) {
      items.push({
        id: 'reply',
        label: 'Reply',
        onSelect: () => startReply(activeChat.id, msg.id),
      });
    }
    if (copyContent) {
      items.push({
        id: 'copy',
        label: 'Copy',
        onSelect: () => copyText(copyContent),
      });
    }
    if (isOwn && msg.status === 'sent' && !msg.unsent && !isReadOnly) {
      items.push({
        id: 'edit',
        label: 'Edit',
        onSelect: () => startEdit(activeChat.id, msg),
      });
      items.push({
        id: 'unsend',
        label: 'Unsend',
        danger: true,
        onSelect: () => onUnsend(msg.id),
      });
    }
    if (!activeChat.e2ee) {
      items.push({
        id: 'delete',
        label: 'Delete for me',
        danger: true,
        onSelect: () => onDeleteForMe(msg.id),
      });
    }

    return (
      <ActionMenu
        x={openMenu.x}
        y={openMenu.y}
        title={getPersonLabel(msg.senderId)}
        reactions={canInteract ? QUICK_REACTIONS : undefined}
        onSelectReaction={canInteract ? (emoji) => onReact(msg.id, emoji) : undefined}
        items={items}
        onClose={() => setOpenMenu(null)}
      />
    );
  };

  const renderConnectionBanner = () => {
    if (connectionState === 'connected') {
      return null;
    }
    if (connectionState === 'reconnecting') {
      return (
        <div className="nv-banner nv-banner-warn" role="status">
          <span>Reconnecting…</span>
        </div>
      );
    }
    if (connectionState === 'disconnected') {
      return (
        <div className="nv-banner nv-banner-error" role="alert">
          <span>Connection lost</span>
          <button
            type="button"
            className="nv-banner-btn"
            aria-label="Reconnect"
            onClick={onReconnect}
          >
            Reconnect
          </button>
        </div>
      );
    }
    return (
      <div className="nv-banner nv-banner-error" role="alert">
        <span>Signed out</span>
        <button
          type="button"
          className="nv-banner-btn"
          aria-label="Open settings"
          onClick={onOpenSettings}
        >
          Settings
        </button>
      </div>
    );
  };

  const selfLabel = getPersonLabel(selfId);
  const activeTypingUsers = activeChat
    ? activeChat.typingUserIds.filter((uid) => uid !== selfId)
    : [];

  return (
    <div className={`nv-root ${theme === 'dark' ? 'nv-theme-dark' : 'nv-theme-light'}`}>
      <nav className="nv-rail" aria-label="Workspace">
        <button
          type="button"
          className="nv-rail-avatar"
          title={statusNote ? `${selfLabel} — ${statusNote}` : selfLabel}
          aria-label={`Account: ${selfLabel}`}
          onClick={onOpenSettings}
        >
          {getInitials(selfLabel)}
        </button>
        <div className="nv-rail-bottom">
          <button
            type="button"
            className="nv-rail-btn"
            onClick={onToggleTheme}
            aria-label={theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
            title={theme === 'dark' ? 'Light theme' : 'Dark theme'}
          >
            {theme === 'dark' ? <SunIcon /> : <MoonIcon />}
          </button>
          <button
            type="button"
            className="nv-rail-btn"
            onClick={onOpenSettings}
            aria-label="Open settings"
            title="Settings"
          >
            <GearIcon />
          </button>
        </div>
      </nav>

      <aside className="nv-sidebar" aria-label="Conversations">
        {(signingOut || (connectionState === 'connected' && statusNote)) && (
          <div className="nv-account-status" role="status">
            {signingOut ? 'Signing out…' : statusNote}
          </div>
        )}
        <div className="nv-search-wrap">
          <div className="nv-search-box">
            <SearchIcon />
            <input
              type="text"
              className="nv-search-input"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search chats"
              aria-label="Search chats"
            />
          </div>
        </div>

        <div className="nv-chat-list" role="list">
          {filteredChats.length === 0 ? (
            <div className="nv-chat-empty">No matching conversations</div>
          ) : (
            filteredChats.map((chat: Chat) => {
              const label = getChatLabel(chat);
              const isActive = chat.id === activeChatId;
              const isMuted = chat.mutedUntil !== null;
              const hasUnread = chat.unreadCount > 0;
              const tone = getAvatarTone(chat.id);
              const unreadText = chat.unreadCount > 99 ? '99+' : String(chat.unreadCount);

              return (
                <div
                  key={chat.id}
                  role="listitem"
                  className={
                    isActive
                      ? 'nv-chat-row-wrap nv-chat-row-wrap-active'
                      : 'nv-chat-row-wrap'
                  }
                  onContextMenu={(e) => openChatMenuFromContext(e, chat.id)}
                >
                  <button
                    type="button"
                    className="nv-chat-row"
                    aria-label={label}
                    aria-current={isActive ? 'true' : undefined}
                    onClick={() => onSelectChat(chat.id)}
                  >
                    <div
                      className={`nv-avatar nv-avatar-tone-${tone}`}
                      aria-hidden="true"
                    >
                      {getInitials(label)}
                    </div>
                    <div className="nv-chat-meta">
                      <div className="nv-chat-top">
                        <span className="nv-chat-name-row">
                          <span
                            className={
                              hasUnread
                                ? 'nv-chat-name nv-chat-name-unread'
                                : 'nv-chat-name'
                            }
                          >
                            {label}
                          </span>
                          {chat.e2ee ? (
                            <span
                              className="nv-lock-inline"
                              title="Encrypted chat"
                              aria-label="Encrypted chat"
                            >
                              <LockIcon />
                            </span>
                          ) : null}
                        </span>
                        <span className="nv-chat-time">
                          {formatChatTime(chat.lastActivityAt, referenceDayKey)}
                        </span>
                      </div>
                      <div className="nv-chat-bottom">
                        <div className="nv-chat-flags">
                          {chat.pinned ? (
                            <span title="Pinned" aria-label="Pinned">
                              <PinIcon />
                            </span>
                          ) : null}
                          {isMuted ? (
                            <span title="Muted" aria-label="Muted">
                              <MuteIcon />
                            </span>
                          ) : null}
                          {!chat.e2ee && chat.e2eeReadOnly ? (
                            <span title="Read-only" aria-label="Read-only">
                              <LockIcon />
                            </span>
                          ) : null}
                        </div>
                        {hasUnread ? (
                          <span
                            className={
                              isMuted
                                ? 'nv-unread-badge nv-unread-badge-muted'
                                : 'nv-unread-badge'
                            }
                            aria-label={`${chat.unreadCount} unread`}
                          >
                            {unreadText}
                          </span>
                        ) : null}
                      </div>
                    </div>
                  </button>
                  <button
                    type="button"
                    className="nv-chat-menu-trigger"
                    aria-label={`Chat options for ${label}`}
                    onClick={(e) => openChatMenuFromButton(e, chat.id)}
                  >
                    <MoreIcon />
                  </button>
                </div>
              );
            })
          )}
        </div>

        {hasMoreChats ? (
          <div className="nv-load-more-wrap">
            <button
              type="button"
              className="nv-load-more-btn"
              aria-label="Load more conversations"
              disabled={loadingMoreChats}
              onClick={onLoadMoreChats}
            >
              {loadingMoreChats ? 'Loading…' : 'Load more'}
            </button>
          </div>
        ) : null}
      </aside>

      <main className="nv-main">
        {!activeChat ? (
          <>
            {renderConnectionBanner()}
            <div className="nv-empty-state">
              <div className="nv-empty-title">No conversation selected</div>
              <div>Select a conversation from the list to start reading.</div>
            </div>
          </>
        ) : (
          <>
            <header className="nv-header">
              <div className="nv-header-left">
                <div
                  className={`nv-avatar nv-avatar-tone-${getAvatarTone(activeChat.id)}`}
                  aria-hidden="true"
                >
                  {getInitials(getChatLabel(activeChat))}
                </div>
                <div className="nv-header-info">
                  <div className="nv-header-name-row">
                    <div className="nv-header-name">{getChatLabel(activeChat)}</div>
                    {activeChat.e2ee ? (
                      <span
                        className="nv-lock-inline"
                        title="Encrypted chat"
                        aria-label="Encrypted chat"
                      >
                        <LockIcon />
                      </span>
                    ) : null}
                  </div>
                  {activeChat.kind === 'group' ? (
                    <div className="nv-header-sub">
                      {activeChat.memberIds.length} members
                    </div>
                  ) : null}
                </div>
              </div>
              <div className="nv-header-marks">
                {activeChat.pinned ? (
                  <span title="Pinned" aria-label="Pinned">
                    <PinIcon />
                  </span>
                ) : null}
                {activeChat.mutedUntil !== null ? (
                  <span title="Muted" aria-label="Muted">
                    <MuteIcon />
                  </span>
                ) : null}
                {!activeChat.e2ee && activeChat.e2eeReadOnly ? (
                  <span title="Read-only" aria-label="Read-only">
                    <LockIcon />
                  </span>
                ) : null}
              </div>
            </header>

            {renderConnectionBanner()}

            <div className="nv-thread-wrap">
              <div
                ref={threadRef}
                className="nv-thread"
                onScroll={handleThreadScroll}
                aria-label="Messages"
              >
                {activeChat.hasOlderMessages || loadingOlder ? (
                  <div className="nv-older-row">
                    <button
                      type="button"
                      className="nv-older-btn"
                      aria-label="Load older messages"
                      disabled={loadingOlder}
                      onClick={onLoadOlder}
                    >
                      {loadingOlder ? 'Loading older messages…' : 'Load older messages'}
                    </button>
                  </div>
                ) : null}

                {threadMessages.map((msg, index) => {
                  const prev = index > 0 ? threadMessages[index - 1] : null;
                  const dayKey = getDayKey(msg.timestamp);
                  const prevDayKey = prev ? getDayKey(prev.timestamp) : null;
                  const showDateSep = prevDayKey !== dayKey;

                  const isOwn = msg.senderId === selfId;
                  const isGrouped =
                    !showDateSep &&
                    prev !== null &&
                    prev.senderId === msg.senderId &&
                    msg.timestamp - prev.timestamp <= GROUP_WINDOW_MS;

                  const senderLabel = getPersonLabel(msg.senderId);
                  const showSenderName =
                    !isOwn && activeChat.kind === 'group' && !isGrouped;

                  const replySource = msg.replyToSnapshot
                    ? {
                        senderName: getPersonLabel(msg.replyToSnapshot.senderId),
                        text: msg.replyToSnapshot.text,
                      }
                    : msg.replyToId
                      ? (() => {
                          const target = messageById.get(msg.replyToId);
                          if (!target) {
                            return null;
                          }
                          return {
                            senderName: getPersonLabel(target.senderId),
                            text: getMessagePreviewSnippet(target),
                          };
                        })()
                      : null;

                  const visibleReactions = msg.reactions.filter(
                    (r) => r.userIds.length > 0
                  );

                  const seenReaders =
                    msg.id === lastOwnSeenMessageId
                      ? msg.seenBy
                          .filter((uid) => uid !== selfId)
                          .map((uid) => getPersonLabel(uid))
                      : [];

                  return (
                    <div key={msg.id}>
                      {showDateSep ? (
                        <div className="nv-date-sep">
                          <span className="nv-date-pill">
                            {formatDateLabel(msg.timestamp)}
                          </span>
                        </div>
                      ) : null}

                      <div
                        className={[
                          'nv-msg-row',
                          isGrouped ? 'nv-msg-row-grouped' : '',
                          isOwn ? 'nv-msg-row-own' : '',
                        ]
                          .filter(Boolean)
                          .join(' ')}
                      >
                        {!isOwn ? (
                          <div className="nv-msg-avatar-slot">
                            {!isGrouped ? (
                              <div
                                className={`nv-avatar nv-avatar-sm nv-avatar-tone-${getAvatarTone(msg.senderId)}`}
                                aria-hidden="true"
                              >
                                {getInitials(senderLabel)}
                              </div>
                            ) : null}
                          </div>
                        ) : null}

                        <div
                          className={
                            isOwn ? 'nv-msg-col nv-msg-col-own' : 'nv-msg-col'
                          }
                        >
                          {showSenderName ? (
                            <div className="nv-msg-sender">{senderLabel}</div>
                          ) : null}

                          <div
                            className={
                              isOwn
                                ? 'nv-bubble-line nv-bubble-line-own'
                                : 'nv-bubble-line'
                            }
                          >
                            <div
                              className={[
                                'nv-bubble',
                                isOwn ? 'nv-bubble-own' : '',
                                msg.unsent || msg.undecryptable
                                  ? 'nv-bubble-unsent'
                                  : '',
                              ]
                                .filter(Boolean)
                                .join(' ')}
                              onContextMenu={(e) => openMessageMenuFromContext(e, msg.id)}
                            >
                              {msg.unsent ? (
                                <div className="nv-msg-text">Message unsent</div>
                              ) : (
                                <>
                                  {replySource ? (
                                    <div className="nv-quote">
                                      <div className="nv-quote-sender">
                                        {replySource.senderName}
                                      </div>
                                      <div className="nv-quote-text">
                                        {replySource.text}
                                      </div>
                                    </div>
                                  ) : null}

                                  {msg.text ? (
                                    <div className="nv-msg-text">{msg.text}</div>
                                  ) : null}

                                  {msg.attachment ? (
                                    <div className="nv-media-label">
                                      [file] {msg.attachment.name}
                                    </div>
                                  ) : null}

                                  {msg.sticker ? (
                                    <div className="nv-media-label">
                                      [sticker] {msg.sticker.glyph} {msg.sticker.label}
                                    </div>
                                  ) : null}

                                  {msg.sharedLink ? (
                                    <div className="nv-link-box">
                                      {isSafeHttpUrl(msg.sharedLink.url) ? (
                                        <a
                                          className="nv-link-anchor"
                                          href={msg.sharedLink.url.trim()}
                                          target="_blank"
                                          rel="noopener noreferrer"
                                        >
                                          {msg.sharedLink.title || msg.sharedLink.url}
                                        </a>
                                      ) : (
                                        <span>
                                          {msg.sharedLink.title || msg.sharedLink.url}
                                        </span>
                                      )}
                                      {msg.sharedLink.domain ? (
                                        <span className="nv-link-domain">
                                          {msg.sharedLink.domain}
                                        </span>
                                      ) : null}
                                    </div>
                                  ) : null}
                                </>
                              )}

                              <div className="nv-bubble-meta">
                                <span>{formatTimeHM(msg.timestamp)}</span>
                                {!msg.unsent && msg.editedAt !== undefined ? (
                                  <span>edited</span>
                                ) : null}
                                {!msg.unsent && msg.status === 'sending' ? (
                                  <span>Sending…</span>
                                ) : null}
                                {!msg.unsent && msg.status === 'failed' ? (
                                  <>
                                    <span className="nv-msg-failed">
                                      {msg.error ? `Failed: ${msg.error}` : 'Failed'}
                                    </span>
                                    <button
                                      type="button"
                                      className="nv-retry-btn"
                                      aria-label="Retry sending message"
                                      onClick={() => onRetry(msg.id)}
                                    >
                                      Retry
                                    </button>
                                  </>
                                ) : null}
                              </div>
                            </div>

                            <button
                              type="button"
                              className="nv-msg-menu-btn"
                              aria-label="Message actions"
                              onClick={(e) => openMessageMenuFromButton(e, msg.id)}
                            >
                              <MoreIcon />
                            </button>
                          </div>

                          {!msg.unsent && visibleReactions.length > 0 ? (
                            <div className="nv-reactions">
                              {visibleReactions.map((reaction) => {
                                const mine = reaction.userIds.includes(selfId);
                                return (
                                  <button
                                    key={reaction.emoji}
                                    type="button"
                                    className={
                                      mine
                                        ? 'nv-reaction-chip nv-reaction-chip-mine'
                                        : 'nv-reaction-chip'
                                    }
                                    disabled={Boolean(activeChat.e2eeReadOnly)}
                                    aria-label={
                                      mine
                                        ? `Remove ${reaction.emoji} reaction`
                                        : `React with ${reaction.emoji}`
                                    }
                                    onClick={() => {
                                      if (mine) {
                                        onUnreact(msg.id);
                                      } else {
                                        onReact(msg.id, reaction.emoji);
                                      }
                                    }}
                                  >
                                    <span>{reaction.emoji}</span>
                                    <span>{reaction.userIds.length}</span>
                                  </button>
                                );
                              })}
                            </div>
                          ) : null}

                          {seenReaders.length > 0 ? (
                            <div className="nv-seen-by">
                              Seen by {seenReaders.join(', ')}
                            </div>
                          ) : null}
                        </div>
                      </div>
                    </div>
                  );
                })}

                {activeTypingUsers.length > 0 ? (
                  <div className="nv-typing" role="status">
                    {activeTypingUsers.map((uid) => getPersonLabel(uid)).join(', ')}{' '}
                    {activeTypingUsers.length === 1 ? 'is' : 'are'} typing…
                  </div>
                ) : null}
              </div>

              {hasNewBelow ? (
                <button
                  type="button"
                  className="nv-new-msg-btn"
                  aria-label="Jump to newest messages"
                  onClick={scrollToBottom}
                >
                  <ChevronDownIcon />
                  <span>New messages</span>
                </button>
              ) : null}
            </div>

            <div className="nv-composer-area">
              {activeChat.e2eeReadOnly ? (
                <div className="nv-readonly-bar" role="status">
                  <LockIcon />
                  <span>
                    {activeChat.e2eeReason || 'This conversation is read-only.'}
                  </span>
                  {activeChat.e2ee && onSetupEncryption ? (
                    <button
                      type="button"
                      className="nv-readonly-link"
                      disabled={settingUpEncryption}
                      onClick={onSetupEncryption}
                    >
                      {settingUpEncryption
                        ? 'Setting up encrypted chats…'
                        : 'Set up encrypted chats'}
                    </button>
                  ) : null}
                </div>
              ) : (
                <>
                  {activeEditing ? (
                    <div className="nv-mode-bar">
                      <div className="nv-mode-text">
                        <span className="nv-mode-label">Editing</span>
                        <span>{activeEditing.originalText}</span>
                      </div>
                      <button
                        type="button"
                        className="nv-mode-cancel"
                        aria-label="Cancel editing"
                        onClick={() => setEditing(null)}
                      >
                        <CloseIcon />
                      </button>
                    </div>
                  ) : activeReplyTarget ? (
                    <div className="nv-mode-bar">
                      <div className="nv-mode-text">
                        <span className="nv-mode-label">
                          Replying to {getPersonLabel(activeReplyTarget.senderId)}
                        </span>
                        <span>{getMessagePreviewSnippet(activeReplyTarget)}</span>
                      </div>
                      <button
                        type="button"
                        className="nv-mode-cancel"
                        aria-label="Cancel reply"
                        onClick={() =>
                          setReplyByChat((prev) => {
                            const next = { ...prev };
                            delete next[activeChat.id];
                            return next;
                          })
                        }
                      >
                        <CloseIcon />
                      </button>
                    </div>
                  ) : null}

                  <div className="nv-composer">
                    {activeChat.e2ee ? (
                      <button
                        type="button"
                        className="nv-attach-btn"
                        disabled
                        title="Only text can be sent to encrypted chats for now"
                        aria-label="Only text can be sent to encrypted chats for now"
                      >
                        <PaperclipIcon />
                      </button>
                    ) : null}
                    <textarea
                      ref={textareaRef}
                      className="nv-textarea"
                      rows={1}
                      value={composerValue}
                      onChange={(e) => handleComposerChange(e.target.value)}
                      onBlur={() => typingControllerRef.current?.onBlur()}
                      onKeyDown={handleComposerKeyDown}
                      placeholder={
                        activeEditing
                          ? 'Edit message…'
                          : `Message ${getChatLabel(activeChat)}`
                      }
                      aria-label={activeEditing ? 'Edit message' : 'Message input'}
                    />
                    <button
                      type="button"
                      className="nv-send-btn"
                      aria-label={activeEditing ? 'Save edited message' : 'Send message'}
                      disabled={composerValue.trim().length === 0}
                      onClick={handleSubmit}
                    >
                      {activeEditing ? (
                        'Save'
                      ) : (
                        <>
                          <SendIcon />
                          <span>Send</span>
                        </>
                      )}
                    </button>
                  </div>
                </>
              )}
            </div>
          </>
        )}
      </main>

      {renderMenu()}
    </div>
  );
}
