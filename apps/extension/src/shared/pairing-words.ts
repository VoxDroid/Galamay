/**
 * What the extension tells the user when pairing did not pair, in the words
 * of docs/protocol.md section 2 ("If no port pairs" and "Why pairing is
 * closed"). One place for both the background's messages and the pages.
 */

/** The causes an `error` with code `pairing_closed` can carry (section 3). */
export const PAIRING_CAUSES = [
  'none_open',
  'expired',
  'replaced',
  'cancelled',
  'used',
  'attempts',
  'all_started',
  'finishing',
  'unfinished',
  'locked',
] as const;
export type PairingCause = (typeof PAIRING_CAUSES)[number];

/**
 * Why pairing did not pair, as the user is told. `pairing_closed` comes with
 * the engine's cause; `not_saved` with the engine's message; `interrupted`
 * is the pages' own word for a worker that stopped while pairing ran.
 */
export type PairFailure =
  | 'not_saved'
  | 'incomplete'
  | 'failed_check'
  | 'app_problem'
  | 'bad_code'
  | 'pairing_closed'
  | 'busy'
  | 'needs_update'
  | 'interrupted'
  | 'error';

const INCOMPLETE = 'Pairing did not complete. Start pairing in the Galamay app again and type the new code.';

/** Section 2, "If no port pairs", item 1: the engine could not save the pairing it confirmed. */
const NOT_SAVED = 'Galamay could not save the pairing. Start pairing in the Galamay app again.';

/** Section 2, "If no port pairs", item 3: a peer failed the pairing check. */
const FAILED_CHECK =
  'Pairing did not complete: a program on this computer answered for Galamay but failed the pairing check, so nothing was paired with it. Start pairing in the Galamay app again. If this keeps happening, look for programs you do not know.';

/**
 * Section 2, "Pending pairing": what the pairing page says once the next
 * session exchange shows that the engine kept a pairing whose last step was
 * cut off.
 */
export const KEPT_AFTER_CUT = 'Paired. The connection was cut just before pairing finished, but the Galamay app kept the new pairing.';

/**
 * `internal` after the share (section 2, pairing step 5): the app could not
 * draw its random number. The code was not judged, so it is not called
 * wrong, and it still works while it has time and tries left.
 */
const APP_PROBLEM = 'The Galamay app had a problem and could not finish pairing. Try again; the same code still works if it has not expired.';

const CAUSE_WORDS:Readonly<Record<PairingCause, string>> = {
  none_open: 'No Galamay app is waiting for a code. Start pairing in the Galamay app.',
  expired: 'The code expired. Start pairing in the Galamay app again for a new code.',
  replaced: 'This code was replaced by a newer one. Type the code the Galamay app shows now.',
  cancelled: 'Pairing was cancelled in the Galamay app.',
  used: 'This code has been used already. Start pairing in the Galamay app again for a new code.',
  attempts: 'Too many tries with this code failed, so it no longer works. Start pairing in the Galamay app again for a new code.',
  all_started: 'This code is being tried elsewhere and takes no more tries. Start pairing in the Galamay app again for a new code.',
  finishing: 'Another pairing with this code is finishing. If this extension is not paired within a few seconds, start pairing in the Galamay app again.',
  unfinished: INCOMPLETE,
  locked: 'Pairing is locked after several wrong codes. Wait for the lock to end, then start pairing in the Galamay app again.',
};

/** A cause the extension does not know, or a missing one. */
const UNKNOWN_CAUSE = 'Pairing is not open for this code. Start pairing in the Galamay app again for a new code.';

export function isPairingCause(cause: string | undefined): cause is PairingCause {
  return cause !== undefined && (PAIRING_CAUSES as readonly string[]).includes(cause);
}

/** The words for a `pairing_closed` cause; an unknown or missing cause gets the general sentence. */
export function causeWords(cause: string | undefined): string {
  return isPairingCause(cause) ? CAUSE_WORDS[cause] : UNKNOWN_CAUSE;
}

/** The whole sentence for a failure. `fallback` is used for `error`. */
export function pairFailureWords(reason: PairFailure, cause?: string, fallback = ''): string {
  switch (reason) {
    case 'not_saved':
      // Followed by the engine's own message (`fallback` may already be the whole sentence).
      if (fallback.startsWith(NOT_SAVED)) return fallback;
      return fallback ? `${NOT_SAVED} ${fallback}` : NOT_SAVED;
    case 'incomplete':
      return INCOMPLETE;
    case 'failed_check':
      return FAILED_CHECK;
    case 'app_problem':
      return APP_PROBLEM;
    case 'bad_code':
      return 'The code was not accepted. Check the code the Galamay app shows.';
    case 'pairing_closed':
      return causeWords(cause);
    case 'busy':
      return 'The Galamay app is handling other pairing attempts. Wait a few seconds and try again.';
    case 'needs_update':
      return 'Galamay needs an update: an app of another version answered. Update the app and the extension so they match.';
    case 'interrupted':
      return 'The extension restarted while pairing ran, so pairing did not complete. Start pairing in the Galamay app again and type the new code.';
    case 'error':
      return fallback || 'Pairing did not complete because of an error.';
  }
}
