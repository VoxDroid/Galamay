// What each tool does, in plain words: for the side panel, and for the chips
// in the chat. A test holds this list against the tools the app has.

export const TOOL_WORDS: Readonly<Record<string, string | undefined>> = {
  'fs.list': 'List a folder',
  'fs.stat': 'Look at a file',
  'fs.read': 'Read a file',
  'fs.find': 'Find files by name',
  'fs.search': 'Search inside files',
  'fs.outline': 'Show what code files define',
  'fs.tree': 'Show a folder as a tree',
  'fs.mkdir': 'Create a folder',
  'fs.write': 'Write a file',
  'fs.edit': 'Edit a file',
  'fs.replace': 'Find and replace',
  'fs.patch': 'Apply a patch',
  'notebook.read': 'Read a notebook',
  'notebook.edit': 'Edit a notebook',
  'fs.watch': 'Watch for changes',
  'fs.watch.read': 'Read the changes of a watch',
  'fs.watch.stop': 'Stop a watch',
  'fs.copy': 'Copy a file',
  'fs.move': 'Move or rename',
  'fs.delete': 'Delete',
  'proc.run': 'Run a command',
  'proc.read': "Read a command's output",
  'proc.stop': 'Stop a command',
  'proc.list': 'List the commands',
  'tools.list': "List a server's tools",
  'fs.count': 'Count files and lines',
  'fs.hash': "Check a file's fingerprint",
  'fs.diff': 'Compare two files',
  'fs.attach': 'Attach files to the chat',
  'fs.zip': 'Pack files into a zip',
  'fs.unzip': 'Unpack a zip',
  'fs.restore': 'Put back an earlier version',
  'proc.restart': 'Restart a command',
  'proc.shell': 'Run a line in a terminal',
  'proc.write': 'Type into a command',
  'proc.ports': 'List the open ports',
  'git.status': 'Show what changed in Git',
  'git.diff': 'Show the changes in Git',
  'git.log': 'Show the Git history',
  'git.commit': 'Commit with Git',
  'git.worktree_add': 'Make a Git worktree',
  'git.worktree_remove': 'Remove a Git worktree',
  'clipboard.read': 'Read the clipboard',
  'clipboard.write': 'Put text on the clipboard',
  'screen.capture': 'Take a picture of the screen',
  'web.fetch': 'Read a web page',
  'web.search': 'Search the web',
  'http.request': 'Send a web request',
  'todo.write': 'Update its task list',
  'todo.read': 'Read its task list',
  'notes.read': "Read the folder's notes",
  'notes.write': "Write in the folder's notes",
  'skills.list': 'List the skills',
  'skills.read': 'Read a skill',
  'plan.enter': 'Start a plan',
  'plan.submit': 'Show you its plan',
  'chat.list': 'See which chats take work',
  'chat.ask': 'Ask another chat',
  'chat.answer': "Read another chat's answer",
  'galamay.help': 'Look up how a tool works',
  'project.instructions': "Read the folder's instructions",
  'sys.info': 'Look at this computer',
  'sqlite.query': 'Ask a database',
  'sqlite.schema': 'Look at a database',
};

const SERVER_TOOL = /^mcp\.([a-z][a-z0-9_-]*)\.(.+)$/;

/** A tool in words, a connected server's as "blender: get scene info"; null for a name nobody knows. */
export function toolWords(tool: string): string | null {
  const own = Object.hasOwn(TOOL_WORDS, tool) ? TOOL_WORDS[tool] : undefined;
  if (own !== undefined) return own;
  const m = /^[A-Za-z0-9._-]{1,64}$/.test(tool) ? SERVER_TOOL.exec(tool) : null;
  const name = m?.[2]?.replace(/[._-]+/g, ' ').trim();
  return m && name ? `${m[1] ?? ''}: ${name}` : null;
}
