/**
 * Files to attach to a `send_text` (protocol section 3, "Attachments"): every
 * part of every file is asked for with `get_attachment`, put together, and
 * checked against the size and SHA-256 the `send_text` named. Only files that
 * match go to the page; if any one does not, nothing is sent.
 */
import { ATTACHMENT_PART_BYTES, type Attachment } from '../shared/protocol.ts';
import { en, trMark } from '../generated/i18n/tr.ts';

/** One part as the app sent it. */
export interface Part {
  data: string;
  last: boolean;
}

/** Asks the app for one part; rejects with an `AttachError` when it cannot. */
export type AskPart = (attachment: string, offset: number) => Promise<Part>;

/** A file checked and ready for the page. */
export interface ReadyFile {
  name: string;
  mime: string;
  /** Standard base64 of the whole file. */
  b64: string;
}

/** Why the files could not be made ready, in words the app shows as they are (English; the side panel translates them where it shows them). */
export class AttachError extends Error {}

/** Every failure over files ends with these words, so it is known as one wherever it is read: each sentence below writes them out. */
const NOTHING = ' Nothing was attached or sent.';

export const ATTACH_WORDS = {
  fetch: trMark('A file to attach could not be fetched from the Galamay app. Nothing was attached or sent.'),
  mismatch: trMark('A file to attach did not match the size or checksum the Galamay app named. Nothing was attached or sent.'),
  page: trMark('The files could not be handed to the chat page. Nothing was attached or sent.'),
  running: trMark('A task is running in this chat. Attach the page when the task has ended. Nothing was attached or sent.'),
  replying: trMark('The AI is writing a reply. Attach the page when it has finished. Nothing was attached or sent.'),
  waiting: trMark("A message of Galamay's is waiting to be typed into this chat. Attach the page after it has gone. Nothing was attached or sent."),
  typing: trMark('Galamay is typing into the chat. Try again in a moment. Nothing was attached or sent.'),
  held: trMark('The message box already holds an attachment. Send it or take it out first. Nothing was attached or sent.'),
  /** No way put every file in; `tried` names the ways, in order. */
  notTaken: (site: string, tried: readonly string[]): string =>
    tried.length === 0
      ? en(trMark('{site} offered no way to attach a file. Nothing was attached or sent.'), { site })
      : en(trMark('{site} did not take a file Galamay attached (tried: {tried}). Nothing was attached or sent.'), { site, tried: tried.join(', ') }),
  /** The site said no, in its own words. */
  refused: (site: string, said: string): string => en(trMark('{site} refused a file Galamay attached: "{said}". Nothing was attached or sent.'), { site, said }),
} as const;

/** A send failed over its files: nothing was typed, so the app's one retry may try again. */
export function isAttachFailure(error: string): boolean {
  return error.endsWith(NOTHING);
}

function decode(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function encode(bytes: Uint8Array): string {
  let bin = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) bin += String.fromCharCode(...bytes.subarray(i, i + step));
  return btoa(bin);
}

async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as Uint8Array<ArrayBuffer>));
  return Array.from(d, (b) => b.toString(16).padStart(2, '0')).join('');
}

/**
 * Fetches one file part by part and checks it. Each part but the last must
 * be exactly a part's size; the parts may not run past the size named; the
 * whole must have the size and hash named.
 */
export async function fetchFile(a: Attachment, ask: AskPart): Promise<ReadyFile> {
  const out = new Uint8Array(a.bytes);
  let offset = 0;
  for (;;) {
    let part: Part;
    try {
      part = await ask(a.id, offset);
    } catch (e) {
      throw e instanceof AttachError ? e : new AttachError(ATTACH_WORDS.fetch);
    }
    let bytes: Uint8Array;
    try {
      bytes = decode(part.data);
    } catch {
      throw new AttachError(ATTACH_WORDS.mismatch);
    }
    if (offset + bytes.length > a.bytes) throw new AttachError(ATTACH_WORDS.mismatch);
    if (!part.last && bytes.length !== ATTACHMENT_PART_BYTES) throw new AttachError(ATTACH_WORDS.mismatch);
    out.set(bytes, offset);
    offset += bytes.length;
    if (part.last) break;
  }
  if (offset !== a.bytes || (await sha256Hex(out)) !== a.sha256) throw new AttachError(ATTACH_WORDS.mismatch);
  return { name: a.name, mime: a.mime, b64: encode(out) };
}

/** Every file of a `send_text`, in order; the first that fails stops it all. */
export async function fetchAll(list: readonly Attachment[], ask: AskPart): Promise<ReadyFile[]> {
  const ready: ReadyFile[] = [];
  for (const a of list) ready.push(await fetchFile(a, ask));
  return ready;
}
