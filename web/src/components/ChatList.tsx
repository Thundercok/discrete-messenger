import type { Chat } from '../backend';
import { backend } from '../backend';

interface ChatListProps {
  chats: Chat[];
  activeChatId: string;
  draftsByChat: Record<string, string>;
  hasMoreChats: boolean;
  loadingMoreChats: boolean;
  theme: 'dark' | 'light';
  hideNames: boolean;
  getChatLabel: (chat: Chat) => string;
  onSelectChat: (chatId: string) => void;
  onChatContextMenu: (chat: Chat, x: number, y: number) => void;
  onLoadMoreChats: () => void;
  onOpenPicker: () => void;
  onToggleTheme: () => void;
  onToggleHideNames: () => void;
  onOpenSettings: () => void;
  onLock: () => void;
}

export function ChatList({
  chats,
  activeChatId,
  draftsByChat,
  hasMoreChats,
  loadingMoreChats,
  theme,
  hideNames,
  getChatLabel,
  onSelectChat,
  onChatContextMenu,
  onLoadMoreChats,
  onOpenPicker,
  onToggleTheme,
  onToggleHideNames,
  onOpenSettings,
  onLock,
}: ChatListProps) {
  const pinnedChats = chats.filter((c) => c.pinned);
  const regularChats = chats.filter((c) => !c.pinned);

  const renderChatRow = (chat: Chat) => {
    const isActive = chat.id === activeChatId;
    const displayName = getChatLabel(chat);
    const muted = backend.isChatMuted(chat);
    const hasDraft = (draftsByChat[chat.id] ?? '').trim().length > 0 && !isActive;

    return (
      <button
        key={chat.id}
        type="button"
        onClick={() => onSelectChat(chat.id)}
        onContextMenu={(e) => {
          e.preventDefault();
          onChatContextMenu(chat, e.clientX, e.clientY);
        }}
        className={`w-full text-left px-3 py-2 flex items-center justify-between gap-2 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
          isActive
            ? 'bg-zinc-200/80 text-zinc-950 dark:bg-zinc-800/90 dark:text-zinc-50'
            : 'text-zinc-700 hover:bg-zinc-200/40 dark:text-zinc-300 dark:hover:bg-zinc-800/40'
        }`}
      >
        <span className="min-w-0 flex items-center gap-1.5">
          <span
            className={`w-2.5 shrink-0 ${
              isActive
                ? 'text-sky-700 dark:text-sky-400 font-semibold'
                : 'text-transparent'
            }`}
            aria-hidden="true"
          >
            &gt;
          </span>
          <span
            className={`truncate ${
              chat.unreadCount > 0 && !isActive ? 'font-semibold text-zinc-950 dark:text-zinc-50' : ''
            }`}
            title={displayName}
          >
            {displayName}
          </span>
          {chat.e2eeReadOnly && (
            <span className="shrink-0 text-[11px] text-zinc-500 dark:text-zinc-400">
              [e2ee]
            </span>
          )}
        </span>

        <span className="shrink-0 flex items-center gap-2 text-[11px] tabular-nums">
          {hasDraft && (
            <span className="text-amber-700 dark:text-amber-400">draft</span>
          )}
          {chat.pinned && (
            <span className="text-zinc-500 dark:text-zinc-400">pin</span>
          )}
          {muted && (
            <span className="text-zinc-500 dark:text-zinc-500">muted</span>
          )}
          {chat.unreadCount > 0 && (
            <span
              className={`font-semibold ${
                muted
                  ? 'text-zinc-500 dark:text-zinc-400'
                  : 'text-sky-700 dark:text-sky-400'
              }`}
              aria-label={`${chat.unreadCount} unread`}
            >
              {chat.unreadCount}
            </span>
          )}
        </span>
      </button>
    );
  };

  return (
    <aside
      aria-label="Chats"
      className="w-64 lg:w-72 shrink-0 h-full flex flex-col border-r border-zinc-200 bg-zinc-100/70 dark:border-zinc-800 dark:bg-[#16181b]"
    >
      <div className="px-3 py-2.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2">
        <span className="text-xs font-semibold text-zinc-700 dark:text-zinc-300 whitespace-nowrap shrink-0">
          Chats
        </span>
        <div className="flex items-center gap-3 text-xs">
          <button
            type="button"
            onClick={onOpenPicker}
            className="text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 transition-colors whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:underline"
            title="Jump to chat (Ctrl+O)"
          >
            Ctrl+O
          </button>
          <button
            type="button"
            onClick={onToggleTheme}
            className="text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 transition-colors whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:underline"
          >
            {theme === 'dark' ? 'Light' : 'Dark'}
          </button>
        </div>
      </div>

      <div className="flex-1 overflow-y-auto py-1">
        {pinnedChats.length > 0 && (
          <div>{pinnedChats.map(renderChatRow)}</div>
        )}
        {pinnedChats.length > 0 && regularChats.length > 0 && (
          <div className="my-1 border-t border-zinc-200 dark:border-zinc-800" />
        )}
        <div>{regularChats.map(renderChatRow)}</div>
      </div>

      {hasMoreChats && (
        <div className="border-t border-zinc-200 dark:border-zinc-800 p-2">
          <button
            type="button"
            onClick={onLoadMoreChats}
            disabled={loadingMoreChats}
            className="w-full py-1.5 px-2 text-xs text-zinc-600 hover:text-zinc-950 hover:bg-zinc-200/50 dark:text-zinc-400 dark:hover:text-zinc-100 dark:hover:bg-zinc-800/60 disabled:opacity-50 transition-colors whitespace-nowrap focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500"
          >
            {loadingMoreChats ? 'Loading more chats…' : 'Load more chats'}
          </button>
        </div>
      )}

      <div className="border-t border-zinc-200 dark:border-zinc-800 px-3 py-2 flex items-center justify-between gap-2 text-xs">
        <button
          type="button"
          onClick={onToggleHideNames}
          className={`transition-colors whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:underline ${
            hideNames
              ? 'text-sky-700 dark:text-sky-400 font-semibold'
              : 'text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100'
          }`}
        >
          {hideNames ? 'Names hidden' : 'Hide names'}
        </button>
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={onOpenSettings}
            className="text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 transition-colors whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:underline"
          >
            Settings
          </button>
          <button
            type="button"
            onClick={onLock}
            title="Lock (Esc)"
            className="text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 transition-colors whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:underline"
          >
            Lock
          </button>
        </div>
      </div>
    </aside>
  );
}
