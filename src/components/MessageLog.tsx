import { useEffect, useLayoutEffect, useRef } from 'react';
import type { Chat, Message } from '../backend';

interface MessageLogProps {
  chat: Chat;
  messages: Message[];
  selfId: string;
  getPersonLabel: (personId: string) => string;
  loadingOlder: boolean;
  highlightedMessageId: string | null;
  onLoadOlder: () => void;
  onMessageContextMenu: (
    message: Message,
    indexFromNewest: number,
    x: number,
    y: number,
  ) => void;
}

function formatTime(timestamp: number): string {
  const d = new Date(timestamp);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function formatDayKey(timestamp: number): string {
  const d = new Date(timestamp);
  const yyyy = d.getFullYear();
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${yyyy}-${mm}-${dd}`;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function truncateSingleLine(text: string, maxLen = 72): string {
  const single = text.replace(/\s+/g, ' ').trim();
  if (single.length <= maxLen) return single;
  return `${single.slice(0, maxLen - 1)}…`;
}

export function MessageLog({
  chat,
  messages,
  selfId,
  getPersonLabel,
  loadingOlder,
  highlightedMessageId,
  onLoadOlder,
  onMessageContextMenu,
}: MessageLogProps) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const rowRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const prevChatIdRef = useRef<string>(chat.id);
  const prevFirstIdRef = useRef<string | undefined>(messages[0]?.id);
  const prevLastIdRef = useRef<string | undefined>(messages[messages.length - 1]?.id);
  const prevScrollHeightRef = useRef<number>(0);

  // Preserve scroll position when prepending older messages; scroll to bottom on chat switch or new appended message
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;

    const firstId = messages[0]?.id;
    const lastId = messages[messages.length - 1]?.id;
    const chatChanged = prevChatIdRef.current !== chat.id;
    const prepended =
      !chatChanged &&
      prevFirstIdRef.current !== undefined &&
      firstId !== prevFirstIdRef.current &&
      lastId === prevLastIdRef.current;
    const appended =
      !chatChanged &&
      lastId !== prevLastIdRef.current;

    if (chatChanged) {
      el.scrollTop = el.scrollHeight;
    } else if (prepended) {
      const delta = el.scrollHeight - prevScrollHeightRef.current;
      el.scrollTop = Math.max(0, el.scrollTop + delta);
    } else if (appended) {
      el.scrollTop = el.scrollHeight;
    }

    prevChatIdRef.current = chat.id;
    prevFirstIdRef.current = firstId;
    prevLastIdRef.current = lastId;
    prevScrollHeightRef.current = el.scrollHeight;
  }, [chat.id, messages]);

  useEffect(() => {
    const el = scrollRef.current;
    if (el) {
      prevScrollHeightRef.current = el.scrollHeight;
    }
  });

  useEffect(() => {
    if (!highlightedMessageId) return;
    const row = rowRefs.current[highlightedMessageId];
    if (row) {
      row.scrollIntoView({ block: 'center', behavior: 'smooth' });
    }
  }, [highlightedMessageId]);

  const handleLoadOlderClick = () => {
    if (scrollRef.current) {
      prevScrollHeightRef.current = scrollRef.current.scrollHeight;
    }
    onLoadOlder();
  };

  // Find latest outgoing sent message with seenBy for "Seen by" line
  let latestSeenMsgId: string | null = null;
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const m = messages[i];
    if (m.senderId === selfId && m.status === 'sent' && !m.unsent && m.seenBy.length > 0) {
      latestSeenMsgId = m.id;
      break;
    }
  }

  const typingNames = chat.typingUserIds
    .filter((id) => id !== selfId)
    .map((id) => getPersonLabel(id));

  return (
    <div
      ref={scrollRef}
      className="flex-1 overflow-y-auto px-4 py-3 space-y-1.5"
      role="log"
      aria-live="polite"
    >
      <div className="pb-2">
        {chat.hasOlderMessages ? (
          <button
            type="button"
            onClick={handleLoadOlderClick}
            disabled={loadingOlder}
            className="text-xs text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 underline underline-offset-4 disabled:opacity-50 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500"
          >
            {loadingOlder ? 'Loading older messages…' : 'Load older messages'}
          </button>
        ) : (
          <div className="text-xs text-zinc-500 dark:text-zinc-500">
            --- beginning of log ---
          </div>
        )}
      </div>

      {messages.map((msg, idx) => {
        const indexFromNewest = messages.length - idx;
        const prevMsg = idx > 0 ? messages[idx - 1] : null;
        const dayKey = formatDayKey(msg.timestamp);
        const showDaySeparator =
          prevMsg !== null && formatDayKey(prevMsg.timestamp) !== dayKey;

        const senderName = getPersonLabel(msg.senderId);
        const isSelf = msg.senderId === selfId;
        const isHighlighted = msg.id === highlightedMessageId;

        const seenNames =
          msg.id === latestSeenMsgId
            ? msg.seenBy
                .filter((id) => id !== selfId)
                .map((id) => getPersonLabel(id))
            : [];

        return (
          <div
            key={msg.id}
            ref={(node) => {
              rowRefs.current[msg.id] = node;
            }}
          >
            {showDaySeparator && (
              <div className="my-2 text-xs text-zinc-500 dark:text-zinc-500 tabular-nums">
                --- {dayKey} ---
              </div>
            )}

            <div
              onContextMenu={(e) => {
                e.preventDefault();
                onMessageContextMenu(msg, indexFromNewest, e.clientX, e.clientY);
              }}
              className={`flex items-baseline gap-3 py-0.5 px-1 -mx-1 transition-colors ${
                isHighlighted
                  ? 'bg-sky-500/15 dark:bg-sky-400/15'
                  : 'hover:bg-zinc-100/80 dark:hover:bg-zinc-800/35'
              }`}
            >
              <span className="w-12 shrink-0 text-xs text-zinc-500 dark:text-zinc-500 tabular-nums select-none">
                {formatTime(msg.timestamp)}
              </span>

              <span
                className={`w-20 sm:w-24 shrink-0 truncate text-right font-semibold ${
                  isSelf
                    ? 'text-sky-700 dark:text-sky-400'
                    : 'text-zinc-800 dark:text-zinc-200'
                }`}
                title={senderName}
              >
                {senderName}
              </span>

              <div className="flex-1 min-w-0">
                {msg.unsent ? (
                  <div className="text-xs text-zinc-500 dark:text-zinc-500">
                    [message unsent]
                  </div>
                ) : (
                  <>
                    {msg.replyToSnapshot && (
                      <div className="text-xs text-zinc-500 dark:text-zinc-400 mb-0.5 truncate">
                        {'↩ '}
                        {getPersonLabel(msg.replyToSnapshot.senderId)}
                        {': '}
                        {truncateSingleLine(msg.replyToSnapshot.text)}
                      </div>
                    )}

                    {msg.text.length > 0 && (
                      <div className="whitespace-pre-wrap break-words text-zinc-900 dark:text-zinc-100">
                        {msg.text}
                        {msg.editedAt && (
                          <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-500">
                            (edited)
                          </span>
                        )}
                        {isSelf && msg.status === 'sending' && (
                          <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-400">
                            sending…
                          </span>
                        )}
                        {isSelf && msg.status === 'sent' && (
                          <span className="ml-2 text-xs text-zinc-400 dark:text-zinc-600">
                            sent
                          </span>
                        )}
                        {isSelf && msg.status === 'failed' && (
                          <span className="ml-2 text-xs font-medium text-red-700 dark:text-red-400">
                            failed{msg.error ? `: ${msg.error}` : ''}
                          </span>
                        )}
                      </div>
                    )}

                    {msg.sticker && (
                      <div className="text-zinc-700 dark:text-zinc-300 mt-0.5">
                        <span className="text-xs text-zinc-500 dark:text-zinc-400">
                          [sticker]{' '}
                        </span>
                        <span>{msg.sticker.glyph}</span>
                        <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-500">
                          ({msg.sticker.label})
                        </span>
                      </div>
                    )}

                    {msg.attachment && (
                      <div className="text-xs text-zinc-700 dark:text-zinc-300 mt-0.5">
                        <span className="text-zinc-500 dark:text-zinc-400">
                          [attachment]{' '}
                        </span>
                        <span className="font-medium">{msg.attachment.name}</span>
                        <span className="text-zinc-500 dark:text-zinc-500">
                          {' · '}
                          {formatBytes(msg.attachment.sizeBytes)}
                          {' · '}
                          {msg.attachment.mimeType}
                        </span>
                      </div>
                    )}

                    {msg.sharedLink && (
                      <div className="text-xs text-zinc-700 dark:text-zinc-300 mt-0.5 break-all">
                        <span className="text-zinc-500 dark:text-zinc-400">
                          [link]{' '}
                        </span>
                        <span className="font-medium">{msg.sharedLink.title}</span>
                        <span className="text-zinc-500 dark:text-zinc-500">
                          {' — '}
                          {msg.sharedLink.domain}
                          {' · '}
                          {msg.sharedLink.url}
                        </span>
                      </div>
                    )}

                    {msg.reactions.length > 0 && (
                      <div className="mt-0.5 flex flex-wrap items-center gap-3 text-xs text-zinc-600 dark:text-zinc-400 tabular-nums">
                        {msg.reactions.map((r) => (
                          <span key={r.emoji}>
                            {r.emoji} {r.userIds.length}
                          </span>
                        ))}
                      </div>
                    )}

                    {seenNames.length > 0 && (
                      <div className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-500">
                        Seen by {seenNames.join(', ')}
                      </div>
                    )}
                  </>
                )}
              </div>
            </div>
          </div>
        );
      })}

      {typingNames.length > 0 && (
        <div className="flex items-baseline gap-3 pt-1 text-xs text-zinc-500 dark:text-zinc-400">
          <span className="w-12 shrink-0" aria-hidden="true" />
          <span className="w-20 sm:w-24 shrink-0" aria-hidden="true" />
          <span>
            {typingNames.join(', ')}{' '}
            {typingNames.length === 1 ? 'is' : 'are'} typing…
          </span>
        </div>
      )}
    </div>
  );
}
