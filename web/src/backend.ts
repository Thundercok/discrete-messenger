import type {
  Backend,
  BackendCapabilities,
  BackendListener,
  BackendSnapshot,
  Chat,
  ConnectionState,
  IncomingMessageListener,
  Message,
  Person,
  Reaction,
} from './backendTypes';
import { RealBackend } from './realBackend';
import { E2EE_UNCONFIRMED_REASON } from './wire';

export type {
  Attachment,
  Backend,
  BackendCapabilities,
  BackendErrorEntry,
  BackendListener,
  BackendSnapshot,
  Chat,
  ConnectionState,
  IncomingMessageListener,
  Message,
  MessageStatus,
  Person,
  Reaction,
  SharedLink,
  Sticker,
} from './backendTypes';

const SIMULATED_INCOMING: Array<{
  chatId: string;
  senderId: string;
  text: string;
}> = [
  {
    chatId: 'c_lan',
    senderId: 'p_lan',
    text: 'CI finished green — merging the WAL checkpoint PR now.',
  },
  {
    chatId: 'c_oncall',
    senderId: 'p_minh',
    text: 'Canary memory stabilized at 610 MB after reverting MAX_BATCH.',
  },
  {
    chatId: 'c_lan2',
    senderId: 'p_lan2',
    text: 'Added a quick fuzz test for malformed UTF-8 sequences too.',
  },
  {
    chatId: 'c_unnamed_1',
    senderId: 'p_thao',
    text: 'Grabbed a table inside near the fan.',
  },
];

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

