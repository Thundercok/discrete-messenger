import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type UIEvent,
} from 'react';
import type { Chat, Message } from '../backendTypes';
import { disguiseText } from '../disguise/disguise';
import { TypingController } from '../utils/typing';
import { SheetShell, type SheetTabItem } from './SheetShell';
import { filterRows, messageRows, type Row } from './rows';

const COLS = ['A', 'B', 'C', 'D'];
const HEADERS = ['Time', 'From', 'Message', 'Status'];
const MAX_VISIBLE_TABS = 8;
const MIN_GRID_ROWS = 28;

export interface EditingTarget {
  messageId: string;
  rowNum: number;
}

export interface ChatSheetProps {
  title: string;
  activeChat: Chat | undefined;
  messages: Message[];
  selfId: string;
  getPersonLabel: (id: string) => string;
  draft: string;
  onDraftChange: (value: string) => void;
  onSend: (text: string, replyToId?: string) => void;
  onRetry?: (messageId: string) => void;
  editingTarget?: EditingTarget | null;
  onCommitEdit?: (messageId: string, newText: string) => void;
  onCancelEdit?: () => void;
  replyToId?: string | null;
  onCancelReply?: () => void;
  tabs: SheetTabItem[];
  hasMoreTabs: boolean;
  onTab: (id: string) => void;
  onTabContextMenu: (tab: SheetTabItem, e: MouseEvent) => void;
  onMoreTabs: () => void;
  onRowContextMenu: (row: Row, msg: Message, e: MouseEvent) => void;
  onLoadOlder: () => void;
  loadingOlder?: boolean;
  status: string;
  statusText?: string | null;
  statusNotice?: string | null;
  onStatusClick: () => void;
  onSettingsClick: () => void;
  onTyping?: (chatId: string, typing: boolean) => void;
  onSetupEncryption?: () => void;
  settingUpEncryption?: boolean;
  signingOut?: boolean;
  logoutError?: string | null;
  onRetryLogout?: () => void;
  onDismissLogoutError?: () => void;
  savedScrollTop?: number;
  onScrollTopChange?: (chatId: string, scrollTop: number) => void;
}

