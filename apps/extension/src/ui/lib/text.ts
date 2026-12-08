/** Plain-language labels for the UI. Pure functions, easy to test and translate later. */
import type { LinkStatus } from '../../background/link.ts';
import type { AdapterState, CardStatus, TaskState } from '../../shared/protocol.ts';

export function linkStatusText(s: LinkStatus): string {
  switch (s.kind) {
    case 'not_paired':
      return 'Not paired with the Galamay app.';
    case 'connecting':
      return 'Connecting to the Galamay app…';
    case 'pairing':
      return 'Pairing…';
    case 'connected':
      return s.appVersion ? `Connected to the Galamay app (version ${s.appVersion}).` : 'Connected to the Galamay app.';
    case 'app_not_running':
      return `The Galamay app is not running. Trying again in ${Math.ceil(s.retryInMs / 1000)} s.`;
    case 'disconnected':
      return `Lost the connection to the Galamay app. Trying again in ${Math.ceil(s.retryInMs / 1000)} s.`;
    case 'pairing_failed':
      return `Pairing failed: ${pairFailureText(s.reason, s.message)}`;
    case 'unauthorized':
      return 'The Galamay app no longer accepts this browser. Pair again.';
  }
}

export function pairFailureText(reason: string, message: string): string {
  switch (reason) {
    case 'bad_code':
      return 'the code is wrong. Check the code in the Galamay app and try again.';
    case 'pairing_closed':
      return 'pairing is not open in the Galamay app, the code expired, or there were too many wrong tries. Start pairing again in the app.';
    case 'app_not_running':
      return 'the Galamay app is not running. Start it and try again.';
    case 'timeout':
      return 'the Galamay app did not answer.';
    default:
      return message || 'unknown error.';
  }
}

export function adapterStateText(s: AdapterState): string {
  switch (s) {
    case 'ready':
      return 'Ready';
    case 'busy':
      return 'The AI is answering';
    case 'signed_out':
      return 'Signed out: sign in on the chat page';
    case 'message_cap':
      return 'Message limit reached on the chat page';
    case 'captcha':
      return 'The chat page asks you to solve a check';
    case 'needs_user':
      return 'The chat page needs you: check the tab';
    case 'error':
      return 'Galamay cannot read this chat page';
  }
}

export function taskStateText(s: TaskState | null): string {
  switch (s) {
    case null:
      return 'Starting';
    case 'running':
      return 'Running';
    case 'waiting_approval':
      return 'Waiting for your approval';
    case 'paused':
      return 'Paused';
    case 'done':
      return 'Done';
    case 'stopped':
      return 'Stopped';
    case 'failed':
      return 'Failed';
  }
}

export function cardStatusText(s: CardStatus): string {
  switch (s) {
    case 'waiting':
      return 'waiting';
    case 'needs_approval':
      return 'needs approval';
    case 'running':
      return 'running';
    case 'done':
      return 'done';
    case 'failed':
      return 'failed';
    case 'blocked':
      return 'blocked';
    case 'denied':
      return 'denied';
    case 'skipped':
      return 'skipped';
    case 'undone':
      return 'undone';
  }
}

/** Splits a diff into lines tagged for display. Text only. */
export function diffLines(text: string): Array<{ kind: 'add' | 'del' | 'ctx'; line: string }> {
  return text.split('\n').map((line) => ({
    kind: line.startsWith('+') && !line.startsWith('+++') ? 'add' : line.startsWith('-') && !line.startsWith('---') ? 'del' : 'ctx',
    line,
  }));
}
