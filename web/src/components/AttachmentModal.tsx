import { useEffect, useRef } from 'react';
import type { Attachment } from '../backend';

interface AttachmentModalProps {
  attachment: Attachment | null;
  onSave: (attachment: Attachment) => void;
  onClose: () => void;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function AttachmentModal({
  attachment,
  onSave,
  onClose,
}: AttachmentModalProps) {
  const closeBtnRef = useRef<HTMLButtonElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);

  useEffect(() => {
    const isOpen = Boolean(attachment);
    if (isOpen && !wasOpenRef.current) {
      previousFocusRef.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      requestAnimationFrame(() => {
        closeBtnRef.current?.focus();
      });
    } else if (!isOpen && wasOpenRef.current) {
      const prev = previousFocusRef.current;
      previousFocusRef.current = null;
      if (prev && prev.isConnected) {
        prev.focus();
      }
    }
    wasOpenRef.current = isOpen;
  }, [attachment]);

  useEffect(() => {
    if (!attachment) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [attachment, onClose]);

  if (!attachment) return null;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/45 flex items-start justify-center pt-16 px-4 overflow-hidden"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
      role="dialog"
      aria-modal="true"
      aria-label={`Attachment ${attachment.name}`}
    >
      <div className="w-full max-w-2xl border border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b] shadow-lg flex flex-col max-h-[75vh]">
        <div className="px-4 py-2.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-4">
          <div className="min-w-0 flex items-baseline gap-2 text-xs">
            <span className="font-semibold text-zinc-950 dark:text-zinc-50 truncate">
              {attachment.name}
            </span>
            <span className="text-zinc-500 dark:text-zinc-400 whitespace-nowrap shrink-0 tabular-nums">
              {formatBytes(attachment.sizeBytes)} · {attachment.mimeType}
            </span>
          </div>

          <div className="shrink-0 flex items-center gap-3 text-xs">
            <button
              type="button"
              aria-label={`Save ${attachment.name}`}
              onClick={() => onSave(attachment)}
              className="px-1.5 py-0.5 rounded-sm text-sky-700 hover:underline dark:text-sky-400 whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500"
            >
              Save
            </button>
            <button
              ref={closeBtnRef}
              type="button"
              aria-label="Close attachment preview"
              onClick={onClose}
              className="px-1.5 py-0.5 rounded-sm text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500"
            >
              Close (Esc)
            </button>
          </div>
        </div>

        <pre className="flex-1 overflow-auto p-4 text-xs leading-relaxed text-zinc-800 dark:text-zinc-200 whitespace-pre-wrap break-words m-0">
          {attachment.contentText}
        </pre>
      </div>
    </div>
  );
}