function createSeedData(): {
  selfId: string;
  people: Record<string, Person>;
  initialChats: Chat[];
  extraChatsQueue: Chat[];
  messagesByChat: Record<string, Message[]>;
  olderPagesByChat: Record<string, Message[][]>;
} {
  const now = Date.now();
  const selfId = 'me';

  const people: Record<string, Person> = {
    me: { id: 'me', name: 'you', isSelf: true },
    p_lan: { id: 'p_lan', name: 'Lan' },
    p_lan2: { id: 'p_lan2', name: 'Lân' },
    p_minh: { id: 'p_minh', name: 'Minh' },
    p_thao: { id: 'p_thao', name: 'Thảo' },
    p_duc: { id: 'p_duc', name: 'Đức' },
    p_huong: { id: 'p_huong', name: 'Hương' },
    p_kenji: { id: 'p_kenji', name: 'Kenji' },
    p_nora: { id: 'p_nora', name: 'Nora' },
  };

  const initialChats: Chat[] = [
    {
      id: 'c_lan',
      kind: 'dm',
      name: 'Lan',
      memberIds: ['me', 'p_lan'],
      unreadCount: 0,
      pinned: true,
      mutedUntil: null,
      e2ee: false,
      typingUserIds: ['p_lan'],
      hasOlderMessages: true,
      lastActivityAt: now - 3 * MINUTE,
    },
    {
      id: 'c_oncall',
      kind: 'group',
      name: 'backend-oncall',
      memberIds: ['me', 'p_lan', 'p_lan2', 'p_minh', 'p_duc'],
      unreadCount: 3,
      pinned: true,
      mutedUntil: null,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: true,
      lastActivityAt: now - 7 * MINUTE,
    },
    {
      id: 'c_unnamed_1',
      kind: 'group',
      name: null,
      memberIds: ['me', 'p_thao', 'p_minh', 'p_huong'],
      unreadCount: 1,
      pinned: false,
      mutedUntil: null,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: true,
      lastActivityAt: now - 19 * MINUTE,
    },
    {
      id: 'c_lan2',
      kind: 'dm',
      name: 'Lân',
      memberIds: ['me', 'p_lan2'],
      unreadCount: 2,
      pinned: false,
      mutedUntil: null,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: true,
      lastActivityAt: now - 34 * MINUTE,
    },
    {
      id: 'c_release',
      kind: 'group',
      name: 'release-notes',
      memberIds: ['me', 'p_kenji', 'p_nora', 'p_duc'],
      unreadCount: 5,
      pinned: false,
      mutedUntil: Number.MAX_SAFE_INTEGER,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: false,
      lastActivityAt: now - 52 * MINUTE,
    },
    {
      id: 'c_duc_e2ee',
      kind: 'dm',
      name: 'Đức',
      memberIds: ['me', 'p_duc'],
      unreadCount: 0,
      pinned: false,
      mutedUntil: null,
      e2ee: true,
      e2eeReadOnly: true,
      e2eeReason: E2EE_UNCONFIRMED_REASON,
      typingUserIds: [],
      hasOlderMessages: false,
      lastActivityAt: now - 2 * HOUR,
    },
  ];

  const extraChatsQueue: Chat[] = [
    {
      id: 'c_huong',
      kind: 'dm',
      name: 'Hương',
      memberIds: ['me', 'p_huong'],
      unreadCount: 0,
      pinned: false,
      mutedUntil: null,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: false,
      lastActivityAt: now - 4 * HOUR,
    },
    {
      id: 'c_unnamed_2',
      kind: 'group',
      name: null,
      memberIds: ['me', 'p_lan', 'p_kenji'],
      unreadCount: 0,
      pinned: false,
      mutedUntil: null,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: false,
      lastActivityAt: now - 6 * HOUR,
    },
    {
      id: 'c_nora',
      kind: 'dm',
      name: 'Nora',
      memberIds: ['me', 'p_nora'],
      unreadCount: 1,
      pinned: false,
      mutedUntil: Number.MAX_SAFE_INTEGER,
      e2ee: false,
      typingUserIds: [],
      hasOlderMessages: false,
      lastActivityAt: now - 9 * HOUR,
    },
  ];

  const messagesByChat: Record<string, Message[]> = {
    c_lan: [
      {
        id: 'm_lan_1',
        chatId: 'c_lan',
        senderId: 'p_lan',
        timestamp: now - 42 * MINUTE,
        text: 'Did the WAL checkpoint stall again on staging?',
        status: 'sent',
        reactions: [],
        seenBy: ['me'],
      },
      {
        id: 'm_lan_2',
        chatId: 'c_lan',
        senderId: 'me',
        timestamp: now - 39 * MINUTE,
        text: 'Yeah, only when a long-running read transaction holds the snapshot.\nSwitched the report worker to read uncommitted snapshots and p99 dropped from 410ms to 18ms.',
        status: 'sent',
        editedAt: now - 37 * MINUTE,
        replyToId: 'm_lan_1',
        replyToSnapshot: {
          senderId: 'p_lan',
          text: 'Did the WAL checkpoint stall again on staging?',
        },
        reactions: [{ emoji: '👍', userIds: ['p_lan'] }],
        seenBy: ['p_lan'],
      },
      {
        id: 'm_lan_3',
        chatId: 'c_lan',
        senderId: 'p_lan',
        timestamp: now - 28 * MINUTE,
        text: 'Attaching the migration diff before I cut the PR.',
        status: 'sent',
        attachment: {
          id: 'att_1',
          name: 'migration_042.sql',
          mimeType: 'text/sql',
          sizeBytes: 14_540,
          contentText:
            '-- migration_042.sql\nCREATE INDEX CONCURRENTLY idx_events_created_at ON events (created_at DESC);\n',
        },
        reactions: [{ emoji: '👀', userIds: ['me'] }],
        seenBy: ['me'],
      },
      {
        id: 'm_lan_4',
        chatId: 'c_lan',
        senderId: 'p_lan',
        timestamp: now - 16 * MINUTE,
        text: 'Reference note on busy_timeout + WAL autocheckpoint:',
        status: 'sent',
        sharedLink: {
          url: 'https://sqlite.org/wal.html',
          title: 'Write-Ahead Logging',
          domain: 'sqlite.org',
        },
        reactions: [],
        seenBy: ['me'],
      },
      {
        id: 'm_lan_5',
        chatId: 'c_lan',
        senderId: 'p_lan',
        timestamp: now - 11 * MINUTE,
        text: '',
        status: 'sent',
        sticker: {
          id: 'stk_ship',
          label: 'ship-it',
          glyph: '(づ｡◕‿‿◕｡)づ [ship]',
        },
        reactions: [{ emoji: '🚀', userIds: ['me', 'p_lan'] }],
        seenBy: ['me'],
      },
      {
        id: 'm_lan_6',
        chatId: 'c_lan',
        senderId: 'me',
        timestamp: now - 3 * MINUTE,
        text: 'Diff looks clean. Merge when CI turns green.',
        status: 'sent',
        reactions: [],
        seenBy: ['p_lan'],
      },
    ],

    c_oncall: [
      {
        id: 'm_oc_1',
        chatId: 'c_oncall',
        senderId: 'p_duc',
        timestamp: now - 58 * MINUTE,
        text: 'Alert cleared on eu-west-1 worker pool after draining node 04.',
        status: 'sent',
        reactions: [{ emoji: '✅', userIds: ['p_minh', 'p_lan'] }],
        seenBy: ['me', 'p_lan', 'p_minh'],
      },
      {
        id: 'm_oc_2',
        chatId: 'c_oncall',
        senderId: 'p_minh',
        timestamp: now - 44 * MINUTE,
        text: 'Also patched the sanitizer — raw payloads like <script>alert(1)</script> stay plain text now.',
        status: 'sent',
        editedAt: now - 41 * MINUTE,
        reactions: [{ emoji: '🙏', userIds: ['p_duc', 'me'] }],
        seenBy: ['me', 'p_lan', 'p_duc'],
      },
      {
        id: 'm_oc_3',
        chatId: 'c_oncall',
        senderId: 'p_lan2',
        timestamp: now - 25 * MINUTE,
        text: 'Captured the heap profile right before the OOM kill:',
        status: 'sent',
        attachment: {
          id: 'att_2',
          name: 'heap-node04-20261222.pprof',
          mimeType: 'application/octet-stream',
          sizeBytes: 248_910,
          contentText: 'pprof binary summary: goroutine=412 alloc_space=1.84GB',
        },
        reactions: [],
        seenBy: ['me', 'p_lan', 'p_minh', 'p_duc'],
      },
      {
        id: 'm_oc_4',
        chatId: 'c_oncall',
        senderId: 'me',
        timestamp: now - 15 * MINUTE,
        text: '@Lân can you check if the buffer pool cap was reverted in 4.18.2?',
        status: 'sent',
        replyToId: 'm_oc_3',
        replyToSnapshot: {
          senderId: 'p_lan2',
          text: 'Captured the heap profile right before the OOM kill:',
        },
        reactions: [],
        seenBy: ['p_lan', 'p_lan2', 'p_minh', 'p_duc'],
      },
      {
        id: 'm_oc_5',
        chatId: 'c_oncall',
        senderId: 'p_lan2',
        timestamp: now - 12 * MINUTE,
        text: 'Checking the tag diff right now.',
        status: 'sent',
        reactions: [],
        seenBy: ['p_lan', 'p_minh'],
      },
      {
        id: 'm_oc_6',
        chatId: 'c_oncall',
        senderId: 'p_lan',
        timestamp: now - 9 * MINUTE,
        text: 'Found it — commit 9f3c2a1 raised MAX_BATCH from 512 to 4096 without bumping the arena limit.',
        status: 'sent',
        sharedLink: {
          url: 'https://git.internal.example/core/commit/9f3c2a1',
          title: 'core: increase batch ingestion ceiling (9f3c2a1)',
          domain: 'git.internal.example',
        },
        reactions: [{ emoji: '🎯', userIds: ['p_minh', 'p_duc'] }],
        seenBy: ['p_minh', 'p_duc'],
      },
      {
        id: 'm_oc_7',
        chatId: 'c_oncall',
        senderId: 'p_duc',
        timestamp: now - 7 * MINUTE,
        text: 'Reverting to 512 and rolling canary now. Try @ + Tab here to ping anyone on rotation.',
        status: 'sent',
        reactions: [],
        seenBy: ['p_minh'],
      },
    ],

    c_unnamed_1: [
      {
        id: 'm_un1_1',
        chatId: 'c_unnamed_1',
        senderId: 'p_thao',
        timestamp: now - 75 * MINUTE,
        text: 'Lunch near Nguyen Hue around 12:15?',
        status: 'sent',
        reactions: [{ emoji: '🍜', userIds: ['p_minh', 'p_huong', 'me'] }],
        seenBy: ['me', 'p_minh', 'p_huong'],
      },
      {
        id: 'm_un1_2',
        chatId: 'c_unnamed_1',
        senderId: 'p_huong',
        timestamp: now - 54 * MINUTE,
        text: 'Count me in, finishing a quick rebase first.',
        status: 'sent',
        editedAt: now - 52 * MINUTE,
        reactions: [],
        seenBy: ['me', 'p_thao', 'p_minh'],
      },
      {
        id: 'm_un1_3',
        chatId: 'c_unnamed_1',
        senderId: 'p_minh',
        timestamp: now - 19 * MINUTE,
        text: 'Downstairs by the bike rack in 5.',
        status: 'sent',
        sticker: {
          id: 'stk_coffee',
          label: 'coffee-break',
          glyph: '[c(_)  coffee]',
        },
        reactions: [],
        seenBy: ['p_thao', 'p_huong'],
      },
    ],

    c_lan2: [
      {
        id: 'm_lan2_1',
        chatId: 'c_lan2',
        senderId: 'p_lan2',
        timestamp: now - 90 * MINUTE,
        text: 'Hey, benchmark numbers for the parser rewrite are ready.',
        status: 'sent',
        attachment: {
          id: 'att_3',
          name: 'bench-parser-v2.txt',
          mimeType: 'text/plain',
          sizeBytes: 3_210,
          contentText:
            'BenchmarkParseLog-8   142000   8120 ns/op   1024 B/op   4 allocs/op\n',
        },
        reactions: [{ emoji: '🔥', userIds: ['me'] }],
        seenBy: ['me'],
      },
      {
        id: 'm_lan2_2',
        chatId: 'c_lan2',
        senderId: 'me',
        timestamp: now - 61 * MINUTE,
        text: '4 allocs/op is huge. Did you end up using a fixed scratch buffer?',
        status: 'sent',
        reactions: [],
        seenBy: ['p_lan2'],
      },
      {
        id: 'm_lan2_3',
        chatId: 'c_lan2',
        senderId: 'p_lan2',
        timestamp: now - 38 * MINUTE,
        text: 'Yes, 4 KiB stack slice with heap fallback only for lines > 4 KiB.',
        status: 'sent',
        replyToId: 'm_lan2_2',
        replyToSnapshot: {
          senderId: 'me',
          text: '4 allocs/op is huge. Did you end up using a fixed scratch buffer?',
        },
        reactions: [],
        seenBy: [],
      },
      {
        id: 'm_lan2_4',
        chatId: 'c_lan2',
        senderId: 'p_lan2',
        timestamp: now - 34 * MINUTE,
        text: 'Pushed the branch if you want to pull it locally.',
        status: 'sent',
        sharedLink: {
          url: 'https://git.internal.example/parser/pull/184',
          title: 'PR #184: zero-copy line tokenizer',
          domain: 'git.internal.example',
        },
        reactions: [],
        seenBy: [],
      },
    ],

    c_release: [
      {
        id: 'm_rel_1',
        chatId: 'c_release',
        senderId: 'p_kenji',
        timestamp: now - 3 * HOUR,
        text: 'v2.14.0-rc1 tagged.\n- Fixed reconnect backoff jitter\n- Reduced idle memory by 18%\n- Dropped legacy v1 framing',
        status: 'sent',
        reactions: [{ emoji: '👍', userIds: ['p_nora', 'p_duc'] }],
        seenBy: ['me', 'p_nora', 'p_duc'],
      },
      {
        id: 'm_rel_2',
        chatId: 'c_release',
        senderId: 'p_nora',
        timestamp: now - 52 * MINUTE,
        text: 'Checksums uploaded for darwin-arm64 and linux-amd64.',
        status: 'sent',
        attachment: {
          id: 'att_4',
          name: 'SHA256SUMS.txt',
          mimeType: 'text/plain',
          sizeBytes: 642,
          contentText:
            '9b74c9897bac770ffc029102a200c5de  app-2.14.0-rc1-linux-amd64.tar.gz\n',
        },
        reactions: [],
        seenBy: ['p_kenji'],
      },
    ],

    c_duc_e2ee: [
      {
        id: 'm_e2ee_1',
        chatId: 'c_duc_e2ee',
        senderId: 'p_duc',
        timestamp: now - 3 * HOUR,
        text: 'Rotated the prod signing key fingerprint; verified out of band on phone.',
        status: 'sent',
        reactions: [],
        seenBy: ['me'],
      },
      {
        id: 'm_e2ee_2',
        chatId: 'c_duc_e2ee',
        senderId: 'me',
        timestamp: now - 2 * HOUR,
        text: 'Confirmed fingerprint ends in 4E9A. Keeping recovery shard offline.',
        status: 'sent',
        reactions: [{ emoji: '🔐', userIds: ['p_duc'] }],
        seenBy: ['p_duc'],
      },
    ],

    c_huong: [
      {
        id: 'm_huong_1',
        chatId: 'c_huong',
        senderId: 'p_huong',
        timestamp: now - 4 * HOUR,
        text: 'Updated the runbook notes for weekend deploys.',
        status: 'sent',
        reactions: [],
        seenBy: ['me'],
      },
    ],

    c_unnamed_2: [
      {
        id: 'm_un2_1',
        chatId: 'c_unnamed_2',
        senderId: 'p_kenji',
        timestamp: now - 6 * HOUR,
        text: 'Tokyo office Wi-Fi VLAN changed to 10.42.0.0/16.',
        status: 'sent',
        reactions: [],
        seenBy: ['me', 'p_lan'],
      },
    ],

    c_nora: [
      {
        id: 'm_nora_1',
        chatId: 'c_nora',
        senderId: 'p_nora',
        timestamp: now - 9 * HOUR,
        text: 'Can you review the Dockerfile multi-stage cache order tomorrow?',
        status: 'sent',
        reactions: [],
        seenBy: [],
      },
    ],
  };

  const olderPagesByChat: Record<string, Message[][]> = {
    c_lan: [
      [
        {
          id: 'm_lan_old_1',
          chatId: 'c_lan',
          senderId: 'p_lan',
          timestamp: now - 3 * HOUR,
          text: 'Earlier note: staging disk usage hit 78% after the backfill dry-run.',
          status: 'sent',
          reactions: [],
          seenBy: ['me'],
        },
        {
          id: 'm_lan_old_2',
          chatId: 'c_lan',
          senderId: 'me',
          timestamp: now - 2 * HOUR - 50 * MINUTE,
          text: 'Pruned old WAL archives; back down to 31%.',
          status: 'sent',
          reactions: [{ emoji: '👍', userIds: ['p_lan'] }],
          seenBy: ['p_lan'],
        },
      ],
      [
        {
          id: 'm_lan_older_1',
          chatId: 'c_lan',
          senderId: 'p_lan',
          timestamp: now - 26 * HOUR,
          text: 'Starting the SQLite read-replica experiments today.',
          status: 'sent',
          reactions: [],
          seenBy: ['me'],
        },
      ],
    ],
    c_oncall: [
      [
        {
          id: 'm_oc_old_1',
          chatId: 'c_oncall',
          senderId: 'p_minh',
          timestamp: now - 4 * HOUR,
          text: 'Handing off primary on-call shift to @Đức. Queue depth nominal.',
          status: 'sent',
          reactions: [],
          seenBy: ['me', 'p_lan', 'p_duc'],
        },
        {
          id: 'm_oc_old_2',
          chatId: 'c_oncall',
          senderId: 'p_duc',
          timestamp: now - 3 * HOUR - 55 * MINUTE,
          text: 'Ack, on primary now.',
          status: 'sent',
          reactions: [],
          seenBy: ['me', 'p_lan', 'p_minh'],
        },
      ],
    ],
    c_unnamed_1: [
      [
        {
          id: 'm_un1_old_1',
          chatId: 'c_unnamed_1',
          senderId: 'p_thao',
          timestamp: now - 24 * HOUR,
          text: 'Yesterday bun bo spot was packed, let us go 10 mins earlier today.',
          status: 'sent',
          reactions: [],
          seenBy: ['me', 'p_minh', 'p_huong'],
        },
      ],
    ],
    c_lan2: [
      [
        {
          id: 'm_lan2_old_1',
          chatId: 'c_lan2',
          senderId: 'p_lan2',
          timestamp: now - 5 * HOUR,
          text: 'Profiling the regex splitter — 60% of CPU is just UTF-8 rune decoding.',
          status: 'sent',
          reactions: [],
          seenBy: ['me'],
        },
      ],
    ],
  };

  return {
    selfId,
    people,
    initialChats,
    extraChatsQueue,
    messagesByChat,
    olderPagesByChat,
  };
}

