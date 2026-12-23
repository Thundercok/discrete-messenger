import { useEffect, useMemo, useRef, useState } from 'react';
import type { Chat } from '../backend';
import { backend } from '../backend';
import { vietnameseIncludes } from '../utils/vietnameseSearch';

interface ChatPickerModalProps {
  open: boolean;
  chats: Chat[];
  activeChatId: string;
  getChatLabel: (chat: Chat) => string;
  onSelect: (chatId: string) => void;
  onClose: () => void;
  sheetMode?: boolean;
  hasMoreChats?: boolean;
  loadingMoreChats?: boolean;
  onLoadMoreChats?: () => void;
}

export function ChatPickerModal({
  open,
  chats,
  activeChatId,
  getChatLabel,
  onSelect,
  onClose,
  sheetMode = false,
  hasMoreChats = false,
  loadingMoreChats = false,
  onLoadMoreChats,
}: ChatPickerModalProps) {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const selectedOnCloseRef = useRef(false);
  const wasOpenRef = useRef(false);

  const matches = useMemo(() => {
    return chats.filter((chat) => {
      const name = getChatLabel(chat);
      return vietnameseIncludes(name, query);
    });
  }, [chats, query, getChatLabel]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      selectedOnCloseRef.current = false;
      previousFocusRef.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      setQuery('');
      setSelectedIndex(0);
      requestAnimationFrame(() => {
        inputRef.current?.focus();
      });
    } else if (!open && wasOpenRef.current) {
      const prev = previousFocusRef.current;
      previousFocusRef.current = null;
      if (!selectedOnCloseRef.current && prev && prev.isConnected) {
        prev.focus();
      }
    }
    wasOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    setSelectedIndex((prev) => {
      if (matches.length === 0) return 0;
      return Math.min(prev, matches.length - 1);
    });
  }, [matches.length]);

  if (!open) return null;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (matches.length > 0) {
        setSelectedIndex((prev) => (prev + 1) % matches.length);
      }
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (matches.length > 0) {
        setSelectedIndex((prev) => (prev - 1 + matches.length) % matches.length);
      }
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      const chosen = matches[selectedIndex];
      if (chosen) {
        selectedOnCloseRef.current = true;
        onSelect(chosen.id);
        onClose();
      }
    }
  };

  if (sheetMode) {
    return (
      <div
        className="fixed inset-0 z-50 bg-black/25 flex items-start justify-center pt-20 px-4"
        onMouseDown={(e) => {
          if (e.target === e.currentTarget) {
            onClose();
          }
        }}
        role="dialog"
        aria-modal="true"
        aria-label="All sheets"
      >
        <div
          className="w-full max-w-md border border-[#d2d0ce] bg-white shadow-lg text-[#242424]"
          style={{
            fontFamily:
              "'Segoe UI', -apple-system, BlinkMacSystemFont, sans-serif",
          }}
        >
          <div className="px-3 py-2 border-b border-[#e1dfdd] flex items-center gap-2 bg-[#f3f2f1]">
            <input
              ref={inputRef}
              type="text"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setSelectedIndex(0);
              }}
              onKeyDown={handleKeyDown}
              placeholder="Find sheet…"
              aria-label="Find sheet"
              className="flex-1 bg-white border border-[#c8c6c4] px-2 py-1 text-[12px] text-[#242424] placeholder:text-[#8a8886] focus:outline-none focus:border-[#107c41]"
            />
            <button
              type="button"
              aria-label="Close sheet picker"
              onClick={onClose}
              className="text-[11px] text-[#605e5c] hover:text-[#242424] px-1.5 rounded-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
            >
              Esc
            </button>
          </div>

          <div className="max-h-72 overflow-y-auto py-1">
            {matches.length === 0 ? (
              <div className="px-3 py-4 text-[12px] text-[#8a8886]">
                No matching sheets.
              </div>
            ) : (
              matches.map((chat, idx) => {
                const displayName = getChatLabel(chat);
                const isHighlighted = idx === selectedIndex;
                const isActive = chat.id === activeChatId;
                const muted = backend.isChatMuted(chat);

                return (
                  <button
                    key={chat.id}
                    type="button"
                    aria-label={displayName}
                    onMouseEnter={() => setSelectedIndex(idx)}
                    onClick={() => {
                      selectedOnCloseRef.current = true;
                      onSelect(chat.id);
                      onClose();
                    }}
                    className={`w-full text-left px-3 py-1.5 flex items-center justify-between gap-2 text-[12px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[#107c41] ${
                      isHighlighted
                        ? 'bg-[#e1f0e7] text-[#107c41]'
                        : 'text-[#323130] hover:bg-[#f3f2f1]'
                    }`}
                  >
                    <span
                      className={`min-w-0 truncate ${
                        chat.unreadCount > 0 || isActive ? 'font-semibold' : ''
                      }`}
                    >
                      {displayName}
                      {isActive && (
                        <span className="ml-2 text-[11px] font-normal text-[#605e5c]">
                          (active)
                        </span>
                      )}
                    </span>

                    <span className="shrink-0 flex items-center gap-2 text-[11px] tabular-nums text-[#605e5c]">
                      {chat.pinned && <span>pinned</span>}
                      {muted && <span>muted</span>}
                      {chat.unreadCount > 0 && (
                        <span className="font-semibold text-[#107c41]">
                          ({chat.unreadCount})
                        </span>
                      )}
                    </span>
                  </button>
                );
              })
            )}
          </div>

          {hasMoreChats && onLoadMoreChats && (
            <div className="border-t border-[#e1dfdd] px-3 py-2 bg-[#faf9f8] flex justify-end">
              <button
                type="button"
                aria-label="Load more sheets"
                disabled={loadingMoreChats}
                onClick={onLoadMoreChats}
                className="text-[11px] text-[#107c41] hover:underline disabled:opacity-50 px-1 rounded-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
              >
                {loadingMoreChats ? 'Loading…' : 'Load more sheets'}
              </button>
            </div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div
      className="fixed inset-0 z-50 bg-black/40 flex items-start justify-center pt-20 px-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
      role="dialog"
      aria-modal="true"
      aria-label="Jump to chat"
    >
      <div className="w-full max-w-md border border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b] shadow-lg">
        <div className="px-3 py-2 border-b border-zinc-200 dark:border-zinc-800 flex items-center gap-2">
          <span className="text-xs text-zinc-500 dark:text-zinc-400 select-none">
            &gt;
          </span>
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            onKeyDown={handleKeyDown}
            placeholder="Switch chat by name…"
            aria-label="Search chats by name"
            className="flex-1 bg-transparent text-[13px] text-zinc-900 dark:text-zinc-100 placeholder:text-zinc-400 dark:placeholder:text-zinc-600 focus:outline-none"
          />
          <span className="text-[11px] text-zinc-500 dark:text-zinc-500 whitespace-nowrap">
            Esc
          </span>
        </div>

        <div className="max-h-72 overflow-y-auto py-1">
          {matches.length === 0 ? (
            <div className="px-3 py-4 text-xs text-zinc-500 dark:text-zinc-500">
              No matching chats.
            </div>
          ) : (
            matches.map((chat, idx) => {
              const displayName = getChatLabel(chat);
              const isHighlighted = idx === selectedIndex;
              const isActive = chat.id === activeChatId;
              const muted = backend.isChatMuted(chat);

              return (
                <button
                  key={chat.id}
                  type="button"
                  aria-label={displayName}
                  onMouseEnter={() => setSelectedIndex(idx)}
                  onClick={() => {
                    selectedOnCloseRef.current = true;
                    onSelect(chat.id);
                    onClose();
                  }}
                  className={`w-full text-left px-3 py-1.5 flex items-center justify-between gap-2 text-[13px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-sky-500 ${
                    isHighlighted
                      ? 'bg-zinc-200 dark:bg-zinc-800 text-zinc-950 dark:text-zinc-50'
                      : 'text-zinc-700 dark:text-zinc-300'
                  }`}
                >
                  <span className="min-w-0 truncate">
                    <span className="mr-1.5 text-sky-700 dark:text-sky-400">
                      {isHighlighted ? '>' : ' '}
                    </span>
                    {displayName}
                    {isActive && (
                      <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-500">
                        (current)
                      </span>
                    )}
                  </span>

                  <span className="shrink-0 flex items-center gap-2 text-[11px] tabular-nums text-zinc-500 dark:text-zinc-400">
                    {chat.pinned && <span>pin</span>}
                    {muted && <span>muted</span>}
                    {chat.unreadCount > 0 && (
                      <span className="font-semibold text-sky-700 dark:text-sky-400">
                        {chat.unreadCount}
                      </span>
                    )}
                  </span>
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
