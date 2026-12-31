/** What an ended task did, read from its steps (Receipt.svelte). */
import type { Card } from '../../shared/protocol.ts';

/** The tools whose done step changed a file or a folder. */
export const FILE_CHANGES = /^(fs\.(write|edit|mkdir|copy|move|delete|replace|patch|restore|zip|unzip)|notebook\.edit)$/;
/** The tools that run a command. */
export const COMMANDS = /^proc\.(run|restart|shell)$/;
/**
 * The tools that cannot change a file. Every other one may have: a command, a
 * tool of a connected server, a tool this version does not know.
 */
const CHANGES_NOTHING =
  /^(fs\.(list|stat|read|find|search|outline|tree|watch|watch\.read|watch\.stop|count|hash|diff|attach)|notebook\.read|proc\.(read|stop|list|ports)|tools\.list|git\.(status|diff|log)|clipboard\.(read|write)|screen\.capture|web\.(fetch|search)|http\.request|todo\.(read|write)|notes\.read|skills\.(list|read)|plan\.(enter|submit)|chat\.(list|answer)|galamay\.help|project\.instructions|sys\.info|sqlite\.(query|schema))$/;

/**
 * The paths a task changed, each once, newest last: of a copy or a move only
 * where it went. `unnamed`: changes whose card names no path (an older app).
 */
export function changedFiles(cards: readonly Card[]): { files: string[]; unnamed: number } {
  const files = new Set<string>();
  let unnamed = 0;
  for (const c of cards) {
    if (c.status !== 'done' || !FILE_CHANGES.test(c.tool)) continue;
    const paths = c.tool === 'fs.copy' || c.tool === 'fs.move' ? (c.paths ?? []).slice(-1) : (c.paths ?? []);
    if (paths.length === 0) unnamed++;
    for (const p of paths) files.add(p);
  }
  return { files: [...files], unnamed };
}

/**
 * That the task changed no file can be said only when every step is here
 * (`earlier`: steps no longer kept) and none that ran could have changed one.
 */
export function changedNothing(cards: readonly Card[], earlier: number): boolean {
  return earlier === 0 && cards.every((c) => CHANGES_NOTHING.test(c.tool) || (c.status !== 'done' && c.status !== 'failed' && c.status !== 'running'));
}

export function commandsRun(cards: readonly Card[]): number {
  return cards.filter((c) => (c.status === 'done' || c.status === 'failed') && COMMANDS.test(c.tool)).length;
}
