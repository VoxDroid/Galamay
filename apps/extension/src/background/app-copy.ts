/**
 * Keeping the extension up to date when it was loaded from the folder the
 * desktop app keeps (docs/protocol.md section 3, "welcome").
 *
 * The app writes its newer extension into that folder and names its version
 * in `welcome`. A copy loaded from there, which its manifest's
 * `version_name` says, then loads itself once again. It never does so while
 * something is going on, never twice for one version, and never in Firefox or
 * in an install the browser updates itself. A copy loaded unpacked from
 * somewhere else cannot be brought up to date this way: the side panel says
 * so, once.
 */

/** The end of the `version_name` the app gives the manifest of its copy. */
export const FROM_APP = ' (from the Galamay app)';
/** In `chrome.storage.local`. */
export const APP_COPY_KEY = 'galamay.appCopy';

/** What the side panel says about a newer extension in the app. */
export type UpdateNote = 'press_reload' | 'load_app_folder';

interface Kept {
  /** The version this extension loaded itself again for. */
  reloadedFor?: string;
  /** The user has seen how to change to the app's folder. */
  told?: true;
}

export interface AppCopyDeps {
  version: string;
  versionName: string | undefined;
  firefox: boolean;
  /** `chrome.management.getSelf().installType`, which needs no permission. */
  installType(): Promise<string>;
  storage: { get(key: string): Promise<Record<string, unknown>>; set(values: Record<string, unknown>): Promise<void> };
  /** A task is open, an approval waits, or a message is on its way; also while the app has not yet named its tasks. */
  busy(): boolean;
  reload(): void;
  /** `note` changed. */
  changed(): void;
  log(line: string): void;
}

/** Whether version `a` is newer than `b`, number by number. False for anything that is not a dotted number. */
export function newer(a: string, b: string): boolean {
  const parts = (v: string): number[] | null => (/^\d{1,9}(\.\d{1,9}){0,3}$/.test(v) ? v.split('.').map(Number) : null);
  const x = parts(a);
  const y = parts(b);
  if (x === null || y === null) return false;
  for (let i = 0; i < 4; i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d > 0;
  }
  return false;
}

export class AppCopy {
  note: UpdateNote | null = null;
  private readonly d: AppCopyDeps;
  /** The app's copy, when it is newer than this extension. */
  private offered: string | null = null;
  private looking = false;

  constructor(deps: AppCopyDeps) {
    this.d = deps;
  }

  /** What a `welcome` named; nothing for an app that keeps no copy. */
  welcome(version: string | undefined): void {
    const offered = !this.d.firefox && version !== undefined && newer(version, this.d.version) ? version : null;
    // Another version than the note was about.
    if (offered !== this.offered) this.set(null);
    this.offered = offered;
  }

  /** Called when something may have ended. */
  async look(): Promise<void> {
    // With the note up there is nothing left to find out.
    if (this.offered === null || this.note !== null || this.looking) return;
    this.looking = true;
    try {
      await this.act(this.offered);
    } catch (e) {
      this.d.log(`could not look for a newer extension: ${String(e)}`);
    } finally {
      this.looking = false;
    }
  }

  /** The user closed the note. */
  async dismiss(): Promise<void> {
    const was = this.note;
    this.offered = null;
    this.set(null);
    if (was !== 'load_app_folder') return;
    try {
      await this.keep({ told: true });
    } catch (e) {
      this.d.log(`could not keep that the note was seen: ${String(e)}`);
    }
  }

  private async act(offered: string): Promise<void> {
    const type = await this.d.installType();
    // The note was closed meanwhile, or another app is connected.
    if (this.offered !== offered) return;
    // An install from a store is updated by the browser.
    if (type !== 'development') {
      this.offered = null;
      return;
    }
    const fromApp = this.d.versionName?.endsWith(FROM_APP) === true;
    // Asked first: this runs with every change while a task goes on.
    if (fromApp && this.d.busy()) return;
    const kept = await this.kept();
    if (this.offered !== offered) return;
    if (!fromApp) {
      if (kept.told === true) this.offered = null;
      else this.set('load_app_folder');
      return;
    }
    // It loaded itself again for this one and is still older.
    if (kept.reloadedFor === offered) {
      this.set('press_reload');
      return;
    }
    // Kept before it is done: if it cannot be kept, nothing loads again, so nothing loops.
    await this.keep({ reloadedFor: offered });
    // Something began meanwhile: taken back, and done at the next chance.
    if (this.offered !== offered || this.d.busy()) await this.keep({ reloadedFor: '' });
    else this.d.reload();
  }

  private async kept(): Promise<Kept> {
    const v = (await this.d.storage.get(APP_COPY_KEY))[APP_COPY_KEY];
    return typeof v === 'object' && v !== null ? v : {};
  }

  private async keep(more: Kept): Promise<void> {
    await this.d.storage.set({ [APP_COPY_KEY]: { ...(await this.kept()), ...more } });
  }

  private set(note: UpdateNote | null): void {
    if (note === this.note) return;
    this.note = note;
    this.d.changed();
  }
}
