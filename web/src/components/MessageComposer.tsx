import { useEffect, useMemo, useRef, useState } from 'react';
import type { Chat } from '../backend';
import {
  vietnameseIncludes,
  vietnameseStartsWith,
} from '../utils/vietnameseSearch';

export type ComposerMode =
  | {
      kind: 'reply';
      messageId: string;
      indexFromNewest: number;
      senderId: string;
      preview: string;
    }
  | {
      kind: 'edit';
      messageId: string;
      indexFromNewest: number;
    };

interface MessageComposerProps {
  chat: Chat;
  selfId: string;
  getPersonLabel: (personId: string) => string;
  draft: string;
  activeMode: ComposerMode | null;
  onCancelMode: () => void;
  onDraftChange: (value: string) => void;
  onSubmit: (text: string) => boolean;
  focusTrigger: number;
}

interface MentionCycleState {
  startIndex: number;
  endIndex: number;
  candidates: string[];
  currentIndex: number;
}

const MENTION_TRIGGER_RE = /(^|\s)@([^\s]*)$/;

export function MessageComposer({
  chat,
  selfId,
  getPersonLabel,
  draft,
  activeMode,
  onCancelMode,
  onDraftChange,
  onSubmit,
  focusTrigger,
}: MessageComposerProps) {
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const cycleRef = useRef<MentionCycleState | null>(null);
  const [caretPos, setCaretPos] = useState<number>(draft.length);

  const groupMembers = useMemo(() => {
    if (chat.kind !== 'group') return [];
    return chat.memberIds
      .filter((id) => id !== selfId)
      .map((id) => getPersonLabel(id));
  }, [chat.kind, chat.memberIds, selfId, getPersonLabel]);

  useEffect(() => {
    cycleRef.current = null;
    const el = textareaRef.current;
    if (el) {
      el.focus();
      const len = el.value.length;
      el.setSelectionRange(len, len);
      setCaretPos(len);
    }
  }, [chat.id, focusTrigger]);

  // Auto-resize textarea cleanly up to 6 lines
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    const maxHeight = 144;
    el.style.height = `${Math.min(el.scrollHeight, maxHeight)}px`;
  }, [draft, chat.id]);

  // Compute active @mention hint candidates in groups
  const mentionHint = useMemo(() => {
    if (chat.e2eeReadOnly || chat.kind !== 'group' || groupMembers.length === 0) {
      return null;
    }
    const beforeCaret = draft.slice(0, caretPos);
    const match = MENTION_TRIGGER_RE.exec(beforeCaret);
    if (!match) return null;

    const query = match[2];
    const starts = groupMembers.filter((name) =>
      vietnameseStartsWith(name, query),
    );
    const candidates =
      starts.length > 0
        ? starts
        : groupMembers.filter((name) => vietnameseIncludes(name, query));

    if (candidates.length === 0) return null;
    return {
      query,
      candidates,
      startIndex: beforeCaret.length - query.length - 1,
      endIndex: beforeCaret.length,
    };
  }, [chat.e2eeReadOnly, chat.kind, groupMembers, draft, caretPos]);

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    const el = e.currentTarget;

    // Group @ + Tab member completion (with repeat-Tab cycling)
    if (
      e.key === 'Tab' &&
      !chat.e2eeReadOnly &&
      chat.kind === 'group' &&
      groupMembers.length > 0
    ) {
      const selStart = el.selectionStart ?? draft.length;
      const selEnd = el.selectionEnd ?? draft.length;

      if (selStart === selEnd) {
        const cycle = cycleRef.current;
        if (cycle && selStart === cycle.endIndex && cycle.candidates.length > 1) {
          e.preventDefault();
          const nextIdx = (cycle.currentIndex + 1) % cycle.candidates.length;
          const nextName = cycle.candidates[nextIdx];
          const insertion = `@${nextName} `;
          const nextValue =
            draft.slice(0, cycle.startIndex) +
            insertion +
            draft.slice(cycle.endIndex);
          const nextCaret = cycle.startIndex + insertion.length;

          cycleRef.current = {
            ...cycle,
            currentIndex: nextIdx,
            endIndex: nextCaret,
          };
          onDraftChange(nextValue);
          requestAnimationFrame(() => {
            el.setSelectionRange(nextCaret, nextCaret);
            setCaretPos(nextCaret);
          });
          return;
        }

        const beforeCaret = draft.slice(0, selStart);
        const match = MENTION_TRIGGER_RE.exec(beforeCaret);
        if (match) {
          const query = match[2];
          const starts = groupMembers.filter((name) =>
            vietnameseStartsWith(name, query),
          );
          const candidates =
            starts.length > 0
              ? starts
              : groupMembers.filter((name) => vietnameseIncludes(name, query));

          if (candidates.length > 0) {
            e.preventDefault();
            const atIndex = beforeCaret.length - query.length - 1;
            const chosen = candidates[0];
            const insertion = `@${chosen} `;
            const nextValue =
              draft.slice(0, atIndex) + insertion + draft.slice(selStart);
            const nextCaret = atIndex + insertion.length;

            cycleRef.current = {
              startIndex: atIndex,
              endIndex: nextCaret,
              candidates,
              currentIndex: 0,
            };
            onDraftChange(nextValue);
            requestAnimationFrame(() => {
              el.setSelectionRange(nextCaret, nextCaret);
              setCaretPos(nextCaret);
            });
            return;
          }
        }
      }
    }

    // Any key other than Tab clears mention cycling state
    if (e.key !== 'Tab' && e.key !== 'Shift') {
      cycleRef.current = null;
    }

    // Enter submits, Shift+Enter adds a newline
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      if (draft.trim().length === 0) return;
      const shouldClear = onSubmit(draft);
      if (shouldClear) {
        onDraftChange('');
        setCaretPos(0);
      }
    }
  };

  return (
    <div className="border-t border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#111214] shrink-0">
      {chat.e2eeReadOnly && (
        <div className="px-4 py-2 border-b border-zinc-200 dark:border-zinc-800 text-xs text-zinc-600 dark:text-zinc-400 bg-zinc-100/60 dark:bg-[#16181b]">
          <span className="font-semibold text-zinc-800 dark:text-zinc-200">
            Read-only:{' '}
          </span>
          {chat.e2eeReason ??
            'End-to-end encrypted chat is read-only in this client.'}
        </div>
      )}

      {activeMode && (
        <div className="px-4 py-1.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-3 text-xs bg-zinc-100/60 dark:bg-[#16181b]">
          <span className="truncate text-zinc-700 dark:text-zinc-300">
            {activeMode.kind === 'reply' ? (
              <>
                <span className="font-semibold text-sky-700 dark:text-sky-400">
                  Reply #{activeMode.indexFromNewest}
                </span>
                {' · '}
                {getPersonLabel(activeMode.senderId)}: {activeMode.preview}
              </>
            ) : (
              <span className="font-semibold text-sky-700 dark:text-sky-400">
                Editing message #{activeMode.indexFromNewest}
              </span>
            )}
          </span>
          <button
            type="button"
            onClick={onCancelMode}
            className="shrink-0 text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100 whitespace-nowrap focus-visible:outline-none focus-visible:underline"
          >
            Cancel
          </button>
        </div>
      )}

      <div className="px-4 py-2.5">
        {mentionHint && (
          <div className="mb-1.5 flex items-center gap-3 text-xs text-zinc-500 dark:text-zinc-400 overflow-x-auto">
            <span className="shrink-0">Tab complete:</span>
            {mentionHint.candidates.map((name, i) => (
              <span
                key={name}
                className={
                  i === 0
                    ? 'text-sky-700 dark:text-sky-400 font-semibold whitespace-nowrap'
                    : 'whitespace-nowrap'
                }
              >
                @{name}
              </span>
            ))}
          </div>
        )}

        <div className="flex items-start gap-2.5">
          <span
            className="pt-0.5 text-zinc-500 dark:text-zinc-500 select-none"
            aria-hidden="true"
          >
            &gt;
          </span>
          <textarea
            ref={textareaRef}
            rows={1}
            value={draft}
            onChange={(e) => {
              cycleRef.current = null;
              onDraftChange(e.target.value);
              setCaretPos(e.target.selectionStart ?? e.target.value.length);
            }}
            onSelect={(e) => {
              setCaretPos(e.currentTarget.selectionStart ?? draft.length);
            }}
            onKeyDown={handleKeyDown}
            placeholder={
              chat.e2eeReadOnly
                ? 'Read-only E2EE chat — local commands only (/find, /copy, /pin, /mute, /status, /help)'
                : chat.kind === 'group'
                  ? 'Write a message or /command… (Enter send, Shift+Enter newline, @ + Tab mention)'
                  : 'Write a message or /command… (Enter send, Shift+Enter newline, /help)'
            }
            aria-label="Message input"
            className="flex-1 resize-none bg-transparent text-[13px] leading-[1.5] text-zinc-900 dark:text-zinc-100 placeholder:text-zinc-400 dark:placeholder:text-zinc-600 focus:outline-none"
          />
        </div>
      </div>
    </div>
  );
}
