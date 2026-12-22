import { useEffect } from 'react';
import type { ConnectionState } from '../backend';
import type { NotificationSupportStatus } from '../utils/sound';

interface SettingsModalProps {
  open: boolean;
  soundEnabled: boolean;
  notificationsEnabled: boolean;
  notificationPermission: NotificationSupportStatus;
  readReceiptsEnabled: boolean;
  hideNames: boolean;
  connectionState: ConnectionState;
  onToggleSound: () => void;
  onToggleNotifications: () => void;
  onToggleReadReceipts: () => void;
  onToggleHideNames: () => void;
  onSetConnectionState: (state: ConnectionState) => void;
  onClose: () => void;
}

const CONNECTION_OPTIONS: Array<{ value: ConnectionState; label: string }> = [
  { value: 'connected', label: 'Connected' },
  { value: 'disconnected', label: 'Lost connection' },
  { value: 'reconnecting', label: 'Reconnecting' },
  { value: 'signed_out', label: 'Signed out' },
];

export function SettingsModal({
  open,
  soundEnabled,
  notificationsEnabled,
  notificationPermission,
  readReceiptsEnabled,
  hideNames,
  connectionState,
  onToggleSound,
  onToggleNotifications,
  onToggleReadReceipts,
  onToggleHideNames,
  onSetConnectionState,
  onClose,
}: SettingsModalProps) {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/45 flex items-start justify-center pt-16 px-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
      role="dialog"
      aria-modal="true"
      aria-label="Settings"
    >
      <div className="w-full max-w-md border border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b] shadow-lg text-xs">
        <div className="px-4 py-2.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-4">
          <span className="font-semibold text-zinc-950 dark:text-zinc-50">
            Settings
          </span>
          <button
            type="button"
            onClick={onClose}
            className="text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 whitespace-nowrap focus-visible:outline-none focus-visible:underline"
          >
            Close (Esc)
          </button>
        </div>

        <div className="p-4 space-y-4">
          <div className="space-y-2.5">
            <div className="text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">
              Preferences
            </div>

            <div className="flex items-center justify-between gap-4 py-1">
              <div>
                <div className="text-zinc-900 dark:text-zinc-100">Sound</div>
                <div className="text-[11px] text-zinc-500 dark:text-zinc-500">
                  Play a quiet tone on new unmuted messages
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={soundEnabled}
                onClick={onToggleSound}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
                  soundEnabled
                    ? 'border-sky-600 text-sky-700 dark:border-sky-400 dark:text-sky-300'
                    : 'border-zinc-300 text-zinc-600 dark:border-zinc-700 dark:text-zinc-400'
                }`}
              >
                {soundEnabled ? 'On' : 'Off'}
              </button>
            </div>

            <div className="flex items-center justify-between gap-4 py-1">
              <div>
                <div className="text-zinc-900 dark:text-zinc-100">
                  Notifications
                </div>
                <div className="text-[11px] text-zinc-500 dark:text-zinc-500">
                  Never shows message text
                  {notificationPermission === 'denied' && ' · blocked by browser'}
                  {notificationPermission === 'unsupported' && ' · unavailable'}
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={notificationsEnabled}
                onClick={onToggleNotifications}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
                  notificationsEnabled
                    ? 'border-sky-600 text-sky-700 dark:border-sky-400 dark:text-sky-300'
                    : 'border-zinc-300 text-zinc-600 dark:border-zinc-700 dark:text-zinc-400'
                }`}
              >
                {notificationsEnabled ? 'On' : 'Off'}
              </button>
            </div>

            <div className="flex items-center justify-between gap-4 py-1">
              <div>
                <div className="text-zinc-900 dark:text-zinc-100">
                  Read receipts
                </div>
                <div className="text-[11px] text-zinc-500 dark:text-zinc-500">
                  Send &quot;Seen&quot; status when reading chats
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={readReceiptsEnabled}
                onClick={onToggleReadReceipts}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
                  readReceiptsEnabled
                    ? 'border-sky-600 text-sky-700 dark:border-sky-400 dark:text-sky-300'
                    : 'border-zinc-300 text-zinc-600 dark:border-zinc-700 dark:text-zinc-400'
                }`}
              >
                {readReceiptsEnabled ? 'On' : 'Off'}
              </button>
            </div>

            <div className="flex items-center justify-between gap-4 py-1">
              <div>
                <div className="text-zinc-900 dark:text-zinc-100">
                  Hide names
                </div>
                <div className="text-[11px] text-zinc-500 dark:text-zinc-500">
                  Show chats as &quot;chat 1&quot; and people as &quot;a&quot;, &quot;b&quot;
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={hideNames}
                onClick={onToggleHideNames}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
                  hideNames
                    ? 'border-sky-600 text-sky-700 dark:border-sky-400 dark:text-sky-300'
                    : 'border-zinc-300 text-zinc-600 dark:border-zinc-700 dark:text-zinc-400'
                }`}
              >
                {hideNames ? 'On' : 'Off'}
              </button>
            </div>
          </div>

          <div className="border-t border-zinc-200 dark:border-zinc-800 pt-4 space-y-2.5">
            <div className="text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">
              Simulate connection
            </div>

            <div className="grid grid-cols-2 gap-2">
              {CONNECTION_OPTIONS.map((opt) => {
                const active = connectionState === opt.value;
                return (
                  <button
                    key={opt.value}
                    type="button"
                    onClick={() => onSetConnectionState(opt.value)}
                    className={`px-2.5 py-1.5 border text-left transition-colors whitespace-nowrap focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
                      active
                        ? 'border-sky-600 bg-sky-500/10 text-sky-800 dark:border-sky-400 dark:text-sky-300 font-semibold'
                        : 'border-zinc-300 text-zinc-700 hover:bg-zinc-200/50 dark:border-zinc-700 dark:text-zinc-300 dark:hover:bg-zinc-800/60'
                    }`}
                  >
                    {active ? '> ' : '  '}
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
