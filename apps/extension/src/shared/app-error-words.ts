/**
 * What the user is told when the app answers a request with an `error`
 * (docs/protocol.md section 3, "Errors"). Plain words only: an error code is
 * for the log, never for the user. The app's own `message` is not shown
 * either; the words say what was asked and what came of it.
 *
 * All of it is made in English (the worker stores it and sends it to the side
 * panel), and the panel translates it where it is shown (`say`).
 */
import { MODE_WORDS } from './approval-modes.ts';
import type { ApprovalMode } from './protocol.ts';
import { en, trMark } from '../generated/i18n/tr.ts';

/** The requests of a task that the app can answer with an error. */
export type TaskRequest = 'decision' | 'stop' | 'undo';

/**
 * `not_waiting`: the answer came too late, because the call was decided
 * first, in the Galamay app or by its approval mode. Not a failure. The call
 * may run (the mode allowed it), so it does not say that nothing changed.
 */
export const NOT_WAITING_WORDS = trMark('This was already answered, in the Galamay app or by its approval mode. Your answer changed nothing.');

/** `preview_mismatch`: the request changed after the user saw it. */
export const PREVIEW_CHANGED_WORDS = trMark('The request changed after you saw it, so nothing was approved or denied. Read it again and answer.');

/**
 * `turn_used`: a reply written again for a turn whose calls Galamay already
 * handled (regenerated, or its message edited). Not a failure.
 */
export const TURN_USED_WORDS = trMark(
  "The AI's new answer for this turn was not used, because Galamay already acted on the earlier one. Nothing ran. To go on, send a new message in the chat.",
);

/**
 * The user's own message in the chat was held back, because Galamay could not
 * add its instructions in front of it as text: the message box did not take
 * them (`not_inserted`), or the site turned them into an attached file
 * (`pasted_as_attachment`). Their text is back in the message box.
 */
export function sendBlockedWords(reason: 'not_inserted' | 'pasted_as_attachment'): string {
  return reason === 'pasted_as_attachment'
    ? en(
        trMark(
          "Your message was not sent: this site turned Galamay's instructions into an attached file instead of text, so Galamay removed it. Your text is back in the message box. Send it again. If this keeps happening, the site may have changed.",
        ),
      )
    : en(
        trMark(
          "Your message was not sent: Galamay's instructions could not be added to it as text on this site. Your text is back in the message box. Send it again. If this keeps happening, the site may have changed.",
        ),
      );
}

/** `error`, with what is added when an answer went to the app in two parts and the app refused only this part. */
export function partRefusedWords(error: string): string {
  return en(trMark('{inner} This is about the changes that ask again. Your answer to the others was sent.'), { inner: error });
}

/**
 * The words for an error that answers a change of the approval mode asked
 * in the side panel. `mode_refused`: the mode asked for is above the one in
 * force (it was raised in the app meanwhile); nothing changed.
 */
export function modeErrorWords(code: string, inForce: ApprovalMode | null): string {
  // `inner`: the mode's name is translated with the sentence.
  const mode = inForce === null ? null : { inner: MODE_WORDS[inForce].name };
  switch (code) {
    case 'mode_refused':
      return mode === null
        ? en(trMark('Only the Galamay app can turn on a mode that asks less. The mode did not change.'))
        : en(trMark('Only the Galamay app can turn on a mode that asks less. The mode is still {inner}.'), mode);
    case 'busy':
      return mode === null
        ? en(trMark('The Galamay app was busy and did not change the approval mode. The mode did not change. Try again in a moment.'))
        : en(trMark('The Galamay app was busy and did not change the approval mode. The mode is still {inner}. Try again in a moment.'), mode);
    default:
      return mode === null
        ? en(trMark('The Galamay app could not change the approval mode. The mode did not change.'))
        : en(trMark('The Galamay app could not change the approval mode. The mode is still {inner}.'), mode);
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
        return en(trMark('The Galamay app no longer has this task. Nothing was approved or denied.'));
      case 'busy':
        return en(trMark('The Galamay app was busy and did not take your answer. Nothing was approved or denied. Answer again in a moment.'));
      case 'bad_message':
        return en(trMark('The Galamay app could not read your answer. Nothing was approved or denied.'));
      default:
        return en(trMark('The Galamay app could not take your answer. Nothing was approved or denied.'));
    }
  }
  if (what === 'stop') {
    switch (code) {
      case 'unknown_task':
        return en(trMark('The Galamay app no longer has this task, so there was nothing to stop.'));
      case 'busy':
        return en(trMark('The Galamay app was busy and did not stop this task. Try again in a moment.'));
      default:
        return en(trMark('The Galamay app could not stop this task.'));
    }
  }
  switch (code) {
    case 'unknown_task':
      return en(trMark('The Galamay app no longer knows this task, so it cannot undo it from here.'));
    case 'busy':
      return en(trMark('The Galamay app was busy and did not undo this task. Try again in a moment.'));
    default:
      return en(trMark('The Galamay app could not undo this task. Its History lists what it changed.'));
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
      return en(trMark('it was busy and did not take a message from this browser.'));
    case 'internal':
      // `inner`: the app's message is a sentence of its own.
      return message.length > 0 ? en(trMark('it had a problem ({inner}).'), { inner: message }) : en(trMark('it had a problem.'));
    case 'bad_version':
      return en(trMark('it speaks another version. Update Galamay.'));
    case 'unknown_tab':
      return en(trMark('it does not know this chat tab. Reload the chat page.'));
    default:
      return en(trMark('it could not take a message from this browser.'));
  }
}
