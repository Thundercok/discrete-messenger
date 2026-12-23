import { useEffect, useRef } from 'react';

interface LockScreenProps {
  reason: string;
  onUnlock: () => void;
}

export function LockScreen({ reason, onUnlock }: LockScreenProps) {
  const buttonRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    buttonRef.current?.focus();
  }, []);

  return (
    <div className="h-screen w-full overflow-hidden flex items-center justify-center bg-zinc-50 text-zinc-900 dark:bg-[#111214] dark:text-zinc-100 text-[13px] px-4">
      <div className="w-full max-w-xs border border-zinc-300 dark:border-zinc-800 bg-zinc-100/60 dark:bg-[#16181b] p-5 space-y-4">
        <div className="space-y-1">
          <div className="font-semibold text-zinc-950 dark:text-zinc-50">
            Locked
          </div>
          <div className="text-xs text-zinc-600 dark:text-zinc-400">
            {reason}
          </div>
        </div>

        <button
          ref={buttonRef}
          type="button"
          aria-label="Unlock"
          onClick={onUnlock}
          className="px-4 py-1.5 border border-zinc-400 dark:border-zinc-600 text-xs font-medium text-zinc-900 dark:text-zinc-100 hover:bg-zinc-200 dark:hover:bg-zinc-800 transition-colors whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500 focus-visible:ring-offset-1"
        >
          Unlock
        </button>
      </div>
    </div>
  );
}
