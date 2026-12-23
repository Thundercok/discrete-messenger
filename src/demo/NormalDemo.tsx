import { useCallback, useState } from 'react';
import type { CSSProperties } from 'react';
import { NormalView } from '../normal/NormalView';
import type { Chat, ConnectionState, Message } from '../normal/types';
import {
  BASE_TS,
  EXTRA_CHATS,
  EXTRA_MESSAGES,
  INITIAL_CHATS,
  INITIAL_MESSAGES,
  OLDER_MESSAGES_BY_CHAT,
  PEOPLE_BY_ID,
  SELF_ID,
} from './demoData';

interface PendingConfirm {
  kind: 'unsend' | 'delete';
  messageId: string;
}

function sortChats(chats: Chat[]): Chat[] {
  return [...chats].sort((a, b) => {
    if (a.pinned !== b.pinned) {
      return a.pinned ? -1 : 1;
    }
    return b.lastActivityAt - a.lastActivityAt;
  });
}

export function NormalDemo() {
  const [chats, setChats] = useState<Chat[]>(() => sortChats([...INITIAL_CHATS]));
  const [messages, setMessages] = useState<Message[]>(() => [...INITIAL_MESSAGES]);
  const [activeChatId, setActiveChatId] = useState<string>('c-team');
  const [theme, setTheme] = useState<'light' | 'dark'>('light');
  const [connectionState, setConnectionState] = useState<ConnectionState>('connected');
  const [hasMoreChats, setHasMoreChats] = useState<boolean>(true);
  const [loadingMoreChats, setLoadingMoreChats] = useState<boolean>(false);
  const [loadingOlder, setLoadingOlder] = useState<boolean>(false);
  const [hideNames, setHideNames] = useState<boolean>(false);
  const [settingsOpen, setSettingsOpen] = useState<boolean>(false);
  const [pendingConfirm, setPendingConfirm] = useState<PendingConfirm | null>(null);
  const [nextId, setNextId] = useState<number>(100);

  const getPersonLabel = useCallback(
    (personId: string): string => {
      if (hideNames) {
        if (personId === SELF_ID) {
          return 'me';
        }
        const ids = Object.keys(PEOPLE_BY_ID).filter((id) => id !== SELF_ID);
        const idx = ids.indexOf(personId);
        return idx >= 0 ? String.fromCharCode(97 + idx) : 'u';
      }
      return PEOPLE_BY_ID[personId]?.name ?? personId;
    },
    [hideNames]
  );

  const getChatLabel = useCallback(
    (chat: Chat): string => {
      if (hideNames) {
        const idx = chats.findIndex((c) => c.id === chat.id);
        return `chat ${idx >= 0 ? idx + 1 : 1}`;
      }
      if (chat.name) {
        return chat.name;
      }
      const others = chat.memberIds.filter((id) => id !== SELF_ID);
      if (others.length === 0) {
        return getPersonLabel(SELF_ID);
      }
      return others.map((id) => getPersonLabel(id)).join(', ');
    },
    [chats, hideNames, getPersonLabel]
  );

  const handleSelectChat = useCallback((chatId: string) => {
    setActiveChatId(chatId);
    setChats((prev) =>
      prev.map((c) => (c.id === chatId ? { ...c, unreadCount: 0 } : c))
    );
  }, []);

  const handleLoadMoreChats = useCallback(() => {
    if (!hasMoreChats || loadingMoreChats) {
      return;
    }
    setLoadingMoreChats(true);
    setChats((prev) => sortChats([...prev, ...EXTRA_CHATS]));
    setMessages((prev) => [...prev, ...EXTRA_MESSAGES]);
    setHasMoreChats(false);
    setLoadingMoreChats(false);
  }, [hasMoreChats, loadingMoreChats]);

  const handleLoadOlder = useCallback(() => {
    const active = chats.find((c) => c.id === activeChatId);
    if (!active || !active.hasOlderMessages || loadingOlder) {
      return;
    }
    const older = OLDER_MESSAGES_BY_CHAT[active.id] ?? [];
    setLoadingOlder(true);
    setMessages((prev) => [...older, ...prev]);
    setChats((prev) =>
      prev.map((c) =>
        c.id === active.id ? { ...c, hasOlderMessages: false } : c
      )
    );
    setLoadingOlder(false);
  }, [chats, activeChatId, loadingOlder]);

  const handleSend = useCallback(
    (text: string, replyToId?: string) => {
      if (!activeChatId) {
        return;
      }
      const now = Date.now();
      const id = `msg-${nextId}`;
      setNextId((n) => n + 1);

      const replyTarget = replyToId
        ? messages.find((m) => m.id === replyToId)
        : undefined;

      const nextMsg: Message = {
        id,
        chatId: activeChatId,
        senderId: SELF_ID,
        timestamp: now,
        text,
        status: connectionState === 'connected' ? 'sent' : 'failed',
        error: connectionState === 'connected' ? undefined : 'Offline',
        replyToId: replyTarget?.id,
        replyToSnapshot: replyTarget
          ? { senderId: replyTarget.senderId, text: replyTarget.text }
          : undefined,
        reactions: [],
        seenBy: [],
      };

      setMessages((prev) => [...prev, nextMsg]);
      setChats((prev) =>
        sortChats(
          prev.map((c) =>
            c.id === activeChatId ? { ...c, lastActivityAt: now } : c
          )
        )
      );
    },
    [activeChatId, nextId, messages, connectionState]
  );

  const handleEdit = useCallback((messageId: string, text: string) => {
    const editedAt = Date.now();
    setMessages((prev) =>
      prev.map((m) => (m.id === messageId ? { ...m, text, editedAt } : m))
    );
  }, []);

  const handleRetry = useCallback((messageId: string) => {
    setMessages((prev) =>
      prev.map((m) =>
        m.id === messageId ? { ...m, status: 'sent', error: undefined } : m
      )
    );
  }, []);

  const handleReact = useCallback((messageId: string, emoji: string) => {
    setMessages((prev) =>
      prev.map((m) => {
        if (m.id !== messageId) {
          return m;
        }
        const cleaned = m.reactions
          .map((r) => ({
            ...r,
            userIds: r.userIds.filter((uid) => uid !== SELF_ID),
          }))
          .filter((r) => r.userIds.length > 0);
        const existing = cleaned.find((r) => r.emoji === emoji);
        if (existing) {
          return {
            ...m,
            reactions: cleaned.map((r) =>
              r.emoji === emoji ? { ...r, userIds: [...r.userIds, SELF_ID] } : r
            ),
          };
        }
        return {
          ...m,
          reactions: [...cleaned, { emoji, userIds: [SELF_ID] }],
        };
      })
    );
  }, []);

  const handleUnreact = useCallback((messageId: string) => {
    setMessages((prev) =>
      prev.map((m) => {
        if (m.id !== messageId) {
          return m;
        }
        return {
          ...m,
          reactions: m.reactions
            .map((r) => ({
              ...r,
              userIds: r.userIds.filter((uid) => uid !== SELF_ID),
            }))
            .filter((r) => r.userIds.length > 0),
        };
      })
    );
  }, []);

  const handleUnsend = useCallback((messageId: string) => {
    setPendingConfirm({ kind: 'unsend', messageId });
  }, []);

  const handleDeleteForMe = useCallback((messageId: string) => {
    setPendingConfirm({ kind: 'delete', messageId });
  }, []);

  const executePendingConfirm = () => {
    if (!pendingConfirm) {
      return;
    }
    if (pendingConfirm.kind === 'unsend') {
      setMessages((prev) =>
        prev.map((m) =>
          m.id === pendingConfirm.messageId
            ? {
                ...m,
                unsent: true,
                text: '',
                reactions: [],
                attachment: undefined,
                sticker: undefined,
                sharedLink: undefined,
              }
            : m
        )
      );
    } else {
      setMessages((prev) =>
        prev.filter((m) => m.id !== pendingConfirm.messageId)
      );
    }
    setPendingConfirm(null);
  };

  const handleTogglePin = useCallback((chatId: string) => {
    setChats((prev) =>
      sortChats(
        prev.map((c) => (c.id === chatId ? { ...c, pinned: !c.pinned } : c))
      )
    );
  }, []);

  const handleMute = useCallback((chatId: string, durationMs: number | null) => {
    const until = durationMs === null ? BASE_TS + 365 * 24 * 60 * 60 * 1000 : Date.now() + durationMs;
    setChats((prev) =>
      prev.map((c) => (c.id === chatId ? { ...c, mutedUntil: until } : c))
    );
  }, []);

  const handleUnmute = useCallback((chatId: string) => {
    setChats((prev) =>
      prev.map((c) => (c.id === chatId ? { ...c, mutedUntil: null } : c))
    );
  }, []);

  const handleReconnect = useCallback(() => {
    setConnectionState('connected');
  }, []);

  const simulateIncomingMessage = () => {
    const target = chats.find((c) => c.id === activeChatId);
    if (!target) {
      return;
    }
    const otherSender =
      target.memberIds.find((id) => id !== SELF_ID) ?? 'u-ha';
    const now = Date.now();
    const id = `msg-in-${nextId}`;
    setNextId((n) => n + 1);
    const incoming: Message = {
      id,
      chatId: target.id,
      senderId: otherSender,
      timestamp: now,
      text: 'Tin nhắn mới vừa đến để kiểm tra cuộn màn hình.',
      status: 'sent',
      reactions: [],
      seenBy: [],
    };
    setMessages((prev) => [...prev, incoming]);
    setChats((prev) =>
      sortChats(
        prev.map((c) =>
          c.id === target.id ? { ...c, lastActivityAt: now } : c
        )
      )
    );
  };

  const modalBoxStyle: CSSProperties = {
    position: 'fixed',
    inset: 0,
    zIndex: 100,
    backgroundColor: 'rgba(15, 23, 42, 0.45)',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    fontFamily:
      '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif',
  };

  const cardStyle: CSSProperties = {
    width: '360px',
    maxWidth: '90vw',
    borderRadius: '12px',
    padding: '18px 20px',
    backgroundColor: theme === 'dark' ? '#1f242d' : '#ffffff',
    color: theme === 'dark' ? '#f1f5f9' : '#0f172a',
    border: `1px solid ${theme === 'dark' ? '#334155' : '#e2e8f0'}`,
    boxShadow: '0 12px 32px rgba(0, 0, 0, 0.28)',
  };

  const btnStyle: CSSProperties = {
    padding: '6px 12px',
    borderRadius: '8px',
    border: `1px solid ${theme === 'dark' ? '#475569' : '#cbd5e1'}`,
    backgroundColor: 'transparent',
    color: 'inherit',
    cursor: 'pointer',
    fontSize: '13px',
  };

  return (
    <>
      <NormalView
        selfId={SELF_ID}
        chats={chats}
        messages={messages}
        activeChatId={activeChatId}
        connectionState={connectionState}
        hasMoreChats={hasMoreChats}
        loadingMoreChats={loadingMoreChats}
        loadingOlder={loadingOlder}
        theme={theme}
        getChatLabel={getChatLabel}
        getPersonLabel={getPersonLabel}
        onSelectChat={handleSelectChat}
        onLoadMoreChats={handleLoadMoreChats}
        onLoadOlder={handleLoadOlder}
        onSend={handleSend}
        onEdit={handleEdit}
        onRetry={handleRetry}
        onReact={handleReact}
        onUnreact={handleUnreact}
        onUnsend={handleUnsend}
        onDeleteForMe={handleDeleteForMe}
        onTogglePin={handleTogglePin}
        onMute={handleMute}
        onUnmute={handleUnmute}
        onReconnect={handleReconnect}
        onOpenSettings={() => setSettingsOpen(true)}
        onToggleTheme={() => setTheme((t) => (t === 'light' ? 'dark' : 'light'))}
      />

      {pendingConfirm ? (
        <div style={modalBoxStyle} role="dialog" aria-modal="true">
          <div style={cardStyle}>
            <div style={{ fontWeight: 600, fontSize: '15px', marginBottom: '8px' }}>
              {pendingConfirm.kind === 'unsend'
                ? 'Unsend message?'
                : 'Delete message for you?'}
            </div>
            <div style={{ fontSize: '13px', opacity: 0.8, marginBottom: '16px' }}>
              {pendingConfirm.kind === 'unsend'
                ? 'This replaces the message text for everyone in the demo.'
                : 'This removes the message from your local view.'}
            </div>
            <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '8px' }}>
              <button
                type="button"
                style={btnStyle}
                onClick={() => setPendingConfirm(null)}
              >
                Cancel
              </button>
              <button
                type="button"
                style={{
                  ...btnStyle,
                  backgroundColor: '#dc2626',
                  borderColor: '#dc2626',
                  color: '#ffffff',
                }}
                onClick={executePendingConfirm}
              >
                Confirm
              </button>
            </div>
          </div>
        </div>
      ) : null}

      {settingsOpen ? (
        <div style={modalBoxStyle} role="dialog" aria-modal="true">
          <div style={cardStyle}>
            <div
              style={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                marginBottom: '14px',
              }}
            >
              <span style={{ fontWeight: 600, fontSize: '15px' }}>Demo Host Controls</span>
              <button
                type="button"
                style={btnStyle}
                onClick={() => setSettingsOpen(false)}
              >
                Close
              </button>
            </div>

            <div style={{ marginBottom: '14px' }}>
              <div style={{ fontSize: '12px', opacity: 0.75, marginBottom: '6px' }}>
                Connection state
              </div>
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {(
                  ['connected', 'reconnecting', 'disconnected', 'signed_out'] as const
                ).map((state) => (
                  <button
                    key={state}
                    type="button"
                    style={{
                      ...btnStyle,
                      backgroundColor:
                        connectionState === state ? '#0068d6' : 'transparent',
                      borderColor:
                        connectionState === state ? '#0068d6' : undefined,
                      color: connectionState === state ? '#ffffff' : 'inherit',
                    }}
                    onClick={() => setConnectionState(state)}
                  >
                    {state}
                  </button>
                ))}
              </div>
            </div>

            <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
              <button
                type="button"
                style={btnStyle}
                onClick={() => setHideNames((v) => !v)}
              >
                {hideNames ? 'Show real names' : 'Hide names (test label callbacks)'}
              </button>
              <button
                type="button"
                style={btnStyle}
                onClick={() => setActiveChatId('')}
              >
                Clear active chat (test empty state)
              </button>
              <button
                type="button"
                style={btnStyle}
                onClick={() => {
                  simulateIncomingMessage();
                  setSettingsOpen(false);
                }}
              >
                Simulate incoming message in active chat
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </>
  );
}
