import { useEffect, useRef, useState } from 'react';
import type { BackendErrorEntry, ConnectionState } from '../backend';
import type { CoverKind } from '../disguise/disguise';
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
  cover?: CoverKind;
  unlockCombo?: string;
  lastErrors?: BackendErrorEntry[];
  statusNote?: string | null;
  onSignIn?: () => void;
  onSignOut?: () => void;
  onSetupEncryption?: () => void;
  settingUpEncryption?: boolean;
  setupEncryptionError?: string | null;
  setupEncryptionDone?: boolean;
  signingOut?: boolean;
  logoutError?: string | null;
  onDismissLogoutError?: () => void;
  onToggleDisguise?: () => void;
  onCoverChange?: (cover: CoverKind) => void;
  onUnlockComboChange?: (combo: string) => void;
  onToggleSound: () => void;
  onToggleNotifications: () => void;
  onToggleReadReceipts: () => void;
  onToggleHideNames: () => void;
  onSetConnectionState: (state: ConnectionState) => void;
  onLock?: () => void;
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
  cover = 'sheet',
  unlockCombo = 'Ctrl+Shift+Space',
  lastErrors = [],
  statusNote = null,
  onSignIn,
  onSignOut,
  onSetupEncryption,
  settingUpEncryption = false,
  setupEncryptionError = null,
  setupEncryptionDone = false,
  signingOut = false,
  logoutError = null,
  onDismissLogoutError,
  onToggleDisguise,
  onCoverChange,
  onUnlockComboChange,
  onToggleSound,
  onToggleNotifications,
  onToggleReadReceipts,
  onToggleHideNames,
  onSetConnectionState,
  onLock,
  onClose,
}: SettingsModalProps) {
  const [confirming, setConfirming] = useState<AccountConfirm>(null);
  const closeBtnRef = useRef<HTMLButtonElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);

  useEffect(() => {
    if (!open || signingOut) setConfirming(null);
  }, [open, signingOut]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      previousFocusRef.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      requestAnimationFrame(() => {
        closeBtnRef.current?.focus();
      });
    } else if (!open && wasOpenRef.current) {
      const prev = previousFocusRef.current;
      previousFocusRef.current = null;
      if (prev && prev.isConnected) {
        prev.focus();
      }
    }
    wasOpenRef.current = open;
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

  const focusRingCls = disguiseEnabled
    ? 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41] focus-visible:ring-offset-1'
    : 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500 focus-visible:ring-offset-1';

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
      className="fixed inset-0 z-50 bg-black/35 flex items-start justify-center pt-10 pb-6 px-4 overflow-hidden"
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
        className={`w-full max-w-md max-h-[84vh] flex flex-col border shadow-lg text-xs ${
          disguiseEnabled
            ? 'border-[#d2d0ce] bg-white text-[#242424]'
            : 'border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b] text-zinc-900 dark:text-zinc-100'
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
            ref={closeBtnRef}
            type="button"
            aria-label="Close settings"
            onClick={onClose}
            className={`px-1.5 py-0.5 rounded-sm whitespace-nowrap ${focusRingCls} ${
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
            <div className="space-y-2.5">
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
                    Status: {signingOut ? 'Signing out…' : statusBadge}
                  </div>
                  <div className="text-[11px] text-zinc-500">
                    {!hasKey
                      ? 'Open the link printed by the launcher to connect.'
                      : signingOut
                        ? 'Signing out…'
                        : isSignedOut
                          ? 'Opens a browser window to complete sign-in safely.'
                          : settingUpEncryption
                            ? 'Setting up encrypted chats…'
                            : isConnecting
                              ? 'Waiting for connection or sign-in window…'
                              : 'Session saved locally with 0600 permissions.'}
                  </div>
                </div>
                {hasKey && (
                  <AccountButtons
                    signedOut={isSignedOut}
                    disabled={isConnecting || settingUpEncryption}
                    signingOut={signingOut}
                    disguise={disguiseEnabled}
                    confirming={confirming}
                    onConfirming={setConfirming}
                    onSignIn={onSignIn}
                    onSignOut={onSignOut}
                  />
                )}
              </div>

              {statusNote && connectionState === 'connected' && !signingOut && (
                <div
                  className={`text-[11px] break-words ${
                    disguiseEnabled
                      ? 'text-[#605e5c]'
                      : 'text-zinc-600 dark:text-zinc-400'
                  }`}
                >
                  {statusNote}
                </div>
              )}

              {logoutError && (
                <div
                  role="alert"
                  className={`border p-2.5 space-y-2 text-[11px] ${
                    disguiseEnabled
                      ? 'border-[#d2d0ce] bg-[#faf9f8] text-[#323130]'
                      : 'border-red-300 dark:border-red-800 bg-red-50 dark:bg-red-950/30 text-red-800 dark:text-red-300'
                  }`}
                >
                  <div className="break-words">{logoutError}</div>
                  <div className="flex items-center gap-2">
                    {onSignOut && (
                      <button
                        type="button"
                        disabled={signingOut}
                        onClick={onSignOut}
                        className={`px-2 py-0.5 border whitespace-nowrap transition-colors disabled:opacity-50 ${focusRingCls} ${
                          disguiseEnabled
                            ? 'border-[#c8c6c4] bg-white text-[#242424] hover:bg-[#f3f2f1]'
                            : 'border-red-400 dark:border-red-700 hover:bg-red-100 dark:hover:bg-red-900/40'
                        }`}
                      >
                        Try again
                      </button>
                    )}
                    {onDismissLogoutError && (
                      <button
                        type="button"
                        onClick={onDismissLogoutError}
                        className={`px-2 py-0.5 whitespace-nowrap ${focusRingCls} ${
                          disguiseEnabled
                            ? 'text-[#605e5c] hover:text-[#242424]'
                            : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-900 dark:hover:text-zinc-100'
                        }`}
                      >
                        Dismiss
                      </button>
                    )}
                  </div>
                </div>
              )}

              {hasKey && onSetupEncryption && (
                <div className="space-y-1.5 pt-1">
                  <div className="flex items-center justify-between gap-3 py-1">
                    <div>
                      <div
                        className={
                          disguiseEnabled
                            ? 'text-[#242424]'
                            : 'text-zinc-900 dark:text-zinc-100'
                        }
                      >
                        Encrypted chats
                      </div>
                      <div className="text-[11px] text-zinc-500">
                        {settingUpEncryption
                          ? 'Setting up encrypted chats…'
                          : setupEncryptionDone
                            ? 'Encrypted chats are set up.'
                            : 'Register this app to read and send encrypted chats.'}
                      </div>
                    </div>
                    <button
                      type="button"
                      aria-label={
                        settingUpEncryption
                          ? 'Setting up encrypted chats'
                          : 'Set up encrypted chats'
                      }
                      aria-busy={settingUpEncryption}
                      disabled={
                        settingUpEncryption || signingOut || isSignedOut
                      }
                      onClick={onSetupEncryption}
                      className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors disabled:opacity-50 ${focusRingCls} ${
                        disguiseEnabled
                          ? 'border-[#c8c6c4] bg-white text-[#242424] hover:bg-[#f3f2f1]'
                          : 'border-zinc-300 dark:border-zinc-700 text-zinc-800 dark:text-zinc-200 hover:bg-zinc-200/50 dark:hover:bg-zinc-800'
                      }`}
                    >
                      {settingUpEncryption
                        ? 'Setting up…'
                        : 'Set up encrypted chats'}
                    </button>
                  </div>
                  {setupEncryptionError && (
                    <div
                      role="alert"
                      className={`text-[11px] break-words ${
                        disguiseEnabled
                          ? 'text-[#a4262c]'
                          : 'text-red-700 dark:text-red-400'
                      }`}
                    >
                      {setupEncryptionError}
                    </div>
                  )}
                </div>
              )}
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
                    aria-label="Toggle sound"
                    aria-checked={soundEnabled}
                    onClick={onToggleSound}
                    className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${focusRingCls} ${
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
                    aria-label="Toggle notifications"
                    aria-checked={notificationsEnabled}
                    onClick={onToggleNotifications}
                    className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${focusRingCls} ${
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
                aria-label="Toggle read receipts"
                aria-checked={readReceiptsEnabled}
                onClick={onToggleReadReceipts}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${focusRingCls} ${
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
                aria-label="Toggle hide names"
                aria-checked={hideNames}
                onClick={onToggleHideNames}
                className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${focusRingCls} ${
                  hideNames ? activeToggleCls : inactiveToggleCls
                }`}
              >
                {hideNames ? 'On' : 'Off'}
              </button>
            </div>

            {!disguiseEnabled && onLock && (
              <div className="flex items-center justify-between gap-4 py-1">
                <div>
                  <div className="text-zinc-900 dark:text-zinc-100">
                    Lock screen
                  </div>
                  <div className="text-[11px] text-zinc-500">
                    Hide all chat content now (or press Esc)
                  </div>
                </div>
                <button
                  type="button"
                  aria-label="Lock now"
                  onClick={onLock}
                  className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${focusRingCls} ${inactiveToggleCls} hover:border-zinc-500 dark:hover:border-zinc-500`}
                >
                  Lock
                </button>
              </div>
            )}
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
                    Use the spreadsheet layout and cover screen
                  </div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-label="Toggle sheet view"
                  aria-checked={disguiseEnabled}
                  onClick={onToggleDisguise}
                  className={`px-2.5 py-1 border whitespace-nowrap shrink-0 transition-colors ${focusRingCls} ${
                    disguiseEnabled ? activeToggleCls : inactiveToggleCls
                  }`}
                >
                  {disguiseEnabled ? 'On' : 'Off'}
                </button>
              </div>

              {onCoverChange && (
                <div className="flex items-center justify-between gap-4 py-1">
                  <div
                    className={
                      disguiseEnabled
                        ? 'text-[#242424]'
                        : 'text-zinc-900 dark:text-zinc-100'
                    }
                  >
                    Cover screen
                  </div>
                  <div
                    className="flex items-center gap-1.5 shrink-0"
                    role="radiogroup"
                    aria-label="Cover screen"
                  >
                    <button
                      type="button"
                      role="radio"
                      aria-label="Spreadsheet cover screen"
                      aria-checked={cover === 'sheet'}
                      onClick={() => onCoverChange('sheet')}
                      className={`px-2.5 py-1 border whitespace-nowrap transition-colors ${focusRingCls} ${
                        cover === 'sheet' ? activeToggleCls : inactiveToggleCls
                      }`}
                    >
                      Spreadsheet
                    </button>
                    <button
                      type="button"
                      role="radio"
                      aria-label="Code editor cover screen"
                      aria-checked={cover === 'code'}
                      onClick={() => onCoverChange('code')}
                      className={`px-2.5 py-1 border whitespace-nowrap transition-colors ${focusRingCls} ${
                        cover === 'code' ? activeToggleCls : inactiveToggleCls
                      }`}
                    >
                      Code editor
                    </button>
                  </div>
                </div>
              )}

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
                    aria-label="Return shortcut"
                    value={unlockCombo}
                    onChange={(e) => onUnlockComboChange(e.target.value)}
                    className={`w-40 px-2 py-1 border text-[11px] ${focusRingCls} ${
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
                      aria-label={`Simulate connection: ${opt.label}`}
                      onClick={() => onSetConnectionState(opt.value)}
                      className={`px-2.5 py-1.5 border text-left transition-colors whitespace-nowrap ${focusRingCls} ${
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
