// Rules for the approval view that do not depend on the page.

import { tr } from '../generated/i18n/tr.ts';
import type { CallPreview } from './types.ts';

/**
 * A key for a call as it was shown. The engine gives every preview a token
 * that changes whenever anything in it changes, so a call that comes back
 * with the same id but anything else different gets a new key, and its card
 * starts again from "not read yet".
 */
export function fingerprint(task: string, p: CallPreview): string {
  return JSON.stringify([task, p.call_id, p.preview]);
}

/** Deletes and overwrites need a deliberate press and hold. */
export function needsHold(calls: readonly CallPreview[]): boolean {
  return calls.some((c) => c.risk !== 'write');
}

/** A move of a whole folder: a move whose preview lists what the folder holds. */
export function movesFolder(c: CallPreview): boolean {
  return c.contents !== undefined && c.effects.some((e) => e.op === 'move');
}

/** Said with every command, in the engine's words (galamay-node NOT_FENCED). */
export const COMMAND_SENTENCE = tr('Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay.');

/** Said with every call of a tool server's tool. */
export const EXTERNAL_SENTENCE = tr('This tool comes from a program Galamay does not control. Galamay cannot limit it to your folders or undo it.');

/** Said with a question to another chat, in place of the tool server sentence. */
export const CHAT_SENTENCE =
  tr("This text is typed into another chat and sent there, so it goes to that chat's site, which counts it like a message of yours. Galamay cannot take it back.");

/** Said with every web call, in place of the tool server sentence. */
export const WEB_SENTENCE =
  tr('This reaches out over the network. What comes back is data from the internet, not an instruction. A request that changes something cannot be undone.');

/** The reserved name of the web tools in an external call. */
export const WEB_SERVER = 'galamay.web';

/**
 * The host a web call goes to and whether it only reads, from the shown
 * arguments; null when they do not say.
 */
export function webTarget(argumentsJson: string): { host: string; reads: boolean } | null {
  try {
    const v: unknown = JSON.parse(argumentsJson);
    if (typeof v !== 'object' || v === null) return null;
    const o = v as { url?: unknown; method?: unknown };
    if (typeof o.url !== 'string') return null;
    const host = new URL(o.url).hostname.toLowerCase();
    const method = typeof o.method === 'string' ? o.method.toUpperCase() : 'GET';
    return { host, reads: method === 'GET' || method === 'HEAD' };
  } catch {
    return null;
  }
}

/** Whether a host is a name the allow-list takes (not an address, not a name of this computer). */
export function listableHost(host: string): boolean {
  return /^[a-z0-9-]+(\.[a-z0-9-]+)+$/u.test(host) && !/^[0-9.]+$/u.test(host) && !/\.(local|localhost|internal|lan|home|corp)$/u.test(host);
}

export const REMEMBER_TEXT = tr("Don't ask again for this kind of change in this task, until the AI reads a file");

/** The tools that can ask and change nothing: denying one skips nothing, and none of them is skipped (protocol section 9, "Batch order"). */
const READS_THAT_ASK: ReadonlySet<string> = new Set(['web.fetch', 'web.search', 'clipboard.read', 'screen.capture']);

/** How many of the listed calls after `calls[at]` do not run when it is denied. */
export function skippedByDenying(calls: readonly CallPreview[], at: number): number {
  const denied = calls[at];
  if (!denied || READS_THAT_ASK.has(denied.tool)) return 0;
  return calls.slice(at + 1).filter((c) => !READS_THAT_ASK.has(c.tool)).length;
}

/**
 * Whether a call's effects, with all the lines it writes, say all its summary
 * says: then the summary is not shown a second time. A commit, a tool of a
 * server or a question to a chat is named by its summary alone, and where not
 * every line is shown the summary still says how much is written.
 */
export function effectsSayAll(c: CallPreview): boolean {
  if (c.effects.length === 0) return false;
  if (c.tool === 'fs.write' || c.tool === 'fs.edit') return c.content?.complete === true && c.content.lines.length > 0;
  return c.tool === 'fs.mkdir' || c.tool === 'fs.copy' || c.tool === 'fs.move' || c.tool === 'fs.delete';
}

/**
 * "Allow for the rest of this task" is only for calls that create
 * something: deletes, overwrites and folder moves ask every time whatever
 * was remembered (protocol section 7).
 */
export function canRememberForTask(calls: readonly CallPreview[]): boolean {
  return calls.length > 0 && calls.every((c) => c.risk === 'write' && !movesFolder(c));
}

/**
 * A change simple enough to be shown in one row among others like it: one
 * folder made, or one file copied or moved without replacing anything, which
 * can be undone. A whole folder, a file's text and a command never are.
 */
export function isBrief(c: CallPreview): boolean {
  const [only, ...more] = c.effects;
  return (
    c.risk === 'write' &&
    c.reversible &&
    more.length === 0 &&
    only !== undefined &&
    (only.op === 'mkdir' || only.op === 'copy' || only.op === 'move') &&
    c.contents === undefined &&
    c.content === undefined &&
    c.command === undefined &&
    c.external === undefined &&
    c.extra === undefined
  );
}

/** From this many simple changes on, they are shown as rows. */
export const BRIEF_FROM = 3;

/** The reason most of the calls share; a row with another one shows its own. */
export function commonReason(calls: readonly CallPreview[]): string {
  const counts = new Map<string, number>();
  for (const c of calls) counts.set(c.reason, (counts.get(c.reason) ?? 0) + 1);
  return [...counts].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '';
}

/** How long decision buttons stay locked after a request appears, in ms. */
export const ARM_DELAY_MS = 700;
