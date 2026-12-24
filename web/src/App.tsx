import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  backend,
  type Attachment,
  type BackendSnapshot,
  type Chat,
  type ConnectionState,
  type Message,
} from './backend';
import { ChatPickerModal } from './components/ChatPickerModal';
import { ContextMenu, type ContextMenuItem } from './components/ContextMenu';
import { AttachmentModal } from './components/AttachmentModal';
import { SettingsModal } from './components/SettingsModal';
import { LockScreen } from './components/LockScreen';
import { NormalView } from './normal/NormalView';
import { CodeCover } from './covers/code/CodeCover';
import { ChatSheet, type EditingTarget } from './sheet/ChatSheet';
import { CoverSheet } from './sheet/CoverSheet';
import { sheetTabs, type Row } from './sheet/rows';
import {
  CODE_COVER_FAVICON,
  CODE_COVER_TITLE,
  DISGUISE_FAVICON,
  DISGUISE_HEADER,
  DISGUISE_TITLE,
  isImeKey,
  sheetStatus,
  initialView,
  loadSettings,
  loadView,
  matchesCombo,
  saveSettings,
  saveView,
  type Settings,
  type View,
} from './disguise/disguise';
import { vietnameseIncludes } from './utils/vietnameseSearch';
import { createPrivacyNameResolver } from './utils/privacyNames';
import {
  getNotificationPermissionStatus,
  playQuietNotificationSound,
  requestNotificationPermission,
  showPrivateNotification,
  type NotificationSupportStatus,
} from './utils/sound';
import {
  copyTextToClipboard,
  extractCopyableText,
  extractMessageLink,
  getIndexFromNewest,
  HELP_LINES,
  KNOWN_COMMANDS,
  MUTE_DURATIONS,
  parseComposerInput,
  parsePositiveIndex,
  resolveMessageFromEnd,
  saveAttachmentLocally,
} from './utils/commands';

interface CommandOutput {
  kind: 'info' | 'error' | 'block';
  lines: string[];
}

interface FindMatch {
  messageId: string;
  indexFromNewest: number;
  timestamp: number;
  senderId: string;
  snippet: string;
}

interface FindResults {
  chatId: string;
  query: string;
  matches: FindMatch[];
}

interface PendingConfirm {
  action: 'unsend' | 'delete';
  chatId: string;
  messageId: string;
  indexFromNewest: number;
  expiresAt: number;
}

type ActiveContextMenu =
  | {
      kind: 'message';
      x: number;
      y: number;
      chatId: string;
      message: Message;
      indexFromNewest: number;
    }
  | {
      kind: 'chat';
      x: number;
      y: number;
      chat: Chat;
    };

const QUICK_REACTIONS = ['👍', '👀', '✅', '🔥', '🙏'];
const SHEET_QUICK_REACTIONS = ['👍', '❤️', '😂', '😮', '😢', '🙏'];
const IDLE_LOCK_MS = 2 * 60 * 1000;
const HOUR_MS = 60 * 60 * 1000;

