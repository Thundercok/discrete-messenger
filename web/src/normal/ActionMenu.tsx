import { useEffect, useRef, useState } from 'react';
import { CloseIcon } from './icons';

export interface ActionMenuItem {
  id: string;
  label: string;
  danger?: boolean;
  onSelect: () => void;
}

export interface ActionMenuProps {
  x: number;
  y: number;
  title: string;
  reactions?: readonly string[];
  onSelectReaction?: (emoji: string) => void;
  items: readonly ActionMenuItem[];
  onClose: () => void;
}

export function ActionMenu({
  x,
  y,
  title,
  reactions,
  onSelectReaction,
  items,
  onClose,
}: ActionMenuProps) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: x, top: y });

  useEffect(() => {
    if (typeof document === 'undefined') {
      return;
    }
    previousFocusRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const firstBtn = menuRef.current?.querySelector<HTMLButtonElement>('button');
    firstBtn?.focus();

    return () => {
      const prev = previousFocusRef.current;
      if (!prev || !prev.isConnected) {
        return;
      }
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

  useEffect(() => {
    setPos({ left: x, top: y });
  }, [x, y]);

  useEffect(() => {
    const el = menuRef.current;
    if (!el || typeof window === 'undefined') {
      return;
    }
    const rect = el.getBoundingClientRect();
    const pad = 8;
    const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
    const clampedLeft = Math.min(Math.max(pad, x), maxLeft);
    const clampedTop = Math.min(Math.max(pad, y), maxTop);
    setPos((prev) =>
      prev.left === clampedLeft && prev.top === clampedTop
        ? prev
        : { left: clampedLeft, top: clampedTop }
    );
  }, [x, y, items.length, reactions?.length]);

  return (
    <>
      <div
        className="nv-menu-backdrop"
        onMouseDown={onClose}
        onContextMenu={(e) => {
          e.preventDefault();
          onClose();
        }}
      />
      <div
        ref={menuRef}
        className="nv-menu"
        role="menu"
        aria-label={title}
        style={{ left: `${pos.left}px`, top: `${pos.top}px` }}
      >
        <div className="nv-menu-header">
          <span className="nv-menu-title">{title}</span>
          <button
            type="button"
            className="nv-menu-close"
            onClick={onClose}
            aria-label="Close menu"
          >
            <CloseIcon />
          </button>
        </div>

        {reactions && reactions.length > 0 && onSelectReaction ? (
          <div className="nv-menu-reacts" role="group" aria-label="Reactions">
            {reactions.map((emoji) => (
              <button
                key={emoji}
                type="button"
                role="menuitem"
                className="nv-menu-react-btn"
                aria-label={`React with ${emoji}`}
                onClick={() => {
                  onSelectReaction(emoji);
                  onClose();
                }}
              >
                {emoji}
              </button>
            ))}
          </div>
        ) : null}

        {items.map((item) => (
          <button
            key={item.id}
            type="button"
            role="menuitem"
            aria-label={item.label}
            className={item.danger ? 'nv-menu-item nv-menu-item-danger' : 'nv-menu-item'}
            onClick={() => {
              item.onSelect();
              onClose();
            }}
          >
            {item.label}
          </button>
        ))}
      </div>
    </>
  );
}
