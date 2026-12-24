// What each tool does, in plain words: for the side panel, and for the chips
// in the chat. A test holds this list against the tools the app has.
import { trKey, trMark, type Key } from '../generated/i18n/tr.ts';

export const TOOL_WORDS: Readonly<Record<string, Key | undefined>> = {
  'fs.list': trMark('List a folder'),
  'fs.stat': trMark('Look at a file'),
  'fs.read': trMark('Read a file'),
  'fs.find': trMark('Find files by name'),
  'fs.search': trMark('Search inside files'),
  'fs.outline': trMark('Show what code files define'),
  'fs.tree': trMark('Show a folder as a tree'),
  'fs.mkdir': trMark('Create a folder'),
  'fs.write': trMark('Write a file'),
  'fs.edit': trMark('Edit a file'),
  'fs.replace': trMark('Find and replace'),
  'fs.patch': trMark('Apply a patch'),
  'notebook.read': trMark('Read a notebook'),
  'notebook.edit': trMark('Edit a notebook'),
  'fs.watch': trMark('Watch for changes'),
  'fs.watch.read': trMark('Read the changes of a watch'),
  'fs.watch.stop': trMark('Stop a watch'),
  'fs.copy': trMark('Copy a file'),
  'fs.move': trMark('Move or rename'),
  'fs.delete': trMark('Delete'),
  'proc.run': trMark('Run a command'),
  'proc.read': trMark("Read a command's output"),
  'proc.stop': trMark('Stop a command'),
  'proc.list': trMark('List the commands'),
  'tools.list': trMark("List a server's tools"),
  'fs.count': trMark('Count files and lines'),
  'fs.hash': trMark("Check a file's fingerprint"),
  'fs.diff': trMark('Compare two files'),
  'fs.attach': trMark('Attach files to the chat'),
  'fs.zip': trMark('Pack files into a zip'),
  'fs.unzip': trMark('Unpack a zip'),
  'fs.restore': trMark('Put back an earlier version'),
  'proc.restart': trMark('Restart a command'),
  'proc.shell': trMark('Run a line in a terminal'),
  'proc.write': trMark('Type into a command'),
  'proc.ports': trMark('List the open ports'),
  'git.status': trMark('Show what changed in Git'),
  'git.diff': trMark('Show the changes in Git'),
  'git.log': trMark('Show the Git history'),
  'git.commit': trMark('Commit with Git'),
  'git.worktree_add': trMark('Make a Git worktree'),
  'git.worktree_remove': trMark('Remove a Git worktree'),
  'clipboard.read': trMark('Read the clipboard'),
  'clipboard.write': trMark('Put text on the clipboard'),
  'screen.capture': trMark('Take a picture of the screen'),
  'web.fetch': trMark('Read a web page'),
  'web.search': trMark('Search the web'),
  'http.request': trMark('Send a web request'),
  'todo.write': trMark('Update its task list'),
  'todo.read': trMark('Read its task list'),
  'notes.read': trMark("Read the folder's notes"),
  'notes.write': trMark("Write in the folder's notes"),
  'skills.list': trMark('List the skills'),
  'skills.read': trMark('Read a skill'),
  'plan.enter': trMark('Start a plan'),
  'plan.submit': trMark('Show you its plan'),
  'chat.list': trMark('See which chats take work'),
  'chat.ask': trMark('Ask another chat'),
  'chat.answer': trMark("Read another chat's answer"),
  'galamay.help': trMark('Look up how a tool works'),
  'project.instructions': trMark("Read the folder's instructions"),
  'sys.info': trMark('Look at this computer'),
  'sqlite.query': trMark('Ask a database'),
  'sqlite.schema': trMark('Look at a database'),
};

const SERVER_TOOL = /^mcp\.([a-z][a-z0-9_-]*)\.(.+)$/;

/** A tool in words in the user's language (drawn only), a connected server's as "blender: get scene info"; null for a name nobody knows. */
export function toolWords(tool: string): string | null {
  const own = Object.hasOwn(TOOL_WORDS, tool) ? TOOL_WORDS[tool] : undefined;
  if (own !== undefined) return trKey(own);
  const [, server, called] = (/^[A-Za-z0-9._-]{1,64}$/.test(tool) ? SERVER_TOOL.exec(tool) : null) ?? [];
  const name = called?.replace(/[._-]+/g, ' ').trim();
  return server !== undefined && name ? `${server}: ${name}` : null;
}
