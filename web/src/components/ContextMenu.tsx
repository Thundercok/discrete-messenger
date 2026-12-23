import { useEffect, useLayoutEffect, useRef, useState } from 'react';

export interface ContextMenuItem {
  id: string;
  label: string;
  hint?: string;
  danger?: boolean;
  onSelect: () => void;
}

interface ContextMenuProps {
  x: number;
  y: number;
  header: string;
  quickReactions?: string[];
  onQuickReact?: (emoji: string) => void;
  items: ContextMenuItem[];
  onClose: () => void;
  sheetMode?: boolean;
}

export function ContextMenu({
  x,
  y,
  header,
  quickReactions,
  onQuickReact,
  items,
  onClose,
  sheetMode = false,
}: ContextMenuProps) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  useEffect(() => {
    previousFocusRef.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const firstBtn = menuRef.current?.querySelector<HTMLButtonElement>('button');
    firstBtn?.focus();

    return () => {
      const prev = previousFocusRef.current;
      if (!prev || !prev.isConnected) return;
      const active = document.activeElement;
      if (
        !active ||
        active === document.body ||
        (menuRef.current && menuRef.current.contains(active))
      ) {
        prev.focus();
      }
    };
  }, []);

  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 8;
    const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
    setPos({
      left: Math.min(Math.max(pad, x), maxLeft),
      top: Math.min(Math.max(pad, y), maxTop),
    });
  }, [x, y, items.length]);

  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    const onDismiss = () => onClose();

    window.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('resize', onDismiss);
    window.addEventListener('scroll', onDismiss, true);
    return () => {
      window.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('resize', onDismiss);
      window.removeEventListener('scroll', onDismiss, true);
    };
  }, [onClose]);

  if (sheetMode) {
    return (
      <div
        ref={menuRef}
        role="menu"
        style={{
          left: pos.left,
          top: pos.top,
          fontFamily:
            "'Segoe UI', -apple-system, BlinkMacSystemFont, sans-serif",
        }}
        className="fixed z-50 min-w-52 max-w-64 border border-[#d2d0ce] bg-white shadow-lg py-1 text-[12px] text-[#242424]"
      >
        <div className="px-3 py-1.5 border-b border-[#e1dfdd] text-[11px] text-[#605e5c] truncate">
          {header}
        </div>

        {quickReactions && quickReactions.length > 0 && onQuickReact && (
          <div className="px-2 py-1.5 border-b border-[#e1dfdd] flex items-center justify-between gap-0.5">
            {quickReactions.map((emoji) => (
                <button
                key={emoji}
                type="button"
                role="menuitem"
                aria-label={`React ${emoji}`}
                onClick={() => {
                  onQuickReact(emoji);
                  onClose();
                }}
                className="px-1.5 py-1 hover:bg-[#f3f2f1] rounded-sm transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
                title={`React ${emoji}`}
              >
                {emoji}
              </button>
            ))}
          </div>
        )}

        <div className="py-0.5">
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              aria-label={item.label}
              onClick={() => {
                item.onSelect();
                onClose();
              }}
              className={`w-full text-left px-3 py-1.5 flex items-center justify-between gap-4 hover:bg-[#f3f2f1] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[#107c41] ${
                item.danger ? 'text-[#a4262c]' : 'text-[#242424]'
              }`}
            >
              <span className="whitespace-nowrap">{item.label}</span>
            </button>
          ))}
        </div>
      </div>
    );
  }

  return (
    <div
      ref={menuRef}
      role="menu"
      style={{ left: pos.left, top: pos.top }}
      className="fixed z-50 min-w-52 max-w-64 border border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b] shadow-lg py-1 text-xs"
    >
      <div className="px-3 py-1.5 border-b border-zinc-200 dark:border-zinc-800 text-[11px] text-zinc-500 dark:text-zinc-400 truncate">
        {header}
      </div>

      {quickReactions && quickReactions.length > 0 && onQuickReact && (
        <div className="px-2 py-1.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-1">
          {quickReactions.map((emoji) => (
            <button
              key={emoji}
              type="button"
              role="menuitem"
              aria-label={`React ${emoji}`}
              onClick={() => {
                onQuickReact(emoji);
                onClose();
              }}
              className="px-2 py-1 hover:bg-zinc-200 dark:hover:bg-zinc-800 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500"
              title={`React ${emoji}`}
            >
              {emoji}
            </button>
          ))}
        </div>
      )}

      <div className="py-0.5">
        {items.map((item) => (
          <button
            key={item.id}
            type="button"
            role="menuitem"
            aria-label={item.label}
            onClick={() => {
              item.onSelect();
              onClose();
            }}
            className={`w-full text-left px-3 py-1.5 flex items-center justify-between gap-4 hover:bg-zinc-200 dark:hover:bg-zinc-800 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-sky-500 ${
              item.danger
                ? 'text-red-700 dark:text-red-400'
                : 'text-zinc-800 dark:text-zinc-200'
            }`}
          >
            <span className="whitespace-nowrap">{item.label}</span>
            {item.hint && (
              <span className="text-[11px] text-zinc-500 dark:text-zinc-500 whitespace-nowrap">
                {item.hint}
              </span>
            )}
          </button>
        ))}
      </div>
    </div>
  );
}