function formatShortTime(ts: number): string {
  const d = new Date(ts);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${hh}:${mm}`;
}

function previewText(msg: Message, maxLen = 48): string {
  const base =
    msg.text.trim().length > 0
      ? msg.text
      : msg.attachment
        ? `[attachment] ${msg.attachment.name}`
        : msg.sticker
          ? `[sticker] ${msg.sticker.label}`
          : msg.sharedLink
            ? msg.sharedLink.url
            : '[empty]';
  const single = base.replace(/\s+/g, ' ').trim();
  if (single.length <= maxLen) return single;
  return `${single.slice(0, maxLen - 1)}…`;
}

export function App() {
  const [snapshot, setSnapshot] = useState<BackendSnapshot>(() =>
    backend.getSnapshot(),
  );
  const [activeChatId, setActiveChatId] = useState<string>(
    () => backend.getSnapshot().chats[0]?.id ?? '',
  );
  const [draftsByChat, setDraftsByChat] = useState<Record<string, string>>({});
  const [theme, setTheme] = useState<'dark' | 'light'>('dark');
  const [pickerOpen, setPickerOpen] = useState(false);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [loadingMoreChats, setLoadingMoreChats] = useState(false);

  // Step 2 states
  const [commandOutput, setCommandOutput] = useState<CommandOutput | null>(null);
  const [findResults, setFindResults] = useState<FindResults | null>(null);
  const [pendingConfirm, setPendingConfirm] = useState<PendingConfirm | null>(
    null,
  );
  const [openAttachment, setOpenAttachment] = useState<Attachment | null>(null);
  const [contextMenu, setContextMenu] = useState<ActiveContextMenu | null>(null);
  const sheetScrollByChatRef = useRef<Record<string, number>>({});

  const [settings, setSettings] = useState<Settings>(() =>
    loadSettings(typeof localStorage !== 'undefined' ? localStorage : null),
  );
  const [view, setView] = useState<View>(() =>
    initialView(
      backend.hadKeyInUrl,
      loadView(typeof sessionStorage !== 'undefined' ? sessionStorage : null),
    ),
  );
  const [sheetReplyToId, setSheetReplyToId] = useState<string | null>(null);
  const [sheetEditing, setSheetEditing] = useState<EditingTarget | null>(null);
  const [stashedDraft, setStashedDraft] = useState<string | null>(null);
  const [sheetNotice, setSheetNotice] = useState<string | null>(null);
  const [signInPromptOpen, setSignInPromptOpen] = useState(false);
  const [sheetConfirm, setSheetConfirm] = useState<{
    action: 'unsend' | 'delete';
    chatId: string;
    messageId: string;
    rowNum: number;
  } | null>(null);

  // Step 3 Settings & Privacy states
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [soundEnabled, setSoundEnabled] = useState(false);
  const [notificationsEnabled, setNotificationsEnabled] = useState(false);
  const [notificationPermission, setNotificationPermission] =
    useState<NotificationSupportStatus>(() => getNotificationPermissionStatus());
  const [readReceiptsEnabled, setReadReceiptsEnabled] = useState(
    () => settings.readReceipts,
  );
  const [hideNames, setHideNames] = useState(() => settings.hideNames);
  const [locked, setLocked] = useState(false);
  const [lockReason, setLockReason] = useState('Locked manually.');

  // E2EE setup & logout states
  const [setupPending, setSetupPending] = useState(false);
  const [setupSawStatus, setSetupSawStatus] = useState(false);
  const [setupError, setSetupError] = useState<string | null>(null);
  const [setupDone, setSetupDone] = useState(false);
  const [signingOut, setSigningOut] = useState(false);
  const [logoutError, setLogoutError] = useState<string | null>(null);

  // Persist settings and view
  useEffect(() => {
    saveSettings(
      typeof localStorage !== 'undefined' ? localStorage : null,
      settings,
    );
  }, [settings]);

  useEffect(() => {
    saveView(
      typeof sessionStorage !== 'undefined' ? sessionStorage : null,
      view,
    );
  }, [view]);

  // Refs so async/incoming backend listeners always see current lock & settings
  const lockedRef = useRef(locked);
  const viewRef = useRef(view);
  const disguiseRef = useRef(settings.disguise);
  const activeChatIdRef = useRef(activeChatId);
  const soundEnabledRef = useRef(soundEnabled);
  const notificationsEnabledRef = useRef(notificationsEnabled);
  const readReceiptsEnabledRef = useRef(readReceiptsEnabled);

  useEffect(() => {
    lockedRef.current = locked;
  }, [locked]);
  useEffect(() => {
    viewRef.current = view;
  }, [view]);
  useEffect(() => {
    disguiseRef.current = settings.disguise;
  }, [settings.disguise]);
  useEffect(() => {
    activeChatIdRef.current = activeChatId;
  }, [activeChatId]);
  useEffect(() => {
    soundEnabledRef.current = soundEnabled;
  }, [soundEnabled]);
  useEffect(() => {
    notificationsEnabledRef.current = notificationsEnabled;
  }, [notificationsEnabled]);
  useEffect(() => {
    readReceiptsEnabledRef.current = readReceiptsEnabled;
  }, [readReceiptsEnabled]);

  const { getChatLabel, getPersonLabel } = useMemo(
    () =>
      createPrivacyNameResolver(
        snapshot.chats,
        snapshot.people,
        snapshot.selfId,
        hideNames,
      ),
    [snapshot.chats, snapshot.people, snapshot.selfId, hideNames],
  );

  const flashSheetNotice = useCallback((text: string) => {
    setSheetNotice(text);
  }, []);

  useEffect(() => {
    if (!sheetNotice) return;
    const t = setTimeout(() => setSheetNotice(null), 6000);
    return () => clearTimeout(t);
  }, [sheetNotice]);

  // Track E2EE setup progress & completion from status frames
  useEffect(() => {
    if (!setupPending) return;
    if (
      snapshot.statusText === 'Setting up encrypted chats' ||
      snapshot.connectionState === 'reconnecting'
    ) {
      if (!setupSawStatus) setSetupSawStatus(true);
      return;
    }
    if (
      setupSawStatus &&
      snapshot.connectionState === 'connected' &&
      snapshot.statusText !== 'Setting up encrypted chats'
    ) {
      setSetupPending(false);
      setSetupSawStatus(false);
      setSetupError(null);
      setSetupDone(true);
    }
  }, [
    setupPending,
    setupSawStatus,
    snapshot.connectionState,
    snapshot.statusText,
  ]);

  // Complete logout once the bridge transitions to signed_out
  useEffect(() => {
    if (signingOut && snapshot.connectionState === 'signed_out') {
      setSigningOut(false);
      setLogoutError(null);
      setSettingsOpen(false);
      setActiveChatId('');
      setSheetEditing(null);
      setSheetReplyToId(null);
      flashSheetNotice('Signed out');
    }
  }, [signingOut, snapshot.connectionState, flashSheetNotice]);

  // Route bridge errors to row failures, modal/logout notices, or unchanged toasts / status-bar messages
  const lastErrorRef = useRef(snapshot.lastErrors?.at(-1));
  const settingsOpenRef = useRef(settingsOpen);
  settingsOpenRef.current = settingsOpen;
  const setupPendingRef = useRef(setupPending);
  setupPendingRef.current = setupPending;
  const signingOutRef = useRef(signingOut);
  signingOutRef.current = signingOut;

  useEffect(() => {
    const errors = snapshot.lastErrors ?? [];
    const prev = lastErrorRef.current;
    const fresh = errors.slice(prev ? errors.indexOf(prev) + 1 : 0);
    lastErrorRef.current = errors.at(-1);
    if (fresh.length === 0 || snapshot.replaced) return;

    for (const err of fresh) {
      if (!err.code) continue;
      if (signingOutRef.current && err.code === 'action_failed') {
        setSigningOut(false);
        setLogoutError(err.text);
        continue;
      }
      if (setupPendingRef.current && err.code === 'action_failed') {
        setSetupPending(false);
        setSetupSawStatus(false);
        setSetupError(err.text);
        if (!settingsOpenRef.current) {
          if (disguiseRef.current) {
            flashSheetNotice(err.text);
          } else {
            setCommandOutput({ kind: 'error', lines: [err.text] });
          }
        }
        continue;
      }
      if (
        err.code === 'refused' ||
        err.code === 'send_failed' ||
        err.code === 'action_failed' ||
        err.code === 'bad_request'
      ) {
        if (err.local) {
          // Row itself is already marked failed with err.text in wire state
          continue;
        }
        if (disguiseRef.current) {
          flashSheetNotice(err.text);
        } else {
          setCommandOutput({ kind: 'error', lines: [err.text] });
        }
      }
    }
  }, [snapshot.lastErrors, snapshot.replaced, flashSheetNotice]);

  const lockApp = useCallback(
    (reason: string) => {
      if (disguiseRef.current) {
        setView('cover');
      } else {
        setLocked(true);
        setLockReason(reason);
      }
      setPickerOpen(false);
      setOpenAttachment(null);
      setContextMenu(null);
      setSettingsOpen(false);
      setSheetConfirm(null);
      setSignInPromptOpen(false);
    },
    [],
  );

  const handleUnlock = useCallback(() => {
    setLocked(false);
    setView('chat');
  }, []);

  // Keep browser tab title & favicon stable in disguise mode and code cover
  useEffect(() => {
    if (settings.disguise) {
      const isCodeCover = view === 'cover' && settings.cover === 'code';
      document.title = isCodeCover ? CODE_COVER_TITLE : DISGUISE_TITLE;
      let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
      if (!link) {
        link = document.createElement('link');
        link.rel = 'icon';
        document.head.appendChild(link);
      }
      link.href = isCodeCover ? CODE_COVER_FAVICON : DISGUISE_FAVICON;
    } else {
      document.title = 'Local';
    }
  }, [settings.disguise, settings.cover, view]);

  // Global unlock shortcut when in disguise cover view
  useEffect(() => {
    if (!settings.disguise || view !== 'cover') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (matchesCombo(e, settings.combo)) {
        e.preventDefault();
        setView('chat');
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [settings.disguise, settings.combo, view]);

  // Sync dark/light class on <html>
  useEffect(() => {
    document.documentElement.classList.toggle(
      'dark',
      !settings.disguise && theme === 'dark',
    );
  }, [theme, settings.disguise]);

  // Subscribe to backend snapshots and auto-select first chat when RealBackend loads
  useEffect(() => {
    return backend.subscribe((next) => {
      setSnapshot(next);
      if (!activeChatIdRef.current && next.chats.length > 0) {
        const firstId = next.chats[0].id;
        activeChatIdRef.current = firstId;
        setActiveChatId(firstId);
        backend.openChat(firstId);
      }
    });
  }, []);

  // Handle incoming messages: sound, private notification, and read receipt — suppressed while locked/cover or in disguise
  useEffect(() => {
    return backend.subscribeIncoming((msg, chat) => {
      if (lockedRef.current || (disguiseRef.current && viewRef.current === 'cover')) {
        return;
      }

      if (msg.chatId === activeChatIdRef.current) {
        backend.markChatRead(msg.chatId, readReceiptsEnabledRef.current);
      }

      if (!disguiseRef.current && !backend.isChatMuted(chat)) {
        if (soundEnabledRef.current) {
          playQuietNotificationSound();
        }
        if (notificationsEnabledRef.current) {
          showPrivateNotification();
        }
      }
    });
  }, []);

  // Mark active chat read when unlocked and on chat view (respecting readReceiptsEnabled)
  useEffect(() => {
    const hidden = settings.disguise ? view === 'cover' : locked;
    if (!hidden && activeChatId) {
      backend.markChatRead(activeChatId, readReceiptsEnabled);
    }
  }, [settings.disguise, view, locked, activeChatId, readReceiptsEnabled]);

  // Lock immediately when the browser tab becomes hidden
  useEffect(() => {
    const onVisibilityChange = () => {
      if (document.visibilityState === 'hidden') {
        lockApp('Locked when tab was hidden.');
      }
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [lockApp]);

  // Lock automatically after 2 idle minutes while unlocked
  useEffect(() => {
    if (locked) return;

    let idleTimer: ReturnType<typeof setTimeout> | null = null;
    const resetIdle = () => {
      if (idleTimer) clearTimeout(idleTimer);
      idleTimer = setTimeout(() => {
        lockApp('Locked after 2 minutes of inactivity.');
      }, IDLE_LOCK_MS);
    };

    const events: Array<keyof WindowEventMap> = [
      'mousemove',
      'mousedown',
      'keydown',
      'wheel',
      'touchstart',
      'pointerdown',
    ];
    for (const ev of events) {
      window.addEventListener(ev, resetIdle, { passive: true });
    }
    resetIdle();

    return () => {
      if (idleTimer) clearTimeout(idleTimer);
      for (const ev of events) {
        window.removeEventListener(ev, resetIdle);
      }
    };
  }, [locked, lockApp]);

  // Global keyboard shortcuts (Ctrl+O picker, Esc locks when no modal/menu is open)
  useEffect(() => {
    if (locked) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (isImeKey(e)) return;
      if (e.ctrlKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === 'o') {
        e.preventDefault();
        setContextMenu(null);
        setSettingsOpen(false);
        setPickerOpen((prev) => !prev);
        return;
      }

      if (
        e.key === 'Escape' &&
        !pickerOpen &&
        !openAttachment &&
        !contextMenu &&
        !settingsOpen &&
        !sheetConfirm &&
        !signInPromptOpen
      ) {
        e.preventDefault();
        lockApp('Locked with Esc.');
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    locked,
    pickerOpen,
    openAttachment,
    contextMenu,
    settingsOpen,
    sheetConfirm,
    signInPromptOpen,
    lockApp,
  ]);

  // When locked (non-disguise), unmount ALL chat content completely from DOM (drafts stay in memory)
  if (!settings.disguise && locked) {
    return <LockScreen reason={lockReason} onUnlock={handleUnlock} />;
  }

  const sheetStatusText = sheetStatus(snapshot);
  const settingUpEncryption =
    snapshot.statusText === 'Setting up encrypted chats' || setupPending;
  const connectedStatusNote =
    snapshot.connectionState === 'connected' ? (snapshot.linkNote ?? null) : null;

  const handleSignIn = () => {
    setSignInPromptOpen(false);
    setSettingsOpen(false);
    setLogoutError(null);
    const sent = backend.login();
    if (sent) {
      flashSheetNotice('Waiting for sign-in window…');
    } else {
      flashSheetNotice('Open the link printed by the launcher');
    }
  };

  const handleSignOut = () => {
    if (signingOut) return;
    setLogoutError(null);
    const sent = backend.logout();
    if (sent) {
      setSigningOut(true);
    } else {
      setLogoutError('Not connected to the local bridge.');
    }
  };

  const handleSetupEncryption = () => {
    if (settingUpEncryption) return;
    setSetupError(null);
    setSetupDone(false);
    const sent = backend.setupEncryption();
    if (sent) {
      setSetupPending(true);
      setSetupSawStatus(false);
    } else {
      const msg = 'Not connected to the local bridge.';
      setSetupError(msg);
      if (!settingsOpen) {
        if (settings.disguise) {
          flashSheetNotice(msg);
        } else {
          setCommandOutput({ kind: 'error', lines: [msg] });
        }
      }
    }
  };

  const handleSheetStatusClick = () => {
    if (snapshot.replaced) return;
    if (snapshot.connectionState === 'signed_out') {
      if (backend.hasKey()) {
        setSignInPromptOpen(true);
      } else {
        setSettingsOpen(true);
      }
      return;
    }
    if (
      snapshot.connectionState === 'disconnected' ||
      snapshot.statusCode === 'offline' ||
      snapshot.statusCode === 'session_in_use'
    ) {
      void backend.reconnect();
      flashSheetNotice('Reconnecting…');
    }
  };

  if (settings.disguise && view === 'cover') {
    return (
      <>
        {settings.cover === 'code' ? (
          <CodeCover
            title={CODE_COVER_TITLE}
            status={sheetStatusText}
            onStatusClick={handleSheetStatusClick}
            onSettingsClick={() => setSettingsOpen(true)}
          />
        ) : (
          <CoverSheet
            title={DISGUISE_HEADER}
            status={sheetStatusText}
            onStatusClick={handleSheetStatusClick}
            onSettingsClick={() => setSettingsOpen(true)}
          />
        )}
        <SettingsModal
          open={settingsOpen}
          soundEnabled={soundEnabled}
          notificationsEnabled={notificationsEnabled}
          notificationPermission={notificationPermission}
          readReceiptsEnabled={readReceiptsEnabled}
          hideNames={hideNames}
          connectionState={snapshot.connectionState}
          showDevTools={backend.capabilities.devTools}
          canAuth={backend.capabilities.auth}
          hasKey={backend.hasKey()}
          disguiseEnabled={settings.disguise}
          cover={settings.cover}
          unlockCombo={settings.combo}
          lastErrors={snapshot.lastErrors}
          signingOut={signingOut}
          logoutError={logoutError}
          onDismissLogoutError={() => setLogoutError(null)}
          onSignIn={handleSignIn}
          onSignOut={handleSignOut}
          onToggleDisguise={() =>
            setSettings((prev) => ({ ...prev, disguise: !prev.disguise }))
          }
          onCoverChange={(cover) =>
            setSettings((prev) => ({ ...prev, cover }))
          }
          onUnlockComboChange={(combo) =>
            setSettings((prev) => ({ ...prev, combo }))
          }
          onToggleSound={() => setSoundEnabled((prev) => !prev)}
          onToggleNotifications={() => void handleToggleNotifications()}
          onToggleReadReceipts={() => {
            setReadReceiptsEnabled((prev) => {
              setSettings((s) => ({ ...s, readReceipts: !prev }));
              return !prev;
            });
          }}
          onToggleHideNames={() => {
            setHideNames((prev) => {
              setSettings((s) => ({ ...s, hideNames: !prev }));
              return !prev;
            });
          }}
          onSetConnectionState={(s) => backend.setConnectionState(s)}
          onClose={() => setSettingsOpen(false)}
        />
      </>
    );
  }

  const activeChat =
    snapshot.chats.find((c) => c.id === activeChatId) ?? snapshot.chats[0];
  const activeMessages = activeChat
    ? snapshot.messagesByChat[activeChat.id] ?? []
    : [];

  const showInfo = (text: string) =>
    setCommandOutput({ kind: 'info', lines: [text] });
  const showError = (text: string) =>
    setCommandOutput({ kind: 'error', lines: [text] });
  const showBlock = (lines: string[]) =>
    setCommandOutput({ kind: 'block', lines });

  const handleSelectChat = (chatId: string) => {
    setActiveChatId(chatId);
    backend.openChat(chatId);
    backend.markChatRead(chatId, readReceiptsEnabled);
    setFindResults(null);
    setContextMenu(null);
  };

  const handleDraftChange = (value: string) => {
    if (!activeChat) return;
    setDraftsByChat((prev) => ({
      ...prev,
      [activeChat.id]: value,
    }));
  };

  const handleToggleNotifications = async () => {
    if (notificationsEnabled) {
      setNotificationsEnabled(false);
      return;
    }
    const status = await requestNotificationPermission();
    setNotificationPermission(status);
    setNotificationsEnabled(status === 'granted');
  };

  const handleSetConnectionState = (next: ConnectionState) => {
    backend.setConnectionState(next);
  };

  const handleLoadOlderForChat = async (chatId: string, announce = false) => {
    if (loadingOlder) return;
    setLoadingOlder(true);
    try {
      const count = await backend.loadOlderMessages(chatId);
      if (announce) {
        showInfo(
          count > 0
            ? `Loaded ${count} older message${count === 1 ? '' : 's'}.`
            : 'No older messages to load.',
        );
      }
    } finally {
      setLoadingOlder(false);
    }
  };

  const handleLoadMoreChats = async (announce = false) => {
    if (loadingMoreChats) return;
    setLoadingMoreChats(true);
    try {
      const count = await backend.loadMoreChats();
      if (announce) {
        showInfo(
          count > 0
            ? `Loaded ${count} more chat${count === 1 ? '' : 's'}.`
            : 'No more chats to load.',
        );
      }
    } finally {
      setLoadingMoreChats(false);
    }
  };

  const requestConfirmedAction = (
    action: 'unsend' | 'delete',
    chat: Chat,
    target: Message,
    indexFromNewest: number,
  ) => {
    const now = Date.now();
    if (
      pendingConfirm &&
      pendingConfirm.action === action &&
      pendingConfirm.chatId === chat.id &&
      pendingConfirm.messageId === target.id &&
      now <= pendingConfirm.expiresAt
    ) {
      setPendingConfirm(null);
      try {
        if (action === 'unsend') {
          backend.unsendMessage(chat.id, target.id);
          showInfo(`Unsent message #${indexFromNewest}.`);
        } else {
          backend.deleteMessage(chat.id, target.id);
          showInfo(`Deleted message #${indexFromNewest} locally.`);
        }
      } catch (err) {
        showError(err instanceof Error ? err.message : 'Action failed.');
      }
      return;
    }

    setPendingConfirm({
      action,
      chatId: chat.id,
      messageId: target.id,
      indexFromNewest,
      expiresAt: now + 10_000,
    });
    const sender = getPersonLabel(target.senderId);
    const cmdHint =
      action === 'unsend'
        ? `/unsend${indexFromNewest > 1 ? ` ${indexFromNewest}` : ''}`
        : `/delete${indexFromNewest > 1 ? ` ${indexFromNewest}` : ''}`;
    showInfo(
      `Confirm ${action} of #${indexFromNewest} (${sender}: "${previewText(target, 40)}"): repeat ${cmdHint} within 10s.`,
    );
  };

  const handleCopyMessage = async (msg: Message, n: number) => {
    const text = extractCopyableText(msg);
    if (!text) {
      showError(`Message #${n} has no copyable text.`);
      return;
    }
    const ok = await copyTextToClipboard(text);
    showInfo(
      ok
        ? `Copied message #${n}.`
        : `Could not access clipboard; message #${n}: ${previewText(msg, 80)}`,
    );
  };

  const handleInspectLink = async (msg: Message, n: number) => {
    const link = extractMessageLink(msg);
    if (!link) {
      showError(`Message #${n} does not contain a link.`);
      return;
    }
    const ok = await copyTextToClipboard(link.url);
    const label = link.title ? `${link.title} — ` : '';
    showInfo(
      `Link (#${n}): ${label}${link.url}${ok ? ' (copied to clipboard)' : ''}`,
    );
  };

  const handleSaveAttachment = (attachment: Attachment) => {
    saveAttachmentLocally(attachment);
    showInfo(`Saved ${attachment.name}.`);
  };

  const resolveAttachmentTarget = (
    messages: Message[],
    nArg?: number,
  ): { msg: Message; n: number } | { error: string } => {
    if (nArg !== undefined) {
      const target = resolveMessageFromEnd(messages, nArg);
      if (!target) {
        return { error: `Message #${nArg} not found.` };
      }
      if (!target.attachment || target.unsent) {
        const latestIdx = [...messages]
          .reverse()
          .findIndex((m) => !m.unsent && Boolean(m.attachment));
        const hint =
          latestIdx !== -1
            ? ` Latest attachment is at #${latestIdx + 1}.`
            : '';
        return { error: `Message #${nArg} has no attachment.${hint}` };
      }
      return { msg: target, n: nArg };
    }

    for (let i = messages.length - 1; i >= 0; i -= 1) {
      const m = messages[i];
      if (!m.unsent && m.attachment) {
        return { msg: m, n: messages.length - i };
      }
    }
    return { error: 'No attachment found in this chat.' };
  };

  const resolveLinkTarget = (
    messages: Message[],
    nArg?: number,
  ): { msg: Message; n: number } | { error: string } => {
    if (nArg !== undefined) {
      const target = resolveMessageFromEnd(messages, nArg);
      if (!target) {
        return { error: `Message #${nArg} not found.` };
      }
      if (!extractMessageLink(target)) {
        const latestIdx = [...messages]
          .reverse()
          .findIndex((m) => extractMessageLink(m) !== null);
        const hint =
          latestIdx !== -1 ? ` Latest link is at #${latestIdx + 1}.` : '';
        return { error: `Message #${nArg} has no link.${hint}` };
      }
      return { msg: target, n: nArg };
    }

    for (let i = messages.length - 1; i >= 0; i -= 1) {
      const m = messages[i];
      if (extractMessageLink(m)) {
        return { msg: m, n: messages.length - i };
      }
    }
    return { error: 'No link found in this chat.' };
  };

  const executeCommand = (name: string, rest: string): boolean => {
    if (!activeChat) return false;

    if (!KNOWN_COMMANDS.has(name)) {
      showError(
        `Unknown command "/${name}". Type /help for commands, or start with // to send literal "/".`,
      );
      return false;
    }

    const messages = activeMessages;

    switch (name) {
      case 'help': {
        showBlock(HELP_LINES);
        return true;
      }

      case 'status': {
        const rate = backend.getRateLimitStatus();
        const muted = backend.isChatMuted(activeChat);
        const flags: string[] = [];
        if (activeChat.pinned) flags.push('pinned');
        if (muted) flags.push('muted');
        if (activeChat.e2eeReadOnly) flags.push('read-only');
        const lines = [
          `Connection    : ${snapshot.connectionState}`,
          `Chat          : ${getChatLabel(activeChat)}${flags.length ? ` (${flags.join(', ')})` : ''}`,
          `Messages      : ${messages.length} loaded${activeChat.hasOlderMessages ? ' (older available)' : ' (all loaded)'}`,
          `Chats         : ${snapshot.chats.length} loaded${snapshot.hasMoreChats ? ' (more available)' : ' (all loaded)'}`,
        ];
        if (backend.capabilities.rateLimit) {
          lines.push(
            `Rate limit    : ${rate.last5s}/${rate.limit5s} in 5s · ${rate.last60s}/${rate.limit60s} in 60s`,
          );
        }
        lines.push(
          `Read receipts : ${readReceiptsEnabled ? 'on' : 'off'} · Hide names: ${hideNames ? 'on' : 'off'}`,
        );
        showBlock(lines);
        return true;
      }

      case 'reconnect': {
        if (snapshot.connectionState === 'signed_out') {
          showError(
            'Signed out — cannot reconnect. Change connection state in Settings.',
          );
          return true;
        }
        showInfo('Reconnecting…');
        void backend.reconnect().then((state) => {
          showInfo(`Connection state: ${state}.`);
        });
        return true;
      }

      case 'older': {
        void handleLoadOlderForChat(activeChat.id, true);
        return true;
      }

      case 'more': {
        void handleLoadMoreChats(true);
        return true;
      }

      case 'pin': {
        const changed = backend.pinChat(activeChat.id);
        showInfo(changed ? 'Pinned chat.' : 'Chat is already pinned.');
        return true;
      }

      case 'unpin': {
        const changed = backend.unpinChat(activeChat.id);
        showInfo(changed ? 'Unpinned chat.' : 'Chat is not pinned.');
        return true;
      }

      case 'mute': {
        if (!rest) {
          backend.muteChat(activeChat.id, null);
          showInfo('Muted chat.');
          return true;
        }
        const preset = MUTE_DURATIONS[rest.toLowerCase()];
        if (!preset) {
          showError('Usage: /mute [15m|8h|1d]');
          return false;
        }
        backend.muteChat(activeChat.id, preset.ms);
        showInfo(`Muted chat for ${preset.label}.`);
        return true;
      }

      case 'unmute': {
        const changed = backend.unmuteChat(activeChat.id);
        showInfo(changed ? 'Unmuted chat.' : 'Chat is not muted.');
        return true;
      }

      case 'find': {
        if (!rest) {
          showError('Usage: /find TEXT');
          return false;
        }
        const matches: FindMatch[] = [];
        for (let i = messages.length - 1; i >= 0; i -= 1) {
          const m = messages[i];
          if (m.unsent) continue;
          const haystack = [
            m.text,
            m.attachment?.name ?? '',
            m.sharedLink?.title ?? '',
            m.sharedLink?.url ?? '',
            m.sticker?.label ?? '',
          ].join(' ');
          if (vietnameseIncludes(haystack, rest)) {
            matches.push({
              messageId: m.id,
              indexFromNewest: messages.length - i,
              timestamp: m.timestamp,
              senderId: m.senderId,
              snippet: previewText(m, 76),
            });
          }
        }
        setFindResults({ chatId: activeChat.id, query: rest, matches });
        if (matches.length > 0) {
          setCommandOutput(null);
        } else {
          showInfo(`No matches for "${rest}" in this chat.`);
        }
        return true;
      }

      case 'copy': {
        let n = 1;
        if (rest) {
          const parsed = parsePositiveIndex(rest);
          if (!parsed) {
            showError('Usage: /copy [N]');
            return false;
          }
          n = parsed;
        }
        const target = resolveMessageFromEnd(messages, n);
        if (!target) {
          showError(`Message #${n} not found.`);
          return false;
        }
        void handleCopyMessage(target, n);
        return true;
      }

      case 'o':
      case 's': {
        let nArg: number | undefined;
        if (rest) {
          const parsed = parsePositiveIndex(rest);
          if (!parsed) {
            showError(`Usage: /${name} [N]`);
            return false;
          }
          nArg = parsed;
        }
        const resolved = resolveAttachmentTarget(messages, nArg);
        if ('error' in resolved) {
          showError(resolved.error);
          return false;
        }
        const att = resolved.msg.attachment!;
        if (name === 'o') {
          setOpenAttachment(att);
          setCommandOutput(null);
        } else {
          handleSaveAttachment(att);
        }
        return true;
      }

      case 'link': {
        let nArg: number | undefined;
        if (rest) {
          const parsed = parsePositiveIndex(rest);
          if (!parsed) {
            showError('Usage: /link [N]');
            return false;
          }
          nArg = parsed;
        }
        const resolved = resolveLinkTarget(messages, nArg);
        if ('error' in resolved) {
          showError(resolved.error);
          return false;
        }
        void handleInspectLink(resolved.msg, resolved.n);
        return true;
      }

      case 'reply': {
        if (!rest) {
          showError('Usage: /reply TEXT');
          return false;
        }
        if (activeChat.e2eeReadOnly) {
          showError(
            activeChat.e2eeReason ?? 'Cannot send in a read-only chat.',
          );
          return false;
        }
        const newest = [...messages].reverse().find((m) => !m.unsent);
        const targetId = newest?.id;
        if (!targetId) {
          showError('No message to reply to.');
          return false;
        }
        setCommandOutput(null);
        void backend.sendMessage(activeChat.id, rest, targetId).catch((err) => {
          showError(err instanceof Error ? err.message : 'Send failed.');
        });
        return true;
      }

      case 'react': {
        const parts = rest.split(/\s+/).filter(Boolean);
        if (parts.length === 0 || parts.length > 2) {
          showError('Usage: /react EMOJI [N]');
          return false;
        }
        const emoji = parts[0];
        let n = 1;
        if (parts.length === 2) {
          const parsed = parsePositiveIndex(parts[1]);
          if (!parsed) {
            showError('Usage: /react EMOJI [N]');
            return false;
          }
          n = parsed;
        }
        const target = resolveMessageFromEnd(messages, n);
        if (!target) {
          showError(`Message #${n} not found.`);
          return false;
        }
        try {
          backend.addReaction(activeChat.id, target.id, emoji);
          setCommandOutput(null);
          return true;
        } catch (err) {
          showError(err instanceof Error ? err.message : 'Cannot react.');
          return false;
        }
      }

      case 'unreact': {
        let n = 1;
        if (rest) {
          const parsed = parsePositiveIndex(rest);
          if (!parsed) {
            showError('Usage: /unreact [N]');
            return false;
          }
          n = parsed;
        }
        const target = resolveMessageFromEnd(messages, n);
        if (!target) {
          showError(`Message #${n} not found.`);
          return false;
        }
        try {
          const removed = backend.removeReaction(activeChat.id, target.id);
          if (removed) {
            showInfo(`Removed your reaction from message #${n}.`);
          } else {
            showInfo(`No reaction from you on message #${n}.`);
          }
          return true;
        } catch (err) {
          showError(err instanceof Error ? err.message : 'Cannot unreact.');
          return false;
        }
      }

      case 'edit': {
        if (!rest) {
          showError('Usage: /edit TEXT');
          return false;
        }
        const target = [...messages]
          .reverse()
          .find(
            (m) =>
              m.senderId === snapshot.selfId &&
              m.status === 'sent' &&
              !m.unsent,
          );
        if (!target) {
          showError('No editable sent message from you in this chat.');
          return false;
        }
        try {
          backend.editMessage(activeChat.id, target.id, rest);
          setCommandOutput(null);
          return true;
        } catch (err) {
          showError(err instanceof Error ? err.message : 'Cannot edit message.');
          return false;
        }
      }

      case 'unsend': {
        if (activeChat.e2eeReadOnly) {
          showError(
            activeChat.e2eeReason ?? 'Cannot unsend in a read-only chat.',
          );
          return false;
        }
        let target: Message | null = null;
        let n = 1;
        if (rest) {
          const parsed = parsePositiveIndex(rest);
          if (!parsed) {
            showError('Usage: /unsend [N]');
            return false;
          }
          n = parsed;
          target = resolveMessageFromEnd(messages, n);
        } else {
          const found = [...messages]
            .reverse()
            .find(
              (m) =>
                m.senderId === snapshot.selfId &&
                m.status === 'sent' &&
                !m.unsent,
            );
          if (found) {
            target = found;
            n = getIndexFromNewest(messages, found.id);
          }
        }
        if (!target) {
          showError('No sent message from you found to unsend.');
          return false;
        }
        if (target.senderId !== snapshot.selfId) {
          showError(
            `Message #${n} is not yours; only your own messages can be unsent.`,
          );
          return false;
        }
        if (target.unsent || target.status !== 'sent') {
          showError(`Message #${n} cannot be unsent.`);
          return false;
        }
        requestConfirmedAction('unsend', activeChat, target, n);
        return true;
      }

      case 'delete': {
        if (activeChat.e2ee) {
          showError('Delete for me is not available in encrypted chats.');
          return false;
        }
        let n = 1;
        if (rest) {
          const parsed = parsePositiveIndex(rest);
          if (!parsed) {
            showError('Usage: /delete [N]');
            return false;
          }
          n = parsed;
        }
        const target = resolveMessageFromEnd(messages, n);
        if (!target) {
          showError(`Message #${n} not found.`);
          return false;
        }
        requestConfirmedAction('delete', activeChat, target, n);
        return true;
      }

      case 'retry': {
        const failed = [...messages]
          .reverse()
          .find((m) => m.senderId === snapshot.selfId && m.status === 'failed');
        if (!failed) {
          showInfo('No failed message to retry.');
          return true;
        }
        setCommandOutput(null);
        void backend.retryMessage(activeChat.id, failed.id).catch((err) => {
          showError(err instanceof Error ? err.message : 'Retry failed.');
        });
        return true;
      }

      default:
        return false;
    }
  };

  const handleComposerSubmit = (
    rawText: string,
    replyToId?: string,
  ): boolean => {
    if (!activeChat) return false;
    const parsed = parseComposerInput(rawText);
    if (parsed.kind === 'empty') return false;

    if (parsed.kind === 'command') {
      return executeCommand(parsed.name, parsed.rest);
    }

    const messageText = parsed.text;

    if (activeChat.e2eeReadOnly) {
      showError(
        activeChat.e2eeReason ?? 'This chat is read-only; cannot send messages.',
      );
      return false;
    }

    setCommandOutput(null);
    void backend
      .sendMessage(activeChat.id, messageText, replyToId)
      .catch((err) => {
        showError(err instanceof Error ? err.message : 'Send failed.');
      });
    return true;
  };

  const buildContextMenuProps = () => {
    if (!contextMenu) return null;

    if (contextMenu.kind === 'chat') {
      const chat = contextMenu.chat;
      const chatLabel = getChatLabel(chat);
      const muted = backend.isChatMuted(chat);
      const items: ContextMenuItem[] = [
        chat.pinned
          ? {
              id: 'unpin',
              label: 'Unpin chat',
              hint: '/unpin',
              onSelect: () => {
                backend.unpinChat(chat.id);
                showInfo(`Unpinned ${chatLabel}.`);
              },
            }
          : {
              id: 'pin',
              label: 'Pin chat',
              hint: '/pin',
              onSelect: () => {
                backend.pinChat(chat.id);
                showInfo(`Pinned ${chatLabel}.`);
              },
            },
      ];

      if (muted) {
        items.push({
          id: 'unmute',
          label: 'Unmute',
          hint: '/unmute',
          onSelect: () => {
            backend.unmuteChat(chat.id);
            showInfo(`Unmuted ${chatLabel}.`);
            flashSheetNotice(`Unmuted ${chatLabel}`);
          },
        });
      } else if (settings.disguise) {
        items.push(
          {
            id: 'mute-1h',
            label: 'Mute 1h',
            onSelect: () => {
              backend.muteChat(chat.id, HOUR_MS);
              flashSheetNotice(`Muted ${chatLabel} (1h)`);
            },
          },
          {
            id: 'mute-8h',
            label: 'Mute 8h',
            onSelect: () => {
              backend.muteChat(chat.id, 8 * HOUR_MS);
              flashSheetNotice(`Muted ${chatLabel} (8h)`);
            },
          },
          {
            id: 'mute-indef',
            label: 'Mute until turned on',
            onSelect: () => {
              backend.muteChat(chat.id, null);
              flashSheetNotice(`Muted ${chatLabel}`);
            },
          },
        );
      } else {
        items.push(
          {
            id: 'mute-15m',
            label: 'Mute 15m',
            hint: '/mute 15m',
            onSelect: () => {
              backend.muteChat(chat.id, MUTE_DURATIONS['15m'].ms);
              showInfo(`Muted ${chatLabel} for 15m.`);
            },
          },
          {
            id: 'mute-8h',
            label: 'Mute 8h',
            hint: '/mute 8h',
            onSelect: () => {
              backend.muteChat(chat.id, MUTE_DURATIONS['8h'].ms);
              showInfo(`Muted ${chatLabel} for 8h.`);
            },
          },
          {
            id: 'mute-1d',
            label: 'Mute 1d',
            hint: '/mute 1d',
            onSelect: () => {
              backend.muteChat(chat.id, MUTE_DURATIONS['1d'].ms);
              showInfo(`Muted ${chatLabel} for 1d.`);
            },
          },
          {
            id: 'mute-indef',
            label: 'Mute',
            hint: '/mute',
            onSelect: () => {
              backend.muteChat(chat.id, null);
              showInfo(`Muted ${chatLabel}.`);
            },
          },
        );
      }

      if (settings.disguise) {
        items.push({
          id: 'toggle-hide-names',
          label: hideNames ? 'Show names' : 'Hide names',
          onSelect: () => {
            setHideNames((prev) => {
              setSettings((s) => ({ ...s, hideNames: !prev }));
              return !prev;
            });
          },
        });
      }

      if (chat.hasOlderMessages) {
        items.push({
          id: 'older',
          label: 'Load older messages',
          hint: '/older',
          onSelect: () => {
            handleSelectChat(chat.id);
            void handleLoadOlderForChat(chat.id, true);
          },
        });
      }

      return {
        x: contextMenu.x,
        y: contextMenu.y,
        header: chatLabel,
        items,
      };
    }

    const { message: msg, indexFromNewest: n } = contextMenu;
    const chat = snapshot.chats.find((c) => c.id === contextMenu.chatId);
    if (!chat) return null;

    const isSelf = msg.senderId === snapshot.selfId;
    const senderName = getPersonLabel(msg.senderId);
    const hasOwnReaction = msg.reactions.some((r) =>
      r.userIds.includes(snapshot.selfId),
    );
    const link = extractMessageLink(msg);
    const copyable = extractCopyableText(msg);
    const now = Date.now();
    const unsendPending =
      pendingConfirm?.action === 'unsend' &&
      pendingConfirm.chatId === chat.id &&
      pendingConfirm.messageId === msg.id &&
      now <= pendingConfirm.expiresAt;
    const deletePending =
      pendingConfirm?.action === 'delete' &&
      pendingConfirm.chatId === chat.id &&
      pendingConfirm.messageId === msg.id &&
      now <= pendingConfirm.expiresAt;

    const items: ContextMenuItem[] = [];

    if (!msg.unsent && !chat.e2eeReadOnly) {
      items.push({
        id: 'reply',
        label: 'Reply',
        hint: '/reply',
        onSelect: () => {
          setSheetReplyToId(msg.id);
        },
      });
    }

    if (!msg.unsent && !chat.e2eeReadOnly && hasOwnReaction) {
      items.push({
        id: 'unreact',
        label: 'Remove reaction',
        hint: `/unreact ${n}`,
        onSelect: () => {
          backend.removeReaction(chat.id, msg.id);
          showInfo(`Removed your reaction from message #${n}.`);
        },
      });
    }

    if (isSelf && msg.status === 'sent' && !msg.unsent && !chat.e2eeReadOnly) {
      items.push({
        id: 'edit',
        label: 'Edit',
        hint: '/edit',
        onSelect: () => {
          const rowNum = activeMessages.length - n + 2;
          setSheetReplyToId(null);
          setStashedDraft(draftsByChat[chat.id] ?? '');
          setSheetEditing({ messageId: msg.id, rowNum });
          setDraftsByChat((prev) => ({ ...prev, [chat.id]: msg.text }));
        },
      });
    }

    if (isSelf && msg.status === 'failed' && !chat.e2eeReadOnly) {
      items.push({
        id: 'retry',
        label: 'Retry sending',
        hint: '/retry',
        onSelect: () => {
          setCommandOutput(null);
          void backend.retryMessage(chat.id, msg.id).catch((err) => {
            showError(err instanceof Error ? err.message : 'Retry failed.');
          });
        },
      });
    }

    if (!msg.unsent && msg.attachment) {
      const att = msg.attachment;
      items.push(
        {
          id: 'open-att',
          label: 'Open attachment',
          hint: `/o ${n}`,
          onSelect: () => {
            setOpenAttachment(att);
            setCommandOutput(null);
          },
        },
        {
          id: 'save-att',
          label: 'Save attachment',
          hint: `/s ${n}`,
          onSelect: () => handleSaveAttachment(att),
        },
      );
    }

    if (link) {
      items.push({
        id: 'link',
        label: 'Copy link',
        hint: `/link ${n}`,
        onSelect: () => {
          void handleInspectLink(msg, n);
        },
      });
    }

    if (copyable) {
      items.push({
        id: 'copy',
        label: 'Copy text',
        hint: `/copy ${n}`,
        onSelect: () => {
          void handleCopyMessage(msg, n);
        },
      });
    }

    if (isSelf && msg.status === 'sent' && !msg.unsent && !chat.e2eeReadOnly) {
      items.push({
        id: 'unsend',
        label: unsendPending ? 'Confirm unsend' : 'Unsend',
        hint: `/unsend${n > 1 ? ` ${n}` : ''}`,
        danger: true,
        onSelect: () => {
          if (settings.disguise) {
            setSheetConfirm({
              action: 'unsend',
              chatId: chat.id,
              messageId: msg.id,
              rowNum: activeMessages.length - n + 2,
            });
          } else {
            requestConfirmedAction('unsend', chat, msg, n);
          }
        },
      });
    }

    if (!chat.e2ee) {
      items.push({
        id: 'delete',
        label: settings.disguise
          ? 'Delete for me'
          : deletePending
            ? 'Confirm delete'
            : 'Delete locally',
        hint: `/delete ${n}`,
        danger: true,
        onSelect: () => {
          if (settings.disguise) {
            setSheetConfirm({
              action: 'delete',
              chatId: chat.id,
              messageId: msg.id,
              rowNum: activeMessages.length - n + 2,
            });
          } else {
            requestConfirmedAction('delete', chat, msg, n);
          }
        },
      });
    }

    return {
      x: contextMenu.x,
      y: contextMenu.y,
      header: settings.disguise
        ? `R${activeMessages.length - n + 2} · ${formatShortTime(msg.timestamp)} · ${senderName}`
        : `#${n} · ${formatShortTime(msg.timestamp)} · ${senderName}`,
      quickReactions:
        !msg.unsent && !chat.e2eeReadOnly
          ? settings.disguise
            ? SHEET_QUICK_REACTIONS
            : QUICK_REACTIONS
          : undefined,
      onQuickReact: (emoji: string) => {
        try {
          backend.addReaction(chat.id, msg.id, emoji);
        } catch (err) {
          showError(err instanceof Error ? err.message : 'Cannot react.');
        }
      },
      items,
    };
  };

  const menuProps = buildContextMenuProps();

  if (settings.disguise) {
    const unreadMap: Record<string, number> = {};
    for (const c of snapshot.chats) unreadMap[c.id] = c.unreadCount;
    const pinnedIds = snapshot.chats.filter((c) => c.pinned).map((c) => c.id);
    const tabItems = sheetTabs(
      snapshot.chats,
      pinnedIds,
      unreadMap,
      hideNames,
      getChatLabel,
    );

    const handleRowContextMenu = (
      row: Row,
      msg: Message,
      e: React.MouseEvent,
    ) => {
      const idxFromNewest = activeMessages.length - (row.n - 2);
      setContextMenu({
        kind: 'message',
        chatId: activeChat?.id ?? '',
        message: msg,
        indexFromNewest: idxFromNewest,
        x: e.clientX,
        y: e.clientY,
      });
    };

    const handleCancelSheetEdit = () => {
      if (activeChat && stashedDraft !== null) {
        setDraftsByChat((prev) => ({ ...prev, [activeChat.id]: stashedDraft }));
      }
      setStashedDraft(null);
      setSheetEditing(null);
    };

    const handleCommitSheetEdit = (messageId: string, newText: string) => {
      if (!activeChat) return;
      try {
        backend.editMessage(activeChat.id, messageId, newText);
        if (stashedDraft !== null) {
          setDraftsByChat((prev) => ({ ...prev, [activeChat.id]: stashedDraft }));
        } else {
          setDraftsByChat((prev) => ({ ...prev, [activeChat.id]: '' }));
        }
        setStashedDraft(null);
        setSheetEditing(null);
      } catch {
        flashSheetNotice("Couldn't save changes");
      }
    };

    const effectiveNotice =
      sheetNotice ??
      (snapshot.connectionState === 'signed_out' &&
      backend.hasKey() &&
      snapshot.chats.length === 0
        ? 'Click "Sign-in needed" to open the sign-in window'
        : null);

    return (
      <>
        <ChatSheet
          title={DISGUISE_HEADER}
          activeChat={activeChat}
          messages={activeMessages}
          selfId={snapshot.selfId}
          getPersonLabel={getPersonLabel}
          draft={activeChat ? draftsByChat[activeChat.id] ?? '' : ''}
          onDraftChange={handleDraftChange}
          onSend={(text, replyToId) => {
            if (!activeChat) return;
            void backend.sendMessage(activeChat.id, text, replyToId).catch(() => {
              flashSheetNotice("Couldn't save changes");
            });
          }}
          onRetry={(messageId) => {
            if (!activeChat) return;
            void backend.retryMessage(activeChat.id, messageId).catch(() => {
              flashSheetNotice("Couldn't save changes");
            });
          }}
          editingTarget={sheetEditing}
          onCommitEdit={handleCommitSheetEdit}
          onCancelEdit={handleCancelSheetEdit}
          tabs={tabItems}
          hasMoreTabs={snapshot.hasMoreChats}
          onTab={(chatId) => {
            setSheetEditing(null);
            setStashedDraft(null);
            setSheetReplyToId(null);
            handleSelectChat(chatId);
          }}
          onTabContextMenu={(tab, e) => {
            const chat = snapshot.chats.find((c) => c.id === tab.id);
            if (chat) {
              setContextMenu({ kind: 'chat', chat, x: e.clientX, y: e.clientY });
            }
          }}
          onMoreTabs={() => setPickerOpen(true)}
          onRowContextMenu={handleRowContextMenu}
          onLoadOlder={() => {
            if (activeChat) void handleLoadOlderForChat(activeChat.id, false);
          }}
          loadingOlder={loadingOlder}
          status={sheetStatusText}
          statusText={connectedStatusNote}
          statusNotice={effectiveNotice}
          onStatusClick={handleSheetStatusClick}
          onSettingsClick={() => setSettingsOpen(true)}
          onTyping={(chatId, typing) => {
            backend.setTyping(chatId, typing);
          }}
          onSetupEncryption={handleSetupEncryption}
          settingUpEncryption={settingUpEncryption}
          signingOut={signingOut}
          logoutError={logoutError}
          onRetryLogout={handleSignOut}
          onDismissLogoutError={() => setLogoutError(null)}
          replyToId={sheetReplyToId}
          onCancelReply={() => setSheetReplyToId(null)}
          savedScrollTop={
            activeChat ? sheetScrollByChatRef.current[activeChat.id] : undefined
          }
          onScrollTopChange={(chatId, top) => {
            sheetScrollByChatRef.current[chatId] = top;
          }}
        />

        <ChatPickerModal
          open={pickerOpen}
          chats={snapshot.chats}
          activeChatId={activeChat?.id ?? ''}
          getChatLabel={getChatLabel}
          sheetMode
          hasMoreChats={snapshot.hasMoreChats}
          loadingMoreChats={loadingMoreChats}
          onLoadMoreChats={() => void handleLoadMoreChats(false)}
          onSelect={(chatId) => {
            setSheetEditing(null);
            setStashedDraft(null);
            setSheetReplyToId(null);
            handleSelectChat(chatId);
          }}
          onClose={() => setPickerOpen(false)}
        />

        <SettingsModal
          open={settingsOpen}
          soundEnabled={soundEnabled}
          notificationsEnabled={notificationsEnabled}
          notificationPermission={notificationPermission}
          readReceiptsEnabled={readReceiptsEnabled}
          hideNames={hideNames}
          connectionState={snapshot.connectionState}
          showDevTools={backend.capabilities.devTools}
          canAuth={backend.capabilities.auth}
          hasKey={backend.hasKey()}
          disguiseEnabled={settings.disguise}
          cover={settings.cover}
          unlockCombo={settings.combo}
          lastErrors={snapshot.lastErrors}
          statusNote={connectedStatusNote}
          onSetupEncryption={handleSetupEncryption}
          settingUpEncryption={settingUpEncryption}
          setupEncryptionError={setupError}
          setupEncryptionDone={setupDone}
          signingOut={signingOut}
          logoutError={logoutError}
          onDismissLogoutError={() => setLogoutError(null)}
          onSignIn={handleSignIn}
          onSignOut={handleSignOut}
          onToggleDisguise={() =>
            setSettings((prev) => ({ ...prev, disguise: !prev.disguise }))
          }
          onCoverChange={(cover) =>
            setSettings((prev) => ({ ...prev, cover }))
          }
          onUnlockComboChange={(combo) =>
            setSettings((prev) => ({ ...prev, combo }))
          }
          onToggleSound={() => setSoundEnabled((prev) => !prev)}
          onToggleNotifications={() => void handleToggleNotifications()}
          onToggleReadReceipts={() => {
            setReadReceiptsEnabled((prev) => {
              setSettings((s) => ({ ...s, readReceipts: !prev }));
              return !prev;
            });
          }}
          onToggleHideNames={() => {
            setHideNames((prev) => {
              setSettings((s) => ({ ...s, hideNames: !prev }));
              return !prev;
            });
          }}
          onSetConnectionState={handleSetConnectionState}
          onClose={() => setSettingsOpen(false)}
        />

        {menuProps && (
          <ContextMenu
            x={menuProps.x}
            y={menuProps.y}
            header={menuProps.header}
            quickReactions={menuProps.quickReactions}
            onQuickReact={menuProps.onQuickReact}
            items={menuProps.items}
            sheetMode
            onClose={() => setContextMenu(null)}
          />
        )}

        {sheetConfirm && (
          <div
            className="sheet-dialog-backdrop"
            role="dialog"
            aria-modal="true"
            aria-label="Confirm action"
            onMouseDown={(e) => {
              if (e.target === e.currentTarget) setSheetConfirm(null);
            }}
          >
            <div className="sheet-dialog">
              <div className="sheet-dialog-title">
                {sheetConfirm.action === 'unsend'
                  ? `Remove row R${sheetConfirm.rowNum} for everyone?`
                  : `Remove row R${sheetConfirm.rowNum} from this view?`}
              </div>
              <div className="sheet-dialog-body">
                {sheetConfirm.action === 'unsend'
                  ? 'This entry will be cleared for all participants.'
                  : 'This entry will be hidden from your sheet only.'}
              </div>
              <div className="sheet-dialog-actions">
                <button
                  type="button"
                  aria-label="Cancel removal"
                  className="sheet-btn focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
                  onClick={() => setSheetConfirm(null)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  aria-label="Confirm removal"
                  className="sheet-btn danger focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
                  onClick={() => {
                    const target = sheetConfirm;
                    setSheetConfirm(null);
                    try {
                      if (target.action === 'unsend') {
                        backend.unsendMessage(target.chatId, target.messageId);
                      } else {
                        backend.deleteMessage(target.chatId, target.messageId);
                      }
                      flashSheetNotice(`Removed R${target.rowNum}`);
                    } catch {
                      flashSheetNotice("Couldn't save changes");
                    }
                  }}
                >
                  Remove
                </button>
              </div>
            </div>
          </div>
        )}

        {signInPromptOpen && (
          <div
            className="sheet-dialog-backdrop"
            role="dialog"
            aria-modal="true"
            aria-label="Sign in"
            onMouseDown={(e) => {
              if (e.target === e.currentTarget) setSignInPromptOpen(false);
            }}
          >
            <div className="sheet-dialog">
              <div className="sheet-dialog-title">Sign in required</div>
              <div className="sheet-dialog-body">
                Open the sign-in window in your browser to sync this workbook.
                Once finished, sheets load automatically.
              </div>
              <div className="sheet-dialog-actions">
                <button
                  type="button"
                  aria-label="Cancel sign in"
                  className="sheet-btn focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
                  onClick={() => setSignInPromptOpen(false)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  aria-label="Sign in"
                  className="sheet-btn primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41]"
                  onClick={handleSignIn}
                >
                  Sign in
                </button>
              </div>
            </div>
          </div>
        )}
      </>
    );
  }

  return (
    <div className="relative h-screen w-full overflow-hidden">
      <NormalView
        selfId={snapshot.selfId}
        chats={snapshot.chats}
        messages={activeMessages}
        activeChatId={activeChat?.id ?? ''}
        connectionState={snapshot.connectionState}
        hasMoreChats={snapshot.hasMoreChats}
        loadingMoreChats={loadingMoreChats}
        loadingOlder={loadingOlder}
        theme={theme}
        getChatLabel={getChatLabel}
        getPersonLabel={getPersonLabel}
        onSelectChat={handleSelectChat}
        onLoadMoreChats={() => void handleLoadMoreChats(false)}
        onLoadOlder={() => {
          if (activeChat) void handleLoadOlderForChat(activeChat.id, false);
        }}
        onSend={(text, replyToId) => {
          handleComposerSubmit(text, replyToId);
        }}
        onEdit={(messageId, text) => {
          if (!activeChat) return;
          try {
            backend.editMessage(activeChat.id, messageId, text);
            setCommandOutput(null);
          } catch (err) {
            showError(err instanceof Error ? err.message : 'Cannot edit message.');
          }
        }}
        onRetry={(messageId) => {
          if (!activeChat) return;
          setCommandOutput(null);
          void backend.retryMessage(activeChat.id, messageId).catch((err) => {
            showError(err instanceof Error ? err.message : 'Retry failed.');
          });
        }}
        onReact={(messageId, emoji) => {
          if (!activeChat) return;
          try {
            backend.addReaction(activeChat.id, messageId, emoji);
            setCommandOutput(null);
          } catch (err) {
            showError(err instanceof Error ? err.message : 'Cannot react.');
          }
        }}
        onUnreact={(messageId) => {
          if (!activeChat) return;
          try {
            const removed = backend.removeReaction(activeChat.id, messageId);
            const n = getIndexFromNewest(activeMessages, messageId);
            showInfo(
              removed
                ? `Removed your reaction from message #${n}.`
                : `No reaction from you on message #${n}.`,
            );
          } catch (err) {
            showError(err instanceof Error ? err.message : 'Cannot unreact.');
          }
        }}
        onUnsend={(messageId) => {
          if (!activeChat) return;
          const target = activeMessages.find((m) => m.id === messageId);
          if (!target) return;
          const n = getIndexFromNewest(activeMessages, messageId);
          requestConfirmedAction('unsend', activeChat, target, n);
        }}
        onDeleteForMe={(messageId) => {
          if (!activeChat) return;
          const target = activeMessages.find((m) => m.id === messageId);
          if (!target) return;
          const n = getIndexFromNewest(activeMessages, messageId);
          requestConfirmedAction('delete', activeChat, target, n);
        }}
        onTogglePin={(chatId) => {
          const chat = snapshot.chats.find((c) => c.id === chatId);
          if (!chat) return;
          const label = getChatLabel(chat);
          if (chat.pinned) {
            backend.unpinChat(chatId);
            showInfo(`Unpinned ${label}.`);
          } else {
            backend.pinChat(chatId);
            showInfo(`Pinned ${label}.`);
          }
        }}
        onMute={(chatId, durationMs) => {
          const chat = snapshot.chats.find((c) => c.id === chatId);
          if (!chat) return;
          backend.muteChat(chatId, durationMs);
          showInfo(`Muted ${getChatLabel(chat)}.`);
        }}
        onUnmute={(chatId) => {
          const chat = snapshot.chats.find((c) => c.id === chatId);
          if (!chat) return;
          backend.unmuteChat(chatId);
          showInfo(`Unmuted ${getChatLabel(chat)}.`);
        }}
        onReconnect={() => {
          void backend.reconnect();
        }}
        onOpenSettings={() => setSettingsOpen(true)}
        onToggleTheme={() =>
          setTheme((prev) => (prev === 'dark' ? 'light' : 'dark'))
        }
        statusNote={connectedStatusNote}
        signingOut={signingOut}
        settingUpEncryption={settingUpEncryption}
        onSetupEncryption={handleSetupEncryption}
        onTyping={(chatId, typing) => {
          backend.setTyping(chatId, typing);
        }}
      />

      {((findResults && activeChat && findResults.chatId === activeChat.id) ||
        commandOutput ||
        (logoutError && !settingsOpen)) && (
        <div
          className="fixed bottom-16 right-4 z-30 w-full max-w-lg flex flex-col gap-2 pointer-events-none px-2"
          aria-live="polite"
        >
          {findResults && activeChat && findResults.chatId === activeChat.id && (
            <div className="pointer-events-auto border border-zinc-300 dark:border-zinc-700 bg-zinc-50 dark:bg-[#16181b] text-zinc-800 dark:text-zinc-200 shadow-lg rounded-md px-3 py-2 text-xs max-h-44 flex flex-col">
              <div className="flex items-center justify-between gap-3 pb-1.5 text-zinc-600 dark:text-zinc-400">
                <span className="truncate">
                  /find &quot;{findResults.query}&quot; —{' '}
                  <span className="tabular-nums">
                    {findResults.matches.length}
                  </span>{' '}
                  match{findResults.matches.length === 1 ? '' : 'es'}
                </span>
                <button
                  type="button"
                  aria-label="Close find results"
                  onClick={() => setFindResults(null)}
                  className="shrink-0 px-1 rounded-sm hover:text-zinc-950 dark:hover:text-zinc-100 whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500"
                >
                  Close
                </button>
              </div>
              {findResults.matches.length > 0 && (
                <div className="overflow-y-auto space-y-0.5">
                  {findResults.matches.map((m) => (
                    <div
                      key={m.messageId}
                      className="w-full text-left px-1.5 py-1 flex items-baseline gap-2.5 truncate"
                    >
                      <span className="shrink-0 text-sky-700 dark:text-sky-400 tabular-nums">
                        #{m.indexFromNewest}
                      </span>
                      <span className="shrink-0 text-zinc-500 tabular-nums">
                        {formatShortTime(m.timestamp)}
                      </span>
                      <span className="shrink-0 font-semibold text-zinc-700 dark:text-zinc-300">
                        {getPersonLabel(m.senderId)}
                      </span>
                      <span className="truncate text-zinc-700 dark:text-zinc-300">
                        {m.snippet}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {commandOutput && (
            <div
              role="status"
              className={`pointer-events-auto border shadow-lg rounded-md px-3 py-2 text-xs max-h-52 overflow-y-auto flex items-start justify-between gap-4 ${
                commandOutput.kind === 'error'
                  ? 'border-red-300 dark:border-red-800 bg-red-50 text-red-800 dark:bg-[#2a1518] dark:text-red-300'
                  : 'border-zinc-300 dark:border-zinc-700 bg-zinc-50 text-zinc-800 dark:bg-[#16181b] dark:text-zinc-200'
              }`}
            >
              <div className="min-w-0 flex-1 whitespace-pre-wrap break-words space-y-0.5">
                {commandOutput.lines.map((line, i) => (
                  <div key={i}>{line}</div>
                ))}
              </div>
              <button
                type="button"
                aria-label="Close command output"
                onClick={() => setCommandOutput(null)}
                className="shrink-0 px-1 rounded-sm text-zinc-500 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500"
              >
                Close
              </button>
            </div>
          )}
          {logoutError && !settingsOpen && (
            <div
              role="alert"
              className="pointer-events-auto border border-red-300 dark:border-red-800 bg-red-50 text-red-800 dark:bg-[#2a1518] dark:text-red-300 shadow-lg rounded-md px-3 py-2 text-xs flex items-start justify-between gap-3"
            >
              <div className="min-w-0 flex-1 break-words">{logoutError}</div>
              <div className="shrink-0 flex items-center gap-2">
                <button
                  type="button"
                  disabled={signingOut}
                  onClick={handleSignOut}
                  className="px-2 py-0.5 rounded-sm border border-red-400 dark:border-red-700 hover:bg-red-100 dark:hover:bg-red-900/40 whitespace-nowrap disabled:opacity-50"
                >
                  Try again
                </button>
                <button
                  type="button"
                  onClick={() => setLogoutError(null)}
                  className="px-1 rounded-sm text-zinc-600 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100 whitespace-nowrap"
                >
                  Dismiss
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      <ChatPickerModal
        open={pickerOpen}
        chats={snapshot.chats}
        activeChatId={activeChat?.id ?? ''}
        getChatLabel={getChatLabel}
        onSelect={handleSelectChat}
        onClose={() => setPickerOpen(false)}
      />

      <AttachmentModal
        attachment={openAttachment}
        onSave={handleSaveAttachment}
        onClose={() => setOpenAttachment(null)}
      />

      <SettingsModal
        open={settingsOpen}
        soundEnabled={soundEnabled}
        notificationsEnabled={notificationsEnabled}
        notificationPermission={notificationPermission}
        readReceiptsEnabled={readReceiptsEnabled}
        hideNames={hideNames}
        connectionState={snapshot.connectionState}
        showDevTools={backend.capabilities.devTools}
        canAuth={backend.capabilities.auth}
        hasKey={backend.hasKey()}
        disguiseEnabled={settings.disguise}
        cover={settings.cover}
        unlockCombo={settings.combo}
        lastErrors={snapshot.lastErrors}
        statusNote={connectedStatusNote}
        onSetupEncryption={handleSetupEncryption}
        settingUpEncryption={settingUpEncryption}
        setupEncryptionError={setupError}
        setupEncryptionDone={setupDone}
        signingOut={signingOut}
        logoutError={logoutError}
        onDismissLogoutError={() => setLogoutError(null)}
        onSignIn={handleSignIn}
        onSignOut={handleSignOut}
        onToggleDisguise={() =>
          setSettings((prev) => ({ ...prev, disguise: !prev.disguise }))
        }
        onCoverChange={(cover) =>
          setSettings((prev) => ({ ...prev, cover }))
        }
        onUnlockComboChange={(combo) =>
          setSettings((prev) => ({ ...prev, combo }))
        }
        onToggleSound={() => setSoundEnabled((prev) => !prev)}
        onToggleNotifications={() => void handleToggleNotifications()}
        onToggleReadReceipts={() => {
          setReadReceiptsEnabled((prev) => {
            setSettings((s) => ({ ...s, readReceipts: !prev }));
            return !prev;
          });
        }}
        onToggleHideNames={() => {
          setHideNames((prev) => {
            setSettings((s) => ({ ...s, hideNames: !prev }));
            return !prev;
          });
        }}
        onSetConnectionState={handleSetConnectionState}
        onLock={() => lockApp('Locked manually.')}
        onClose={() => setSettingsOpen(false)}
      />
    </div>
  );
}

export default App;