export function ChatSheet({
  title,
  activeChat,
  messages,
  selfId,
  getPersonLabel,
  draft,
  onDraftChange,
  onSend,
  onRetry,
  editingTarget,
  onCommitEdit,
  onCancelEdit,
  replyToId,
  onCancelReply,
  tabs,
  hasMoreTabs,
  onTab,
  onTabContextMenu,
  onMoreTabs,
  onRowContextMenu,
  onLoadOlder,
  loadingOlder = false,
  status,
  statusText,
  statusNotice,
  onStatusClick,
  onSettingsClick,
  onTyping,
  onSetupEncryption,
  settingUpEncryption = false,
  signingOut = false,
  logoutError,
  onRetryLogout,
  onDismissLogoutError,
  savedScrollTop,
  onScrollTopChange,
}: ChatSheetProps) {
  const [searchQuery, setSearchQuery] = useState('');
  const [tabOffset, setTabOffset] = useState(0);
  const [flashedRow, setFlashedRow] = useState<number | null>(null);
  const [selected, setSelected] = useState<{ row: number; col: number } | null>(
    null,
  );

  const formulaInputRef = useRef<HTMLTextAreaElement | null>(null);
  const scrollHostRef = useRef<HTMLDivElement | null>(null);
  const bottomRef = useRef<HTMLTableRowElement | null>(null);
  const prevTopRef = useRef<{ scrollHeight: number; count: number; chatId: string }>({
    scrollHeight: 0,
    count: 0,
    chatId: '',
  });

  const allRows = useMemo(
    () => messageRows(messages, getPersonLabel, selfId),
    [messages, getPersonLabel, selfId],
  );

  const rows = useMemo(
    () => filterRows(allRows, searchQuery),
    [allRows, searchQuery],
  );

  const msgById = useMemo(() => {
    const map = new Map<string, Message>();
    for (const m of messages) map.set(m.id, m);
    return map;
  }, [messages]);

  const draftRowNum = allRows.length + 2;
  const isReadOnlyChat = Boolean(activeChat?.e2eeReadOnly);
  const isEditing = Boolean(editingTarget);

  const onTypingRef = useRef(onTyping);
  onTypingRef.current = onTyping;
  const typingCtrl = useMemo(
    () => new TypingController((chatId, typing) => onTypingRef.current?.(chatId, typing)),
    [],
  );
  const prevReadOnlyRef = useRef<{ chatId: string; readOnly: boolean }>({
    chatId: activeChat?.id ?? '',
    readOnly: isReadOnlyChat,
  });

  useEffect(() => {
    return () => {
      typingCtrl.stop();
    };
  }, [typingCtrl]);

  useEffect(() => {
    typingCtrl.onSwitchChat(activeChat?.id ?? null);
  }, [activeChat?.id, typingCtrl]);

  useEffect(() => {
    const chatId = activeChat?.id ?? '';
    const prev = prevReadOnlyRef.current;
    if (isReadOnlyChat) {
      typingCtrl.stop();
    } else if (prev.chatId === chatId && prev.readOnly && !isReadOnlyChat) {
      requestAnimationFrame(() => {
        formulaInputRef.current?.focus();
      });
    }
    prevReadOnlyRef.current = { chatId, readOnly: isReadOnlyChat };
  }, [activeChat?.id, isReadOnlyChat, typingCtrl]);

  // Keep active tab visible and focus composer when switching chats
  useEffect(() => {
    setSelected(null);
    setSearchQuery('');
    if (!activeChat) return;
    if (!activeChat.e2eeReadOnly) {
      requestAnimationFrame(() => {
        formulaInputRef.current?.focus();
      });
    }
    const idx = tabs.findIndex((t) => t.id === activeChat.id);
    if (idx >= 0) {
      setTabOffset((prev) => {
        if (idx < prev) return idx;
        if (idx >= prev + MAX_VISIBLE_TABS) return idx - MAX_VISIBLE_TABS + 1;
        return prev;
      });
    }
  }, [activeChat?.id]);

  // Clamp tabOffset when tabs shrink
  useEffect(() => {
    const maxOffset = Math.max(0, tabs.length - MAX_VISIBLE_TABS);
    setTabOffset((prev) => Math.min(prev, maxOffset));
  }, [tabs.length]);

  // Focus formula bar when entering Edit or Reply mode
  useEffect(() => {
    if (editingTarget || replyToId) {
      requestAnimationFrame(() => {
        const el = formulaInputRef.current;
        if (el) {
          el.focus();
          el.setSelectionRange(el.value.length, el.value.length);
        }
      });
    }
  }, [editingTarget, replyToId]);

  // Preserve scroll position when prepending older messages or returning from cover; scroll to bottom on new chat or new tail message
  useLayoutEffect(() => {
    const host = scrollHostRef.current;
    const chatId = activeChat?.id ?? '';
    const prev = prevTopRef.current;
    if (host) {
      if (
        prev.chatId === chatId &&
        allRows.length > prev.count &&
        host.scrollTop < 60 &&
        prev.scrollHeight > 0
      ) {
        const delta = host.scrollHeight - prev.scrollHeight;
        if (delta > 0) {
          host.scrollTop += delta;
        }
      } else if (prev.chatId !== chatId) {
        if (savedScrollTop !== undefined) {
          host.scrollTop = savedScrollTop;
        } else {
          bottomRef.current?.scrollIntoView({ block: 'end' });
        }
      } else if (allRows.length > prev.count) {
        bottomRef.current?.scrollIntoView({ block: 'end' });
      }
      prevTopRef.current = {
        scrollHeight: host.scrollHeight,
        count: allRows.length,
        chatId,
      };
    }
  }, [activeChat?.id, allRows.length, savedScrollTop]);

  useEffect(() => {
    if (flashedRow === null) return;
    const t = setTimeout(() => setFlashedRow(null), 1600);
    return () => clearTimeout(t);
  }, [flashedRow]);

  const selRow = isEditing
    ? editingTarget!.rowNum
    : (selected?.row ?? draftRowNum);
  const selCol = isEditing ? 2 : (selected?.col ?? 2);
  const isDraftSelected =
    !isEditing && (selected === null || selected.row === draftRowNum);
  const inspectedRow =
    !isEditing && !isDraftSelected && selRow >= 2
      ? allRows.find((r) => r.n === selRow)
      : undefined;

  const nameBox = `${COLS[selCol] ?? 'C'}${selRow}`;
  const formulaReadOnly = isEditing
    ? false
    : isDraftSelected
      ? isReadOnlyChat || !activeChat
      : true;

  const formula = isEditing
    ? draft
    : inspectedRow
      ? selCol === 0
        ? inspectedRow.time
        : selCol === 1
          ? inspectedRow.from
          : selCol === 3
            ? inspectedRow.status
            : inspectedRow.fullText
      : draft;

  const formulaPlaceholder = isEditing
    ? `Edit C${editingTarget!.rowNum} (Enter to save, Esc to cancel)`
    : isReadOnlyChat
      ? (activeChat?.e2eeReason ?? 'This chat is read-only.')
      : replyToId
        ? 'Type reply (Enter to send, Esc to cancel)…'
        : undefined;

  const handleFormulaEnter = () => {
    if (isEditing && editingTarget && onCommitEdit) {
      const trimmed = draft.trim();
      if (!trimmed) return;
      onCommitEdit(editingTarget.messageId, draft);
      return;
    }
    if (!isDraftSelected || isReadOnlyChat || !activeChat) return;
    const trimmed = draft.trim();
    if (!trimmed) return;
    typingCtrl.onSend();
    onSend(draft, replyToId ?? undefined);
    onDraftChange('');
    onCancelReply?.();
  };

  const handleFormulaEscape = (): boolean => {
    if (isEditing && onCancelEdit) {
      onCancelEdit();
      return true;
    }
    if (replyToId && onCancelReply) {
      onCancelReply();
      return true;
    }
    if (!isDraftSelected) {
      setSelected(null);
      return true;
    }
    return false;
  };

  const handleScroll = (e: UIEvent<HTMLDivElement>) => {
    if (activeChat) {
      onScrollTopChange?.(activeChat.id, e.currentTarget.scrollTop);
    }
    if (
      e.currentTarget.scrollTop === 0 &&
      activeChat?.hasOlderMessages &&
      !loadingOlder &&
      !searchQuery.trim()
    ) {
      onLoadOlder();
    }
  };

  const handleGridKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      if (handleFormulaEscape()) {
        e.preventDefault();
        e.stopPropagation();
      }
      return;
    }

    if (e.key === 'ArrowUp') {
      e.preventDefault();
      setSelected({ row: Math.max(1, selRow - 1), col: selCol });
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      const nextRow = Math.min(draftRowNum, selRow + 1);
      setSelected(nextRow === draftRowNum ? null : { row: nextRow, col: selCol });
      return;
    }
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      setSelected({ row: selRow, col: Math.max(0, selCol - 1) });
      return;
    }
    if (e.key === 'ArrowRight') {
      e.preventDefault();
      setSelected({ row: selRow, col: Math.min(COLS.length - 1, selCol + 1) });
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      formulaInputRef.current?.focus();
      return;
    }

    // Typing any printable character while focused on the grid jumps straight to the draft formula bar
    if (
      !e.ctrlKey &&
      !e.metaKey &&
      !e.altKey &&
      e.key.length === 1 &&
      !isReadOnlyChat &&
      activeChat
    ) {
      setSelected(null);
      formulaInputRef.current?.focus();
    }
  };

  const jumpToRow = (rowNum: number) => {
    setSelected({ row: rowNum, col: 2 });
    setFlashedRow(rowNum);
    const el = scrollHostRef.current?.querySelector<HTMLTableRowElement>(
      `tr[data-row="${rowNum}"]`,
    );
    el?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  };

  const typingNames = useMemo(() => {
    if (!activeChat || activeChat.typingUserIds.length === 0) return null;
    return activeChat.typingUserIds.map((id) => getPersonLabel(id)).join(', ');
  }, [activeChat, getPersonLabel]);

  const replyRowNum = replyToId
    ? allRows.find((r) => r.id === replyToId)?.n
    : undefined;

  const computedNotice =
    logoutError ??
    (signingOut ? 'Signing out…' : null) ??
    statusNotice ??
    (isEditing
      ? `Editing C${editingTarget!.rowNum} — Enter to save, Esc to cancel`
      : replyRowNum
        ? `Replying to R${replyRowNum} — Esc to cancel`
        : isReadOnlyChat
          ? (activeChat?.e2eeReason ?? 'This chat is read-only.')
          : typingNames
            ? `Updating: ${typingNames}…`
            : searchQuery.trim()
              ? `Filtered: ${rows.length} of ${allRows.length}`
              : null);

  const showReadOnlySetupAction =
    !logoutError &&
    !signingOut &&
    !statusNotice &&
    !isEditing &&
    !replyRowNum &&
    isReadOnlyChat &&
    Boolean(activeChat?.e2ee) &&
    Boolean(onSetupEncryption);

  const statusActionLabel = logoutError
    ? 'Try again'
    : showReadOnlySetupAction
      ? settingUpEncryption
        ? 'Setting up encrypted chats…'
        : 'Set up encrypted chats'
      : undefined;
  const statusActionDisabled = logoutError
    ? signingOut
    : showReadOnlySetupAction
      ? settingUpEncryption
      : false;
  const onStatusAction = logoutError
    ? onRetryLogout
    : showReadOnlySetupAction
      ? onSetupEncryption
      : undefined;
  const statusDismissLabel = logoutError ? 'Dismiss' : undefined;
  const onStatusDismiss = logoutError ? onDismissLogoutError : undefined;

  const visibleTabs = tabs.slice(tabOffset, tabOffset + MAX_VISIBLE_TABS);
  const canTabPrev = tabOffset > 0;
  const canTabNext = tabOffset + MAX_VISIBLE_TABS < tabs.length;

  const trailingBlankCount = Math.max(
    0,
    MIN_GRID_ROWS - (rows.length + 2),
  );

  return (
    <SheetShell
      title={title}
      nameBox={nameBox}
      formula={formula}
      formulaReadOnly={formulaReadOnly}
      formulaPlaceholder={formulaPlaceholder}
      formulaInputRef={formulaInputRef}
      onFormulaChange={(val) => {
        if (isEditing || (isDraftSelected && !isReadOnlyChat && activeChat)) {
          onDraftChange(val);
          if (!isEditing && activeChat) {
            typingCtrl.onInput(activeChat.id, val, !isReadOnlyChat);
          }
        }
      }}
      onFormulaEnter={handleFormulaEnter}
      onFormulaEscape={handleFormulaEscape}
      onFormulaBlur={() => typingCtrl.onBlur()}
      searchValue={searchQuery}
      onSearchChange={setSearchQuery}
      tabs={visibleTabs}
      activeTab={activeChat?.id ?? ''}
      onTab={onTab}
      onTabContextMenu={onTabContextMenu}
      canTabPrev={canTabPrev}
      canTabNext={canTabNext}
      onTabPrev={() => setTabOffset((o) => Math.max(0, o - 1))}
      onTabNext={() =>
        setTabOffset((o) =>
          Math.min(Math.max(0, tabs.length - MAX_VISIBLE_TABS), o + 1),
        )
      }
      hasMoreTabs={hasMoreTabs || tabs.length > MAX_VISIBLE_TABS}
      onMoreTabs={onMoreTabs}
      status={status}
      statusText={statusText}
      statusNotice={computedNotice}
      statusActionLabel={statusActionLabel}
      statusActionDisabled={statusActionDisabled}
      onStatusAction={onStatusAction}
      statusDismissLabel={statusDismissLabel}
      onStatusDismiss={onStatusDismiss}
      statusRight={`Count: ${rows.length}`}
      onStatusClick={onStatusClick}
      onSettingsClick={onSettingsClick}
    >
      <div
        ref={scrollHostRef}
        tabIndex={0}
        className="sheet-grid-scroll"
        onScroll={handleScroll}
        onKeyDown={handleGridKeyDown}
      >
        {activeChat?.hasOlderMessages && !searchQuery.trim() && (
          <div
            role="button"
            tabIndex={0}
            className="sheet-load-older-bar"
            onClick={() => {
              if (!loadingOlder) onLoadOlder();
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !loadingOlder) onLoadOlder();
            }}
          >
            {loadingOlder ? 'Loading earlier rows…' : '↑ Load earlier rows'}
          </div>
        )}

        <table className="sheet-table">
          <colgroup>
            <col style={{ width: 40 }} />
            <col style={{ width: 64 }} />
            <col style={{ width: 120 }} />
            <col />
            <col style={{ width: 88 }} />
          </colgroup>
          <thead>
            <tr>
              <th className="sheet-corner-hdr" />
              {COLS.map((c, idx) => (
                <th
                  key={c}
                  className={`sheet-col-hdr${selCol === idx ? ' selected' : ''}`}
                >
                  {c}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            <tr data-row={1}>
              <td
                className={`sheet-row-hdr${selRow === 1 ? ' selected' : ''}`}
              >
                1
              </td>
              {HEADERS.map((h, idx) => {
                const isEncryptedFromHdr =
                  idx === 1 && Boolean(activeChat?.e2ee);
                return (
                  <td
                    key={h}
                    className={`sheet-cell header-row${
                      selRow === 1 && selCol === idx ? ' selected' : ''
                    }${isEncryptedFromHdr ? ' comment-corner' : ''}`}
                    title={isEncryptedFromHdr ? 'Encrypted chat' : undefined}
                    data-comment={
                      isEncryptedFromHdr ? 'Encrypted chat' : undefined
                    }
                    onClick={() => setSelected({ row: 1, col: idx })}
                  >
                    {h}
                  </td>
                );
              })}
            </tr>

            {rows.map((row) => {
              const orig = msgById.get(row.id);
              const reactionTip =
                row.reactions.length > 0
                  ? row.reactions
                      .map((r) => `${r.emoji} ${r.userIds.length}`)
                      .join(' · ')
                  : undefined;
              const statusClass =
                row.status === 'failed'
                  ? ' failed'
                  : row.status === 'sending'
                    ? ' sending'
                    : '';
              const statusLabel =
                row.status === 'failed'
                  ? 'failed ↻'
                  : row.edited
                    ? `${row.status}*`
                    : row.status;
              const textWithReply = row.replyToRow
                ? `↩R${row.replyToRow} ${row.text}`
                : row.text;
              const rowClass =
                editingTarget?.messageId === row.id
                  ? ' editing-row'
                  : flashedRow === row.n
                    ? ' flash'
                    : '';

              return (
                <tr
                  key={row.id}
                  data-row={row.n}
                  onContextMenu={(e) => {
                    if (orig) {
                      e.preventDefault();
                      onRowContextMenu(row, orig, e);
                    }
                  }}
                >
                  <td
                    className={`sheet-row-hdr${
                      selRow === row.n ? ' selected' : ''
                    }`}
                  >
                    {row.n}
                  </td>
                  <td
                    className={`sheet-cell${rowClass}${
                      selRow === row.n && selCol === 0 ? ' selected' : ''
                    }`}
                    onClick={() => setSelected({ row: row.n, col: 0 })}
                  >
                    {row.time}
                  </td>
                  <td
                    className={`sheet-cell${rowClass}${
                      selRow === row.n && selCol === 1 ? ' selected' : ''
                    }`}
                    style={{ fontWeight: row.mine ? 600 : 400 }}
                    onClick={() => setSelected({ row: row.n, col: 1 })}
                  >
                    {row.from}
                  </td>
                  <td
                    className={`sheet-cell${rowClass}${
                      selRow === row.n && selCol === 2 ? ' selected' : ''
                    }${reactionTip ? ' reaction-corner' : ''}${
                      row.muted ? ' muted-hint' : ''
                    }`}
                    title={
                      reactionTip
                        ? `${reactionTip}\n${row.fullText}`
                        : row.fullText
                    }
                    onClick={() => setSelected({ row: row.n, col: 2 })}
                    onDoubleClick={() => {
                      if (row.replyToRow) {
                        jumpToRow(row.replyToRow);
                      }
                    }}
                  >
                    {textWithReply}
                  </td>
                  <td
                    className={`sheet-cell${rowClass}${statusClass}${
                      selRow === row.n && selCol === 3 ? ' selected' : ''
                    }`}
                    title={
                      row.status === 'failed'
                        ? `${disguiseText('send_failed', 'connected')} (click to retry)`
                        : row.edited
                          ? `${row.status} (edited)`
                          : row.status
                    }
                    onClick={() => {
                      if (row.status === 'failed' && onRetry) {
                        onRetry(row.id);
                      } else {
                        setSelected({ row: row.n, col: 3 });
                      }
                    }}
                  >
                    {statusLabel}
                  </td>
                </tr>
              );
            })}

            <tr ref={bottomRef} data-row={draftRowNum}>
              <td
                className={`sheet-row-hdr${
                  selRow === draftRowNum ? ' selected' : ''
                }`}
              >
                {draftRowNum}
              </td>
              <td className="sheet-cell" onClick={() => setSelected(null)} />
              <td className="sheet-cell" onClick={() => setSelected(null)} />
              <td
                className={`sheet-cell${
                  isDraftSelected && selCol === 2 ? ' selected' : ''
                }${isReadOnlyChat ? ' muted-hint' : ''}`}
                onClick={() => {
                  setSelected(null);
                  if (!isReadOnlyChat && activeChat) {
                    formulaInputRef.current?.focus();
                  }
                }}
              >
                {isEditing
                  ? ''
                  : isReadOnlyChat
                    ? ''
                    : draft}
              </td>
              <td className="sheet-cell" onClick={() => setSelected(null)} />
            </tr>

            {Array.from({ length: trailingBlankCount }).map((_, idx) => {
              const blankNum = draftRowNum + 1 + idx;
              return (
                <tr key={`blank-${blankNum}`}>
                  <td className="sheet-row-hdr">{blankNum}</td>
                  <td className="sheet-cell" onClick={() => setSelected(null)} />
                  <td className="sheet-cell" onClick={() => setSelected(null)} />
                  <td className="sheet-cell" onClick={() => setSelected(null)} />
                  <td className="sheet-cell" onClick={() => setSelected(null)} />
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </SheetShell>
  );
}
