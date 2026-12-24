export const TYPING_THROTTLE_MS = 3000;

export class TypingController {
  private activeChatId: string | null = null;
  private lastSentTrueAt = -Infinity;
  private readonly send: (chatId: string, typing: boolean) => void;
  private readonly now: () => number;

  constructor(
    send: (chatId: string, typing: boolean) => void,
    now: () => number = () => Date.now(),
  ) {
    this.send = send;
    this.now = now;
  }

  public onInput(chatId: string, text: string, canSend: boolean): void {
    if (!chatId || !canSend) {
      this.stop();
      return;
    }

    if (text.length === 0 || text.startsWith('/')) {
      this.stop();
      return;
    }

    if (this.activeChatId !== null && this.activeChatId !== chatId) {
      this.stop();
    }

    const t = this.now();
    if (
      this.activeChatId !== chatId ||
      t - this.lastSentTrueAt >= TYPING_THROTTLE_MS
    ) {
      this.activeChatId = chatId;
      this.lastSentTrueAt = t;
      this.send(chatId, true);
    }
  }

  public onSend(): void {
    this.stop();
  }

  public onBlur(): void {
    this.stop();
  }

  public onSwitchChat(nextChatId: string | null): void {
    if (this.activeChatId !== null && this.activeChatId !== nextChatId) {
      this.stop();
    }
  }

  public stop(): void {
    if (this.activeChatId === null) return;
    const chatId = this.activeChatId;
    this.activeChatId = null;
    this.lastSentTrueAt = -Infinity;
    this.send(chatId, false);
  }
}
