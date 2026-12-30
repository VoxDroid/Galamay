/** What a state of the link to the app asks of the user, for the panel, the pairing page and the chip. */
import type { LinkStatus } from '../background/link.ts';

/** Pairing is what there is to do: waiting and trying again would not connect. */
export function linkNeedsPairing(s: LinkStatus): boolean {
  return (
    s.kind === 'not_paired' ||
    s.kind === 'old_pairing' ||
    s.kind === 'pairing_failed' ||
    ((s.kind === 'app_not_found' || s.kind === 'disconnected') && s.found === 'other_app')
  );
}
