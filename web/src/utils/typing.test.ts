import { describe, expect, it, vi } from 'vitest';
import { TYPING_THROTTLE_MS, TypingController } from './typing';

describe('TypingController', () => {
  it('throttles typing=true to at most once every 3s and stops on send/clear/blur/switch', () => {
    let now = 10_000;
    const events: Array<[string, boolean]> = [];
    const ctrl = new TypingController(
      (chatId, typing) => events.push([chatId, typing]),
      () => now,
    );

    ctrl.onInput('c1', 'h', true);
    expect(events).toEqual([['c1', true]]);

    now += 1500;
    ctrl.onInput('c1', 'he', true);
    expect(events).toHaveLength(1);

    now += TYPING_THROTTLE_MS;
    ctrl.onInput('c1', 'hel', true);
    expect(events).toEqual([
      ['c1', true],
      ['c1', true],
    ]);

    ctrl.onSend();
    expect(events.at(-1)).toEqual(['c1', false]);

    // Clearing input stops typing
    now += 100;
    ctrl.onInput('c1', 'a', true);
    expect(events.at(-1)).toEqual(['c1', true]);
    ctrl.onInput('c1', '', true);
    expect(events.at(-1)).toEqual(['c1', false]);

    // Blur stops typing
    now += 100;
    ctrl.onInput('c1', 'x', true);
    expect(events.at(-1)).toEqual(['c1', true]);
    ctrl.onBlur();
    expect(events.at(-1)).toEqual(['c1', false]);

    // Switching chats stops previous chat typing
    now += 100;
    ctrl.onInput('c1', 'y', true);
    ctrl.onSwitchChat('c2');
    expect(events.at(-1)).toEqual(['c1', false]);
  });

  it('skips slash commands and read-only chats', () => {
    const emit = vi.fn();
    const ctrl = new TypingController(emit, () => 5000);

    ctrl.onInput('c1', '/find hi', true);
    ctrl.onInput('c1', 'hello', false);
    expect(emit).not.toHaveBeenCalled();

    // Turning into slash command stops active typing
    ctrl.onInput('c1', 'hello', true);
    expect(emit).toHaveBeenCalledWith('c1', true);
    ctrl.onInput('c1', '/help', true);
    expect(emit).toHaveBeenLastCalledWith('c1', false);
  });
});
