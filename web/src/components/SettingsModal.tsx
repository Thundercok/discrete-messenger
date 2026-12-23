import { useEffect, useState } from 'react';
import type { BackendErrorEntry, ConnectionState } from '../backend';
import type { NotificationSupportStatus } from '../utils/sound';
import { AccountButtons, type AccountConfirm } from './AccountButtons';

interface SettingsModalProps {
  open: boolean;
  soundEnabled: boolean;
  notificationsEnabled: boolean;
  notificationPermission: NotificationSupportStatus;
  readReceiptsEnabled: boolean;
  hideNames: boolean;
  connectionState: ConnectionState;
  showDevTools?: boolean;
  canAuth?: boolean;
  hasKey?: boolean;
  disguiseEnabled?: boolean;
  unlockCombo?: string;
  lastErrors?: BackendErrorEntry[];
  onSignIn?: () => void;
  onSignOut?: () => void;
  onToggleDisguise?: () => void;
  onUnlockComboChange?: (combo: string) => void;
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
  showDevTools = true,
  canAuth = false,
  hasKey = true,
  disguiseEnabled = false,
  unlockCombo = 'Ctrl+Shift+Space',
  lastErrors = [],
  onSignIn,
  onSignOut,
  onToggleDisguise,
  onUnlockComboChange,
  onToggleSound,
  onToggleNotifications,
  onToggleReadReceipts,
  onToggleHideNames,
  onSetConnectionState,
  onClose,
}: SettingsModalProps) {
  const [confirming, setConfirming] = useState<AccountConfirm>(null);
  useEffect(() => {
    if (!open) setConfirming(null);
  }, [open]);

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

  const isSignedOut = connectionState === 'signed_out';
  const isConnecting = connectionState === 'reconnecting';

  const activeToggleCls = disguiseEnabled
    ? 'border-[#107c41] text-[#107c41] bg-[#e1f0e7]/60'
    : 'border-sky-600 text-sky-700 dark:border-sky-400 dark:text-sky-300';
  const inactiveToggleCls = disguiseEnabled
    ? 'border-[#c8c6c4] text-[#605e5c]'
    : 'border-zinc-300 text-zinc-600 dark:border-zinc-700 dark:text-zinc-400';

  const statusBadge =
    connectionState === 'connected'
      ? 'Connected'
      : connectionState === 'reconnecting'
        ? 'Syncing…'
        : connectionState === 'signed_out'
          ? 'Sign-in needed'
          : 'Offline';

  return (
    <div
      className="fixed inset-0 z-50 bg-black/35 flex items-start justify-center pt-14 px-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
      role="dialog"
      aria-modal="true"
      aria-label="Settings"
    >
      <div
        className={`w-full max-w-md max-h-[82vh] flex flex-col border shadow-lg text-xs ${
          disguiseEnabled
            ? 'border-[#d2d0ce] bg-white text-[#242424]'
            : 'border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b]'
        }`}
        style={
          disguiseEnabled
            ? {
                fontFamily:
                  "'Segoe UI', -apple-system, BlinkMacSystemFont, sans-serif",
              }
            : undefined
        }
      >
        <div
          className={`px-4 py-2.5 border-b flex items-center justify-between gap-4 shrink-0 ${
            disguiseEnabled
              ? 'border-[#e1dfdd] bg-[#f3f2f1]'
              : 'border-zinc-200 dark:border-zinc-800'
          }`}
        >
          <span
            className={`font-semibold ${
              disguiseEnabled
                ? 'text-[#242424]'
                : 'text-zinc-950 dark:text-zinc-50'
            }`}
          >
            Settings
          </span>
          <button
            type="button"
            onClick={onClose}
            className={`whitespace-nowrap focus-visible:outline-none focus-visible:underline ${
              disguiseEnabled
                ? 'text-[#605e5c] hover:text-[#242424]'
                : 'text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100'
            }`}
          >
            Close (Esc)
          </button>
        </div>

        <div className="p-4 space-y-4 overflow-y-auto">
          {canAuth && (
            <div className="space-y-2">
              <div className="text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">
                Account
              </div>
              <div className="flex items-center justify-between gap-3 py-1">
                <div>
                  <div
                    className={
                      disguiseEnabled
                        ? 'text-[#242424] font-medium'
                        : 'text-zinc-900 dark:text-zinc-100'
                    }
                  >
                    Status: {statusBadge}
                  </div>
                  <div className="text-[11px] text-zinc-500">
                    {!hasKey
                      ? 'Open the link printed by the launcher to connect.'
                      : isSignedOut
                        ? 'Opens a browser window to complete sign-in safely.'
                        : isConnecting
                          ? 'Waiting for connection or sign-in window…'
                          : 'Session saved locally with 0600 permissions.'}
                  </div>
                </div>
                {hasKey && (
                  <AccountButtons
                    signedOut={isSignedOut}
                    disabled={isConnecting}
                    disguise={disguiseEnabled}
                    confirming={confirming}
                    onConfirming={setConfirming}
                    onSignIn={onSignIn}
                    onSignOut={onSignOut}
                  />
                )}
              </div>
            </div>
          )}

          <div
            className={`${
              canAuth
                ? `border-t pt-4 ${
                    disguiseEnabled
                      ? 'border-[#e1dfdd]'
                      : 'border-zinc-200 dark:border-zinc-800'
                  }`
                : ''
            } space-y-2.5`}
          >
            <div className="text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">
              Preferences
            </div>

            {!disguiseEnabled && (
              <>
                <div className="flex items-center justify-between gap-4 py-1">
                  <div>
                    <div className="text-zinc-900 dark:text-zinc-100">
                      Sound
                    </div>
                    <div className="text-[11px] text-zinc-500">
                      Play a quiet tone on new unmuted messages
                    </div>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={soundEnabled}
                    onClick={onToggleSound}
                    className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${
                      soundEnabled ? activeToggleCls : inactiveToggleCls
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
                    <div className="text-[11px] text-zinc-500">
                      Never shows message text
                      {notificationPermission === 'denied' &&
                        ' · blocked by browser'}
                      {notificationPermission === 'unsupported' &&
                        ' · unavailable'}
                    </div>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={notificationsEnabled}
                    onClick={onToggleNotifications}
                    className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${
                      notificationsEnabled ? activeToggleCls : inactiveToggleCls
                    }`}
                  >
                    {notificationsEnabled ? 'On' : 'Off'}
                  </button>
                </div>
              </>
            )}

            <div className="flex items-center justify-between gap-4 py-1">
              <div>
                <div
                  className={
                    disguiseEnabled
                      ? 'text-[#242424]'
                      : 'text-zinc-900 dark:text-zinc-100'
                  }
                >
                  Read receipts
                </div>
                <div className="text-[11px] text-zinc-500">
                  Send &quot;Seen&quot; status when reading
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={readReceiptsEnabled}
                onClick={onToggleReadReceipts}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${
                  readReceiptsEnabled ? activeToggleCls : inactiveToggleCls
                }`}
              >
                {readReceiptsEnabled ? 'On' : 'Off'}
              </button>
            </div>

            <div className="flex items-center justify-between gap-4 py-1">
              <div>
                <div
                  className={
                    disguiseEnabled
                      ? 'text-[#242424]'
                      : 'text-zinc-900 dark:text-zinc-100'
                  }
                >
                  Hide names
                </div>
                <div className="text-[11px] text-zinc-500">
                  {disguiseEnabled
                    ? 'Show tabs as Sheet1, Sheet2 and people as a, b'
                    : 'Show chats as "chat 1" and people as "a", "b"'}
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={hideNames}
                onClick={onToggleHideNames}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${
                  hideNames ? activeToggleCls : inactiveToggleCls
                }`}
              >
                {hideNames ? 'On' : 'Off'}
              </button>
            </div>
          </div>

          {onToggleDisguise && (
            <div
              className={`border-t pt-4 space-y-2.5 ${
                disguiseEnabled
                  ? 'border-[#e1dfdd]'
                  : 'border-zinc-200 dark:border-zinc-800'
              }`}
            >
              <div className="text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">
                View mode
              </div>
              <div className="flex items-center justify-between gap-4 py-1">
                <div>
                  <div
                    className={
                      disguiseEnabled
                        ? 'text-[#242424]'
                        : 'text-zinc-900 dark:text-zinc-100'
                    }
                  >
                    Sheet view
                  </div>
                  <div className="text-[11px] text-zinc-500">
                    Use the spreadsheet layout and cover sheet
                  </div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={disguiseEnabled}
                  onClick={onToggleDisguise}
                  className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${
                    disguiseEnabled ? activeToggleCls : inactiveToggleCls
                  }`}
                >
                  {disguiseEnabled ? 'On' : 'Off'}
                </button>
              </div>
              {onUnlockComboChange && (
                <div className="flex items-center justify-between gap-4 py-1">
                  <div
                    className={
                      disguiseEnabled
                        ? 'text-[#242424]'
                        : 'text-zinc-900 dark:text-zinc-100'
                    }
                  >
                    Return shortcut
                  </div>
                  <input
                    type="text"
                    value={unlockCombo}
                    onChange={(e) => onUnlockComboChange(e.target.value)}
                    className={`w-40 px-2 py-1 border text-[11px] ${
                      disguiseEnabled
                        ? 'border-[#c8c6c4] bg-white text-[#242424]'
                        : 'border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-zinc-900 dark:text-zinc-100'
                    }`}
                  />
                </div>
              )}
            </div>
          )}

          {lastErrors.length > 0 && (
            <div
              className={`border-t pt-4 space-y-1.5 ${
                disguiseEnabled
                  ? 'border-[#e1dfdd]'
                  : 'border-zinc-200 dark:border-zinc-800'
              }`}
            >
              <div className="text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">
                Details
              </div>
              <div
                className={`max-h-32 overflow-y-auto border p-2 space-y-1 text-[11px] font-mono ${
                  disguiseEnabled
                    ? 'border-[#e1dfdd] bg-[#faf9f8] text-[#323130]'
                    : 'border-zinc-200 dark:border-zinc-800 text-zinc-700 dark:text-zinc-300'
                }`}
              >
                {lastErrors.slice(-20).map((err, idx) => (
                  <div key={`${err.ts}-${idx}`} className="break-words">
                    {err.code ? `[${err.code}] ` : ''}
                    {err.text}
                  </div>
                ))}
              </div>
            </div>
          )}

          {showDevTools && (
            <div
              className={`border-t pt-4 space-y-2.5 ${
                disguiseEnabled
                  ? 'border-[#e1dfdd]'
                  : 'border-zinc-200 dark:border-zinc-800'
              }`}
            >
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
                      className={`px-2.5 py-1.5 border text-left transition-colors whitespace-nowrap ${
                        active
                          ? disguiseEnabled
                            ? 'border-[#107c41] bg-[#e1f0e7] text-[#107c41] font-semibold'
                            : 'border-sky-600 bg-sky-500/10 text-sky-800 dark:border-sky-400 dark:text-sky-300 font-semibold'
                          : disguiseEnabled
                            ? 'border-[#c8c6c4] text-[#323130] hover:bg-[#f3f2f1]'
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
          )}
        </div>
      </div>
    </div>
  );
}
