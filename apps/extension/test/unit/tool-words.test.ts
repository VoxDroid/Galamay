import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { TOOL_WORDS, toolWords } from '../../src/shared/tool-words.ts';

const ACCESS = readFileSync(path.resolve(import.meta.dirname, '../../../../crates/galamay-protocol/src/access.rs'), 'utf8');

describe('the words of the tools', () => {
  it('has words for every tool the app has', () => {
    const table = /TOOL_CLASSES: [^=]+= &\[([\s\S]*?)\n\];/.exec(ACCESS)?.[1] ?? '';
    const tools = [...table.matchAll(/\("([a-z.]+)"/g)].map((m) => m[1] ?? '');
    expect(tools.length).toBeGreaterThan(40);
    expect(tools.filter((t) => TOOL_WORDS[t] === undefined)).toEqual([]);
  });

  it("names a connected server's tool by the server, and leaves an unknown name alone", () => {
    expect(toolWords('mcp.blender.get_scene_info')).toBe('blender: get scene info');
    expect(toolWords('mcp.blender.')).toBeNull();
    expect(toolWords('mcp.blender.a\u{202E}b')).toBeNull();
    expect(toolWords('fs.nope')).toBeNull();
    expect(toolWords('constructor')).toBeNull();
  });
});
