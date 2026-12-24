export type AccountConfirm = 'signin' | 'signout' | null;

export interface AccountButtonsProps {
  signedOut: boolean;
  disabled: boolean;
  disguise: boolean;
  confirming: AccountConfirm;
  onConfirming: (next: AccountConfirm) => void;
  onSignIn?: () => void;
  onSignOut?: () => void;
  signingOut?: boolean;
}

/** Sign out and Re-sign in drop a working session, so they take a second click. */
export function AccountButtons({
  signedOut,
  disabled,
  disguise,
  confirming,
  onConfirming,
  onSignIn,
  onSignOut,
  signingOut = false,
}: AccountButtonsProps) {
  const focusRingCls = disguise
    ? 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#107c41] focus-visible:ring-offset-1'
    : 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-500 focus-visible:ring-offset-1';

  const isDisabled = disabled || signingOut;

  const signInLabel = signedOut
    ? 'Sign in'
    : confirming === 'signin'
      ? 'Confirm re-sign in'
      : 'Re-sign in';

  const signOutLabel = signingOut
    ? 'Signing out…'
    : confirming === 'signout'
      ? 'Confirm sign out'
      : 'Sign out';

  return (
    <div className="flex items-center gap-2 shrink-0">
      {onSignIn && (
        <button
          type="button"
          aria-label={signInLabel}
          disabled={isDisabled}
          onClick={() =>
            signedOut || confirming === 'signin'
              ? onSignIn()
              : onConfirming('signin')
          }
          className={`px-2.5 py-1 border whitespace-nowrap transition-colors disabled:opacity-50 ${focusRingCls} ${
            disguise
              ? 'border-[#107c41] bg-[#107c41] text-white hover:bg-[#0d6836]'
              : 'border-sky-600 bg-sky-600 text-white hover:bg-sky-700'
          }`}
        >
          {signInLabel}
        </button>
      )}
      {onSignOut && !signedOut && (
        <button
          type="button"
          aria-label={signOutLabel}
          disabled={isDisabled}
          onClick={() =>
            confirming === 'signout' ? onSignOut() : onConfirming('signout')
          }
          className={`px-2.5 py-1 border whitespace-nowrap transition-colors disabled:opacity-50 ${focusRingCls} ${
            disguise
              ? 'border-[#c8c6c4] text-[#a4262c] hover:bg-[#f3f2f1]'
              : 'border-zinc-300 dark:border-zinc-700 text-red-700 dark:text-red-400 hover:bg-zinc-200/50 dark:hover:bg-zinc-800'
          }`}
        >
          {signOutLabel}
        </button>
      )}
    </div>
  );
}