class FakeBackend implements Backend {
  public readonly capabilities: BackendCapabilities = {
    attachments: true,
    stickers: true,
    rateLimit: true,
    devTools: true,
    auth: true,
  };
  public readonly hadKeyInUrl = false;

  private selfId: string;
  private people: Record<string, Person>;
  private chats: Chat[];
  private extraChatsQueue: Chat[];
  private messagesByChat: Record<string, Message[]>;
  private olderPagesByChat: Record<string, Message[][]>;
  private listeners = new Set<BackendListener>();
  private incomingListeners = new Set<IncomingMessageListener>();
  private recentSendTimestamps: number[] = [];
  private connectionState: ConnectionState = 'connected';
  private statusText: string | undefined = undefined;
  private linkNote: string | null = null;
  private seq = 1000;
  private typingTimer: ReturnType<typeof setInterval> | null = null;
  private incomingTimer: ReturnType<typeof setInterval> | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private setupTimer: ReturnType<typeof setTimeout> | null = null;
  private typingPhase = 0;
  private incomingIndex = 0;

  constructor() {
    const seed = createSeedData();
    this.selfId = seed.selfId;
    this.people = seed.people;
    this.chats = seed.initialChats;
    this.extraChatsQueue = seed.extraChatsQueue;
    this.messagesByChat = seed.messagesByChat;
    this.olderPagesByChat = seed.olderPagesByChat;

    // Gentle simulated typing pulse while connected
    this.typingTimer = setInterval(() => {
      if (this.connectionState !== 'connected') return;
      this.typingPhase = (this.typingPhase + 1) % 3;
      this.chats = this.chats.map((chat) => {
        if (chat.id === 'c_lan') {
          return {
            ...chat,
            typingUserIds: this.typingPhase !== 2 ? ['p_lan'] : [],
          };
        }
        if (chat.id === 'c_oncall') {
          return {
            ...chat,
            typingUserIds: this.typingPhase === 1 ? ['p_minh'] : [],
          };
        }
        return chat;
      });
      this.emit();
    }, 6000);

    // Occasional simulated incoming message while connected so sound/notifications/read-receipts/lock work end-to-end
    this.incomingTimer = setInterval(() => {
      if (this.connectionState !== 'connected') return;
      if (this.incomingIndex >= SIMULATED_INCOMING.length) return;
      const item = SIMULATED_INCOMING[this.incomingIndex++];
      const chat = this.chats.find((c) => c.id === item.chatId);
      if (!chat) return;

      const now = Date.now();
      const incomingMsg: Message = {
        id: `m_in_${++this.seq}`,
        chatId: item.chatId,
        senderId: item.senderId,
        timestamp: now,
        text: item.text,
        status: 'sent',
        reactions: [],
        seenBy: [],
      };

      const existing = this.messagesByChat[item.chatId] ?? [];
      this.messagesByChat[item.chatId] = [...existing, incomingMsg];

      let updatedChat: Chat = chat;
      this.chats = this.chats.map((c) => {
        if (c.id === item.chatId) {
          updatedChat = {
            ...c,
            unreadCount: c.unreadCount + 1,
            lastActivityAt: now,
            typingUserIds: c.typingUserIds.filter((uid) => uid !== item.senderId),
          };
          return updatedChat;
        }
        return c;
      });

      this.emit();
      for (const listener of this.incomingListeners) {
        listener(incomingMsg, updatedChat);
      }
    }, 24_000);
  }

