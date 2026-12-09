/**
 * What the user is told when the app answers a request with an `error`
 * (docs/protocol.md section 3, "Errors"). Plain words only: an error code is
 * for the log, never for the user. The app's own `message` is not shown
 * either; the words say what was asked and what came of it.
 */
import { MODE_WORDS } from './approval-modes.ts';
import type { ApprovalMode } from './protocol.ts';

/** The requests of a task that the app can answer with an error. */
export type TaskRequest = 'decision' | 'stop' | 'undo';

/**
 * `not_waiting`: the answer came too late, because the call was decided
 * first, in the Galamay app or by its approval mode. Not a failure. The call
 * may run (the mode allowed it), so it does not say that nothing changed.
 */
export const NOT_WAITING_WORDS = 'This was already answered, in the Galamay app or by its approval mode. Your answer changed nothing.';

/** `preview_mismatch`: the request changed after the user saw it. */
export const PREVIEW_CHANGED_WORDS = 'The request changed after you saw it, so nothing was approved or denied. Read it again and answer.';

const NOTHING_DECIDED = 'Nothing was approved or denied.';

/**
 * `turn_used`: a reply written again for a turn whose calls Galamay already
 * handled (regenerated, or its message edited). Not a failure.
 */
export const TURN_USED_WORDS =
  "The AI's new answer for this turn was not used, because Galamay already acted on the earlier one. Nothing ran. To go on, send a new message in the chat.";

/**
 * The user's own message in the chat was held back, because Galamay could not
 * add its instructions in front of it as text: the message box did not take
 * them (`not_inserted`), or the site turned them into an attached file
 * (`pasted_as_attachment`). Their text is back in the message box.
 */
export function sendBlockedWords(reason: 'not_inserted' | 'pasted_as_attachment'): string {
  const why =
    reason === 'pasted_as_attachment'
      ? "Your message was not sent: this site turned Galamay's instructions into an attached file instead of text, so Galamay removed it."
      : "Your message was not sent: Galamay's instructions could not be added to it as text on this site.";
  return `${why} Your text is back in the message box. Send it again. If this keeps happening, the site may have changed.`;
}

/** Added when an answer went to the app in two parts and the app refused only this part. */
export const PART_REFUSED_WORDS = 'This is about the changes that ask again. Your answer to the others was sent.';


/**
 * The words for an error that answers a change of the approval mode asked
 * in the side panel. `mode_refused`: the mode asked for is above the one in
 * force (it was raised in the app meanwhile); nothing changed.
 */
export function modeErrorWords(code: string, inForce: ApprovalMode | null): string {
  const still = inForce === null ? 'The mode did not change.' : `The mode is still ${MODE_WORDS[inForce].name}.`;
  switch (code) {
    case 'mode_refused':
      return `Only the Galamay app can turn on a mode that asks less. ${still}`;
    case 'busy':
      return `The Galamay app was busy and did not change the approval mode. ${still} Try again in a moment.`;
    default:
      return `The Galamay app could not change the approval mode. ${still}`;
  }
}

/** The words for an error that answers `what` of a task. */
export function taskErrorWords(what: TaskRequest, code: string): string {
  if (what === 'decision') {
    switch (code) {
      case 'not_waiting':
        return NOT_WAITING_WORDS;
      case 'preview_mismatch':
        return PREVIEW_CHANGED_WORDS;
      case 'unknown_task':
        return `The Galamay app no longer has this task. ${NOTHING_DECIDED}`;
      case 'busy':
        return `The Galamay app was busy and did not take your answer. ${NOTHING_DECIDED} Answer again in a moment.`;
      case 'bad_message':
        return `The Galamay app could not read your answer. ${NOTHING_DECIDED}`;
      default:
        return `The Galamay app could not take your answer. ${NOTHING_DECIDED}`;
    }
  }
  if (what === 'stop') {
    switch (code) {
      case 'unknown_task':
        return 'The Galamay app no longer has this task, so there was nothing to stop.';
      case 'busy':
        return 'The Galamay app was busy and did not stop this task. Try again in a moment.';
      default:
        return 'The Galamay app could not stop this task.';
    }
  }
  switch (code) {
    case 'unknown_task':
      return 'The Galamay app no longer knows this task, so it cannot undo it from here.';
    case 'busy':
      return 'The Galamay app was busy and did not undo this task. Try again in a moment.';
    default:
      return 'The Galamay app could not undo this task. Its History lists what it changed.';
  }
}

/**
 * The words for an error that belongs to no task, to follow "The app
 * reported an error:". The app's message follows them only for `internal`,
 * where it is the one thing that says what went wrong.
 */
export function appErrorWords(code: string, message: string): string {
  switch (code) {
    case 'busy':
      return 'it was busy and did not take a message from this browser.';
    case 'internal':
      return message.length > 0 ? `it had a problem (${message}).` : 'it had a problem.';
    case 'bad_version':
      return 'it speaks another version. Update Galamay.';
    case 'unknown_tab':
      return 'it does not know this chat tab. Reload the chat page.';
    default:
      return 'it could not take a message from this browser.';
  }
}