  private emit(): void {
    const snap = this.getSnapshot();
    for (const listener of this.listeners) {
      listener(snap);
    }
  }

  public getSnapshot(): BackendSnapshot {
    const sortedChats = [...this.chats].sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      return b.lastActivityAt - a.lastActivityAt;
    });

    const messagesCopy: Record<string, Message[]> = {};
    for (const key of Object.keys(this.messagesByChat)) {
      messagesCopy[key] = [...this.messagesByChat[key]];
    }

    return {
      selfId: this.selfId,
      people: { ...this.people },
      chats: sortedChats,
      messagesByChat: messagesCopy,
      hasMoreChats: this.extraChatsQueue.length > 0,
      connectionState: this.connectionState,
      statusText: this.statusText,
      linkNote: this.linkNote,
    };
  }

  public subscribe(listener: BackendListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  public subscribeIncoming(listener: IncomingMessageListener): () => void {
    this.incomingListeners.add(listener);
    return () => {
      this.incomingListeners.delete(listener);
    };
  }

  public getChatDisplayName(chat: Chat): string {
    if (chat.name && chat.name.trim().length > 0) {
      return chat.name;
    }
    const others = chat.memberIds
      .filter((id) => id !== this.selfId)
      .map((id) => this.people[id]?.name ?? id);
    if (others.length > 0) {
      return others.join(', ');
    }
    return chat.memberIds.map((id) => this.people[id]?.name ?? id).join(', ');
  }

  public isChatMuted(chat: Chat, now = Date.now()): boolean {
    return chat.mutedUntil !== null && chat.mutedUntil > now;
  }

  public getRateLimitStatus(now = Date.now()): {
    last5s: number;
    limit5s: number;
    last60s: number;
    limit60s: number;
  } {
    this.recentSendTimestamps = this.recentSendTimestamps.filter(
      (ts) => now - ts < 60_000,
    );
    const last5s = this.recentSendTimestamps.filter(
      (ts) => now - ts < 5_000,
    ).length;
    return {
      last5s,
      limit5s: 5,
      last60s: this.recentSendTimestamps.length,
      limit60s: 30,
    };
  }

  public markChatRead(chatId: string, sendReadReceipt = true): void {
    let changed = false;
    this.chats = this.chats.map((chat) => {
      if (chat.id === chatId && chat.unreadCount > 0) {
        changed = true;
        return { ...chat, unreadCount: 0 };
      }
      return chat;
    });

    if (sendReadReceipt && this.connectionState === 'connected') {
      const list = this.messagesByChat[chatId] ?? [];
      let receiptsUpdated = false;
      const nextList = list.map((m) => {
        if (
          m.senderId !== this.selfId &&
          !m.unsent &&
          !m.seenBy.includes(this.selfId)
        ) {
          receiptsUpdated = true;
          return { ...m, seenBy: [...m.seenBy, this.selfId] };
        }
        return m;
      });
      if (receiptsUpdated) {
        this.messagesByChat[chatId] = nextList;
        changed = true;
      }
    }

    if (changed) {
      this.emit();
    }
  }

  private evaluateSendError(now: number): string | null {
    if (this.connectionState === 'signed_out') return 'signed out';
    if (this.connectionState !== 'connected') return 'not connected';

    const rate = this.getRateLimitStatus(now);
    if (rate.last5s >= rate.limit5s || rate.last60s >= rate.limit60s) {
      return 'sending too fast';
    }
    return null;
  }

  private schedulePeerSeen(chat: Chat, msgId: string): void {
    const peerIds = chat.memberIds.filter((id) => id !== this.selfId);
    if (peerIds.length === 0) return;
    const readers = peerIds.slice(0, chat.kind === 'group' ? 2 : 1);
    setTimeout(() => {
      if (this.connectionState !== 'connected') return;
      const currentList = this.messagesByChat[chat.id] ?? [];
      this.messagesByChat[chat.id] = currentList.map((m) =>
        m.id === msgId && m.status === 'sent' && !m.unsent
          ? { ...m, seenBy: readers }
          : m,
      );
      this.emit();
    }, 900);
  }

  public sendMessage(
    chatId: string,
    rawText: string,
    replyToId?: string,
  ): Promise<Message> {
    const chat = this.chats.find((c) => c.id === chatId);
    if (!chat) {
      return Promise.reject(new Error('Chat not found'));
    }
    if (chat.e2eeReadOnly) {
      return Promise.reject(
        new Error(chat.e2eeReason ?? 'This chat is read-only.'),
      );
    }

    const now = Date.now();
    const existing = this.messagesByChat[chatId] ?? [];
    let replyToSnapshot: Message['replyToSnapshot'];
    let resolvedReplyToId: string | undefined;

    if (replyToId) {
      const target = existing.find((m) => m.id === replyToId && !m.unsent);
      if (target) {
        resolvedReplyToId = target.id;
        const preview =
          target.text.trim().length > 0
            ? target.text
            : target.attachment
              ? `[attachment] ${target.attachment.name}`
              : target.sticker
                ? `[sticker] ${target.sticker.label}`
                : target.sharedLink
                  ? target.sharedLink.url
                  : '';
        replyToSnapshot = {
          senderId: target.senderId,
          text: preview,
        };
      }
    }

    const sendError = this.evaluateSendError(now);
    if (!sendError) {
      this.recentSendTimestamps.push(now);
    }

    const msgId = `m_local_${++this.seq}`;
    const newMessage: Message = {
      id: msgId,
      chatId,
      senderId: this.selfId,
      timestamp: now,
      text: rawText,
      status: 'sending',
      replyToId: resolvedReplyToId,
      replyToSnapshot,
      reactions: [],
      seenBy: [],
    };

    this.messagesByChat[chatId] = [...existing, newMessage];
    this.chats = this.chats.map((c) =>
      c.id === chatId ? { ...c, lastActivityAt: now } : c,
    );
    this.emit();

    return new Promise((resolve) => {
      const delayMs = sendError ? 160 : 280;
      setTimeout(() => {
        const list = this.messagesByChat[chatId] ?? [];
        const updated: Message = sendError
          ? {
              ...newMessage,
              status: 'failed',
              error: sendError,
            }
          : {
              ...newMessage,
              status: 'sent',
            };

        this.messagesByChat[chatId] = list.map((m) =>
          m.id === msgId ? updated : m,
        );
        this.emit();
        resolve(updated);

        if (!sendError) {
          this.schedulePeerSeen(chat, msgId);
        }
      }, delayMs);
    });
  }

  public retryMessage(chatId: string, messageId: string): Promise<Message> {
    const chat = this.chats.find((c) => c.id === chatId);
    if (!chat) {
      return Promise.reject(new Error('Chat not found'));
    }
    if (chat.e2eeReadOnly) {
      return Promise.reject(
        new Error(chat.e2eeReason ?? 'This chat is read-only.'),
      );
    }

    const list = this.messagesByChat[chatId] ?? [];
    const target = list.find((m) => m.id === messageId);
    if (!target) {
      return Promise.reject(new Error('Message not found'));
    }
    if (target.senderId !== this.selfId || target.status !== 'failed') {
      return Promise.reject(new Error('Message is not in a failed state'));
    }

    const now = Date.now();
    const sendError = this.evaluateSendError(now);
    if (!sendError) {
      this.recentSendTimestamps.push(now);
    }

    this.messagesByChat[chatId] = list.map((m) =>
      m.id === messageId
        ? { ...m, status: 'sending', error: undefined, timestamp: now }
        : m,
    );
    this.emit();

    return new Promise((resolve) => {
      const delayMs = sendError ? 160 : 280;
      setTimeout(() => {
        const currentList = this.messagesByChat[chatId] ?? [];
        const current = currentList.find((m) => m.id === messageId);
        if (!current) {
          resolve(target);
          return;
        }
        const updated: Message = sendError
          ? { ...current, status: 'failed', error: sendError }
          : { ...current, status: 'sent', error: undefined };

        this.messagesByChat[chatId] = currentList.map((m) =>
          m.id === messageId ? updated : m,
        );
        this.emit();
        resolve(updated);

        if (!sendError) {
          this.schedulePeerSeen(chat, messageId);
        }
      }, delayMs);
    });
  }

  public addReaction(chatId: string, messageId: string, emoji: string): void {
    const chat = this.chats.find((c) => c.id === chatId);
    if (!chat) throw new Error('Chat not found');
    if (chat.e2eeReadOnly) {
      throw new Error(chat.e2eeReason ?? 'This chat is read-only.');
    }

    const list = this.messagesByChat[chatId] ?? [];
    const target = list.find((m) => m.id === messageId);
    if (!target || target.unsent) {
      throw new Error('Cannot react to this message.');
    }

    const existingReaction = target.reactions.find((r) => r.emoji === emoji);
    let nextReactions: Reaction[];
    if (existingReaction) {
      if (existingReaction.userIds.includes(this.selfId)) {
        return;
      }
      nextReactions = target.reactions.map((r) =>
        r.emoji === emoji
          ? { ...r, userIds: [...r.userIds, this.selfId] }
          : r,
      );
    } else {
      nextReactions = [
        ...target.reactions,
        { emoji, userIds: [this.selfId] },
      ];
    }

    this.messagesByChat[chatId] = list.map((m) =>
      m.id === messageId ? { ...m, reactions: nextReactions } : m,
    );
    this.emit();
  }

  public removeReaction(chatId: string, messageId: string): boolean {
    const chat = this.chats.find((c) => c.id === chatId);
    if (!chat) throw new Error('Chat not found');
    if (chat.e2eeReadOnly) {
      throw new Error(chat.e2eeReason ?? 'This chat is read-only.');
    }

    const list = this.messagesByChat[chatId] ?? [];
    const target = list.find((m) => m.id === messageId);
    if (!target || target.unsent) {
      throw new Error('Cannot unreact on this message.');
    }

    const hadReaction = target.reactions.some((r) =>
      r.userIds.includes(this.selfId),
    );
    if (!hadReaction) return false;

    const nextReactions = target.reactions
      .map((r) => ({
        ...r,
        userIds: r.userIds.filter((uid) => uid !== this.selfId),
      }))
      .filter((r) => r.userIds.length > 0);

    this.messagesByChat[chatId] = list.map((m) =>
      m.id === messageId ? { ...m, reactions: nextReactions } : m,
    );
    this.emit();
    return true;
  }

  public editMessage(chatId: string, messageId: string, newText: string): void {
    const chat = this.chats.find((c) => c.id === chatId);
    if (!chat) throw new Error('Chat not found');
    if (chat.e2eeReadOnly) {
      throw new Error(chat.e2eeReason ?? 'This chat is read-only.');
    }

    const list = this.messagesByChat[chatId] ?? [];
    const target = list.find((m) => m.id === messageId);
    if (!target) throw new Error('Message not found.');
    if (target.senderId !== this.selfId) {
      throw new Error('You can only edit your own messages.');
    }
    if (target.unsent || target.status !== 'sent') {
      throw new Error('Only sent messages can be edited.');
    }

    const now = Date.now();
    this.messagesByChat[chatId] = list.map((m) =>
      m.id === messageId ? { ...m, text: newText, editedAt: now } : m,
    );
    this.emit();
  }

  public unsendMessage(chatId: string, messageId: string): void {
    const chat = this.chats.find((c) => c.id === chatId);
    if (!chat) throw new Error('Chat not found');
    if (chat.e2eeReadOnly) {
      throw new Error(chat.e2eeReason ?? 'This chat is read-only.');
    }

    const list = this.messagesByChat[chatId] ?? [];
    const target = list.find((m) => m.id === messageId);
    if (!target) throw new Error('Message not found.');
    if (target.senderId !== this.selfId) {
      throw new Error('You can only unsend your own messages.');
    }
    if (target.unsent) {
      throw new Error('Message is already unsent.');
    }
    if (target.status !== 'sent') {
      throw new Error('Only sent messages can be unsent.');
    }

    this.messagesByChat[chatId] = list.map((m) =>
      m.id === messageId
        ? {
            ...m,
            text: '',
            unsent: true,
            editedAt: undefined,
            attachment: undefined,
            sticker: undefined,
            sharedLink: undefined,
            reactions: [],
          }
        : m,
    );
    this.emit();
  }

  public deleteMessage(chatId: string, messageId: string): void {
    const list = this.messagesByChat[chatId] ?? [];
    const exists = list.some((m) => m.id === messageId);
    if (!exists) throw new Error('Message not found.');
    this.messagesByChat[chatId] = list.filter((m) => m.id !== messageId);
    this.emit();
  }

  public pinChat(chatId: string): boolean {
    let changed = false;
    this.chats = this.chats.map((c) => {
      if (c.id === chatId && !c.pinned) {
        changed = true;
        return { ...c, pinned: true };
      }
      return c;
    });
    if (changed) this.emit();
    return changed;
  }

  public unpinChat(chatId: string): boolean {
    let changed = false;
    this.chats = this.chats.map((c) => {
      if (c.id === chatId && c.pinned) {
        changed = true;
        return { ...c, pinned: false };
      }
      return c;
    });
    if (changed) this.emit();
    return changed;
  }

  public muteChat(chatId: string, durationMs: number | null): void {
    const mutedUntil =
      durationMs === null ? Number.MAX_SAFE_INTEGER : Date.now() + durationMs;
    this.chats = this.chats.map((c) =>
      c.id === chatId ? { ...c, mutedUntil } : c,
    );
    this.emit();
  }

  public unmuteChat(chatId: string): boolean {
    let changed = false;
    this.chats = this.chats.map((c) => {
      if (c.id === chatId && this.isChatMuted(c)) {
        changed = true;
        return { ...c, mutedUntil: null };
      }
      return c;
    });
    if (changed) this.emit();
    return changed;
  }

  public setConnectionState(next: ConnectionState): void {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.connectionState = next;
    if (next !== 'connected') {
      this.chats = this.chats.map((c) =>
        c.typingUserIds.length > 0 ? { ...c, typingUserIds: [] } : c,
      );
    }
    this.emit();
  }

  public reconnect(): Promise<ConnectionState> {
    if (this.connectionState === 'signed_out') {
      return Promise.resolve('signed_out');
    }
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.connectionState = 'reconnecting';
    this.emit();

    return new Promise((resolve) => {
      this.reconnectTimer = setTimeout(() => {
        this.connectionState = 'connected';
        this.reconnectTimer = null;
        this.emit();
        resolve(this.connectionState);
      }, 450);
    });
  }

  public loadOlderMessages(chatId: string): Promise<number> {
    const pages = this.olderPagesByChat[chatId];
    if (!pages || pages.length === 0) {
      return Promise.resolve(0);
    }

    return new Promise((resolve) => {
      setTimeout(() => {
        const nextPage = pages.shift();
        if (!nextPage || nextPage.length === 0) {
          resolve(0);
          return;
        }
        const current = this.messagesByChat[chatId] ?? [];
        this.messagesByChat[chatId] = [...nextPage, ...current];
        const stillHasOlder = pages.length > 0;
        this.chats = this.chats.map((c) =>
          c.id === chatId ? { ...c, hasOlderMessages: stillHasOlder } : c,
        );
        this.emit();
        resolve(nextPage.length);
      }, 200);
    });
  }

  public loadMoreChats(): Promise<number> {
    if (this.extraChatsQueue.length === 0) {
      return Promise.resolve(0);
    }

    return new Promise((resolve) => {
      setTimeout(() => {
        const batch = this.extraChatsQueue.splice(0, 2);
        this.chats = [...this.chats, ...batch];
        this.emit();
        resolve(batch.length);
      }, 200);
    });
  }

  public openChat(_chatId: string): void {
    // FakeBackend keeps all chats loaded locally.
  }

  public hasKey(): boolean {
    return true;
  }

  public login(): boolean {
    this.connectionState = 'reconnecting';
    this.emit();
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
    this.reconnectTimer = setTimeout(() => {
      this.connectionState = 'connected';
      this.reconnectTimer = null;
      this.emit();
    }, 450);
    return true;
  }

  public logout(): boolean {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.connectionState = 'signed_out';
    this.emit();
    return true;
  }

  public setupEncryption(): boolean {
    if (this.setupTimer) clearTimeout(this.setupTimer);
    this.connectionState = 'reconnecting';
    this.statusText = 'Setting up encrypted chats';
    this.linkNote = null;
    this.emit();
    this.setupTimer = setTimeout(() => {
      this.connectionState = 'connected';
      this.statusText = undefined;
      this.linkNote = null;
      this.chats = this.chats.map((c) =>
        c.e2ee ? { ...c, e2eeReadOnly: false, e2eeReason: undefined } : c,
      );
      this.setupTimer = null;
      this.emit();
    }, 600);
    return true;
  }

  public setTyping(_chatId: string, _typing: boolean): boolean {
    return true;
  }

  public dispose(): void {
    if (this.typingTimer) {
      clearInterval(this.typingTimer);
      this.typingTimer = null;
    }
    if (this.incomingTimer) {
      clearInterval(this.incomingTimer);
      this.incomingTimer = null;
    }
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.setupTimer) {
      clearTimeout(this.setupTimer);
      this.setupTimer = null;
    }
  }
}

const isDemo =
  typeof location !== 'undefined' &&
  new URLSearchParams(location.search).has('demo');

export const backend: Backend = isDemo ? new FakeBackend() : new RealBackend();
