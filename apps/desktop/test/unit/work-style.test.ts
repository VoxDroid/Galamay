// Instruction files and skills: the settings, the Skills screen, and what a
// chat was given at its start on Status and in an opened task.
import { describe, expect, it, vi } from 'vitest';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import SkillsScreen from '../../src/screens/SkillsScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { instructionUseFor } from '../../src/lib/chat.ts';
import { INSTRUCTION_WORDS, SKILL_WORDS } from '../../src/lib/text.ts';
import type { ChatInstructions, SavedHook, SkillInfo } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, byTestId, chatLabel, click, render, row, settle, snapshot, started } from './helpers.ts';

const fail = (message: string): { code: string; message: string } => ({ code: 'failed', message });

const skill = (over: Partial<SkillInfo> = {}): SkillInfo => ({
  name: 'review',
  description: 'How to review a change.',
  source: 'user',
  folder: 'C:/Users/name/AppData/Roaming/galamay/skills/review',
  enabled: true,
  problem: null,
  broken: false,
  ...over,
});

const use = (over: Partial<ChatInstructions> = {}): ChatInstructions => ({
  chat: chatLabel({ chat: 'c1' }),
  files: [{ path: 'C:/Work/app/GALAMAY.md', user_wide: false, chars: 120, cut: false, masked: 0 }],
  skipped: [],
  skills: 0,
  ...over,
});

describe('Settings: instruction files', () => {
  it('is on by default, saves the switch and keeps it as it was when saving fails', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    await settle();
    const box = byTestId<HTMLInputElement>(target, 'project-instructions');
    expect(box.checked).toBe(true);
    expect(box.closest('label')?.textContent).toContain(INSTRUCTION_WORDS.label);
    click(box);
    await settle();
    expect(backend.setWorkstyleSettings).toHaveBeenLastCalledWith({ project_instructions: false, disabled_skills: [] });
    expect(box.checked).toBe(false);
    backend.setWorkstyleSettings.mockRejectedValueOnce(fail('The settings could not be saved.'));
    click(box);
    await settle();
    expect(box.checked).toBe(false);
    expect(byTestId(target, 'instruction-error').textContent).toContain('The settings could not be saved.');
  });

  it('is not offered while the engine is not running', async () => {
    const { app } = await started(snapshot({ workstyle_settings: null }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    expect(byTestId<HTMLInputElement>(target, 'project-instructions').closest('fieldset')?.disabled).toBe(true);
  });

  it('reads, saves and opens the user-wide instructions', async () => {
    const { app, backend } = await started();
    backend.userInstructions.mockResolvedValue('Be brief.');
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    await settle();
    const area = byTestId<HTMLTextAreaElement>(target, 'user-instructions-text');
    const save = byTestId<HTMLButtonElement>(target, 'user-instructions-save');
    expect(area.value).toBe('Be brief.');
    expect(save.disabled).toBe(true);
    area.value = 'Be brief. Ask before deleting.';
    area.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    expect(save.disabled).toBe(false);
    click(save);
    await settle();
    expect(backend.setUserInstructions).toHaveBeenLastCalledWith('Be brief. Ask before deleting.');
    expect(byTestId(target, 'instruction-note').textContent).toContain(INSTRUCTION_WORDS.saved);
    click(byTestId(target, 'user-instructions-open'));
    await settle();
    expect(backend.openUserInstructions).toHaveBeenCalledTimes(1);
  });

  it('shows the failure when the text is too long for the engine', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    await settle();
    const area = byTestId<HTMLTextAreaElement>(target, 'user-instructions-text');
    area.value = 'x';
    area.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    backend.setUserInstructions.mockRejectedValueOnce(fail('The instructions may hold at most 12000 characters.'));
    click(byTestId(target, 'user-instructions-save'));
    await settle();
    expect(byTestId(target, 'instruction-error').textContent).toContain('at most 12000 characters');
  });
});

describe('Skills screen', () => {
  it('lists each skill with its description, place and switch, and says to add only trusted ones', async () => {
    const { app, backend } = await started();
    backend.skills.mockResolvedValue([
      skill(),
      skill({ name: 'deploy', description: 'Ship it.', source: 'project', folder: 'C:/Work/app/.galamay/skills/deploy', enabled: false }),
    ]);
    const { target } = render(SkillsScreen, { app });
    await settle();
    expect(byTestId(target, 'skills-trust').textContent).toBe(SKILL_WORDS.trust);
    const rows = allByTestId(target, 'skill-row');
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain('How to review a change.');
    expect(rows[0]?.querySelector('[data-testid="skill-source"]')?.textContent).toBe(SKILL_WORDS.userSource);
    expect(rows[1]?.querySelector('[data-testid="skill-source"]')?.textContent).toBe(SKILL_WORDS.projectSource);
    expect(rows[1]?.querySelector<HTMLInputElement>('[data-testid="skill-on"]')?.checked).toBe(false);
    expect(rows[1]?.querySelector('[data-testid="skill-open"]')?.textContent).toBe('Open folder');
  });

  it('switches a skill off and on by name and opens its folder', async () => {
    const { app, backend } = await started();
    backend.skills.mockResolvedValue([skill(), skill({ name: 'deploy', folder: 'C:/x/deploy' })]);
    const { target } = render(SkillsScreen, { app });
    await settle();
    const [first, second] = allByTestId<HTMLInputElement>(target, 'skill-on');
    click(second as Element);
    await settle();
    expect(backend.setWorkstyleSettings).toHaveBeenLastCalledWith({ project_instructions: true, disabled_skills: ['deploy'] });
    click(first as Element);
    await settle();
    expect(backend.setWorkstyleSettings).toHaveBeenLastCalledWith({ project_instructions: true, disabled_skills: ['deploy', 'review'] });
    click(second as Element);
    await settle();
    expect(backend.setWorkstyleSettings).toHaveBeenLastCalledWith({ project_instructions: true, disabled_skills: ['review'] });
    click(allByTestId(target, 'skill-open')[1] as Element);
    await settle();
    expect(backend.openSkillFolder).toHaveBeenCalledWith('C:/x/deploy');
    click(byTestId(target, 'skills-open-folder'));
    await settle();
    expect(backend.openSkillsFolder).toHaveBeenCalledTimes(1);
  });

  it('lists a broken skill with its reason and no switch', async () => {
    const { app, backend } = await started();
    backend.skills.mockResolvedValue([skill({ name: 'bad', description: '', broken: true, enabled: true, problem: 'SKILL.md has no name.' })]);
    const { target } = render(SkillsScreen, { app });
    await settle();
    const r = byTestId(target, 'skill-row');
    expect(r.querySelector('[data-testid="skill-state"]')?.textContent).toBe(SKILL_WORDS.broken);
    expect(r.querySelector('[data-testid="skill-problem"]')?.textContent).toContain('SKILL.md has no name.');
    expect(r.querySelector('[data-testid="skill-on"]')).toBeNull();
  });

  it('shows a skill\'s own words as text only', async () => {
    const { app, backend } = await started();
    backend.skills.mockResolvedValue([skill({ description: HOSTILE.html })]);
    const { target } = render(SkillsScreen, { app });
    await settle();
    expect(target.querySelector('img')).toBeNull();
    expect(byTestId(target, 'skill-row').textContent).toContain('<img');
  });

  it('says so when there are no skills and when the list cannot be read', async () => {
    const { app, backend } = await started();
    const first = render(SkillsScreen, { app });
    await settle();
    expect(byTestId(first.target, 'skills-empty').textContent).toBe(SKILL_WORDS.none);
    const other = await started();
    other.backend.skills.mockRejectedValue(fail('The skills could not be read.'));
    const second = render(SkillsScreen, { app: other.app });
    await settle();
    expect(byTestId(second.target, 'skills-load-error').textContent).toContain('The skills could not be read.');
    expect(backend.skills).toHaveBeenCalled();
  });

  it('shows the failure when a skill cannot be switched', async () => {
    const { app, backend } = await started();
    backend.skills.mockResolvedValue([skill()]);
    const { target } = render(SkillsScreen, { app });
    await settle();
    backend.setWorkstyleSettings.mockRejectedValueOnce(fail('The settings could not be saved.'));
    const box = byTestId<HTMLInputElement>(target, 'skill-on');
    click(box);
    await settle();
    expect(box.checked).toBe(true);
    expect(byTestId(target, 'skills-error').textContent).toContain('The settings could not be saved.');
  });
});

describe('What a chat was given at its start', () => {
  it('finds the chat by its id and ignores a chat that was given nothing', () => {
    const uses = [use({ chat: chatLabel({ chat: 'c2' }), files: [], skills: 0 }), use()];
    expect(instructionUseFor(uses, chatLabel({ chat: 'c1' }))?.files).toHaveLength(1);
    expect(instructionUseFor(uses, chatLabel({ chat: 'c2' }))).toBeNull();
    expect(instructionUseFor(uses, null)).toBeNull();
  });

  it('is shown on Status for a chat that works, with each file, a cut and the skills listed', async () => {
    const label = chatLabel({ chat: 'c1' });
    const live = row({ task: 'live1', state: 'running', live: true, chat: label, tab: 1 });
    const { app } = await started(
      snapshot({
        history: [live],
        instruction_uses: [
          use({
            chat: label,
            files: [
              { path: 'C:/Work/app/GALAMAY.md', user_wide: false, chars: 9000, cut: false, masked: 1 },
              { path: 'C:/Users/name/AppData/Roaming/galamay/instructions.md', user_wide: true, chars: 3000, cut: true, masked: 0 },
            ],
            skipped: ['AGENTS.md was not used: it is a link that leaves the granted folder.'],
            skills: 2,
          }),
        ],
      }),
    );
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    const view = byTestId(target, 'instruction-use');
    expect(view.textContent).toContain(INSTRUCTION_WORDS.useTitle);
    expect(allByTestId(view, 'instruction-use-file')).toHaveLength(2);
    expect(view.textContent).toContain('1 secret masked');
    expect(view.textContent).toContain('cut at the limit');
    expect(view.textContent).toContain(INSTRUCTION_WORDS.userWide);
    expect(byTestId(view, 'instruction-use-skipped').textContent).toContain('link that leaves');
    expect(byTestId(view, 'instruction-use-skills').textContent).toBe('2 skills listed by name.');
  });

  it('is not shown for a chat that was given nothing', async () => {
    const label = chatLabel({ chat: 'c1' });
    const { app } = await started(snapshot({ history: [row({ task: 'live1', state: 'running', live: true, chat: label, tab: 1 })] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    expect(target.querySelector('[data-testid="instruction-use"]')).toBeNull();
  });
});

describe("the user's own commands", () => {
  const TEST = { name: 'test', description: 'Runs one test file', program: 'cargo', args: ['test', '--test', '{file}'], cwd: 'C:/work' };

  it('shows the whole command line, adds one and deletes one only on the second press', async () => {
    const { app, backend } = await started(snapshot());
    vi.mocked(backend.myCommands).mockResolvedValue([TEST]);
    const { target } = render(SkillsScreen, { app });
    await settle();
    expect(byTestId(target, 'my-command-line').textContent).toBe('cargo test --test {file}');
    click(byTestId(target, 'my-command-add'));
    await settle();
    const type = (id: string, value: string): void => {
      const el = byTestId<HTMLInputElement>(target, id);
      el.value = value;
      el.dispatchEvent(new Event('input', { bubbles: true }));
    };
    type('my-command-name', 'my.Build');
    type('my-command-description', 'Builds it');
    type('my-command-program', 'npm');
    type('my-command-args', 'run\nbuild\n--mode={mode}\n');
    type('my-command-cwd', 'C:/work');
    await settle();
    expect(byTestId(target, 'my-command-values').textContent).toBe('The AI fills in: mode.');
    click(byTestId(target, 'my-command-save'));
    await settle();
    const build = { name: 'build', description: 'Builds it', program: 'npm', args: ['run', 'build', '--mode={mode}'], cwd: 'C:/work' };
    expect(backend.setMyCommands).toHaveBeenLastCalledWith([TEST, build]);
    click(target.querySelector('[data-testid="my-command-delete"]') as Element);
    await settle();
    expect(backend.setMyCommands).toHaveBeenCalledTimes(1);
    click(target.querySelector('[data-testid="my-command-delete"]') as Element);
    await settle();
    expect(backend.setMyCommands).toHaveBeenLastCalledWith([build]);
  });
});

describe("the user's hooks", () => {
  const GUARD: SavedHook = {
    name: 'guard',
    when: 'before',
    tools: ['fs.write'],
    folder: null,
    program: 'C:/tools/check.exe',
    args: ['--strict'],
    timeout_secs: 10,
    enabled: true,
  };
  const type = (target: Element, id: string, value: string): void => {
    const el = byTestId<HTMLInputElement>(target, id);
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };

  it('adds one switched on, switches, orders and deletes only on the second press', async () => {
    const { app, backend } = await started(snapshot());
    vi.mocked(backend.hooks).mockResolvedValue({ hooks: [GUARD], lost: null });
    const { target } = render(SkillsScreen, { app });
    await settle();
    expect(byTestId(target, 'hook-for').textContent).toBe('before fs.write, at most 10 s');
    expect(byTestId(target, 'hook-command').textContent).toBe('C:/tools/check.exe --strict');
    click(byTestId(target, 'hook-add'));
    await settle();
    type(target, 'hook-name', 'Format');
    type(target, 'hook-tools', 'fs.write, fs.edit\nfs.patch\n');
    type(target, 'hook-program', ' C:/tools/fmt.exe ');
    type(target, 'hook-args', 'two words\n');
    type(target, 'hook-time', '30');
    await settle();
    click(byTestId(target, 'hook-save'));
    await settle();
    const fmt: SavedHook = {
      name: 'format',
      when: 'before',
      tools: ['fs.write', 'fs.edit', 'fs.patch'],
      folder: null,
      program: 'C:/tools/fmt.exe',
      args: ['two words'],
      timeout_secs: 30,
      enabled: true,
    };
    expect(backend.setHooks).toHaveBeenLastCalledWith([GUARD, fmt]);
    click(allByTestId<HTMLButtonElement>(target, 'hook-up')[1] as HTMLButtonElement);
    await settle();
    expect(backend.setHooks).toHaveBeenLastCalledWith([fmt, GUARD]);
    click(allByTestId<HTMLButtonElement>(target, 'hook-on')[0] as unknown as HTMLElement);
    await settle();
    expect(backend.setHooks).toHaveBeenLastCalledWith([{ ...fmt, enabled: false }, GUARD]);
    const calls = vi.mocked(backend.setHooks).mock.calls.length;
    click(allByTestId<HTMLButtonElement>(target, 'hook-delete')[0] as HTMLButtonElement);
    await settle();
    expect(backend.setHooks).toHaveBeenCalledTimes(calls);
    click(allByTestId<HTMLButtonElement>(target, 'hook-delete')[0] as HTMLButtonElement);
    await settle();
    expect(backend.setHooks).toHaveBeenLastCalledWith([GUARD]);
  });

  it('says when the list could not be read and goes on without it on a press', async () => {
    const { app, backend } = await started(snapshot());
    vi.mocked(backend.hooks).mockResolvedValue({ hooks: [], lost: 'C:/data/hooks.json' });
    const { target } = render(SkillsScreen, { app });
    await settle();
    expect(byTestId(target, 'hooks-lost').textContent).toContain('C:/data/hooks.json');
    expect(target.querySelector('[data-testid="hooks-empty"]')).toBeNull();
    click(byTestId(target, 'hooks-go-on'));
    await settle();
    expect(backend.setHooks).toHaveBeenLastCalledWith([]);
    expect(target.querySelector('[data-testid="hooks-lost"]')).toBeNull();
    expect(byTestId(target, 'hooks-empty').textContent).toBe('No hooks yet.');
  });

  it('shows why a hook was not saved and keeps the form', async () => {
    const { app, backend } = await started(snapshot());
    const { target } = render(SkillsScreen, { app });
    await settle();
    click(byTestId(target, 'hook-add'));
    await settle();
    type(target, 'hook-name', 'a');
    type(target, 'hook-tools', 'fs.write');
    type(target, 'hook-program', 'check');
    type(target, 'hook-time', '90');
    await settle();
    click(byTestId(target, 'hook-save'));
    await settle();
    expect(byTestId(target, 'hooks-error').textContent).toContain('from 1 to 60');
    expect(backend.setHooks).not.toHaveBeenCalled();
    vi.mocked(backend.setHooks).mockRejectedValue({ code: 'refused', message: 'Nothing was saved: the program must be a full path.' });
    type(target, 'hook-time', '5');
    await settle();
    click(byTestId(target, 'hook-save'));
    await settle();
    expect(byTestId(target, 'hooks-error').textContent).toContain('full path');
    expect(byTestId<HTMLInputElement>(target, 'hook-program').value).toBe('check');
  });
});

describe('the prompt library', () => {
  const LIST = [
    { name: 'review', text: 'Review it.' },
    { name: 'tests', text: 'Run the tests.' },
  ];
  const type = (el: HTMLInputElement | HTMLTextAreaElement, v: string): void => {
    el.value = v;
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const open = async (list = LIST) => {
    const s = await started();
    s.backend.prompts.mockResolvedValue(list);
    const { target } = render(SkillsScreen, { app: s.app });
    await settle();
    return { ...s, target };
  };

  it('adds a prompt, with the slash and capitals of its name put right', async () => {
    const { target, backend } = await open();
    click(byTestId(target, 'prompt-add'));
    await settle();
    type(byTestId<HTMLInputElement>(target, 'prompt-name'), '/Fix');
    type(byTestId<HTMLTextAreaElement>(target, 'prompt-text'), 'Fix this.\n');
    await settle();
    click(byTestId(target, 'prompt-save'));
    await settle();
    expect(backend.setPrompts).toHaveBeenLastCalledWith([...LIST, { name: 'fix', text: 'Fix this.' }]);
    expect(allByTestId(target, 'prompt-row')).toHaveLength(3);
    expect(target.querySelector('[data-testid="prompt-form"]')).toBeNull();
  });

  it('changes a prompt in its place, and keeps the form when saving fails', async () => {
    const { target, backend } = await open();
    click(allByTestId(target, 'prompt-edit')[0] as Element);
    await settle();
    expect(byTestId<HTMLInputElement>(target, 'prompt-name').value).toBe('review');
    type(byTestId<HTMLInputElement>(target, 'prompt-name'), 'tests');
    await settle();
    backend.setPrompts.mockRejectedValueOnce(fail('Two prompts are named tests.'));
    click(byTestId(target, 'prompt-save'));
    await settle();
    expect(byTestId(target, 'prompts-error').textContent).toContain('Two prompts are named tests.');
    type(byTestId<HTMLInputElement>(target, 'prompt-name'), 'check');
    await settle();
    click(byTestId(target, 'prompt-save'));
    await settle();
    expect(backend.setPrompts).toHaveBeenLastCalledWith([{ name: 'check', text: 'Review it.' }, LIST[1]]);
  });

  it('deletes only on the second press', async () => {
    const { target, backend } = await open();
    click(allByTestId(target, 'prompt-delete')[0] as Element);
    await settle();
    expect(backend.setPrompts).not.toHaveBeenCalled();
    click(allByTestId(target, 'prompt-delete')[0] as Element);
    await settle();
    expect(backend.setPrompts).toHaveBeenLastCalledWith([LIST[1]]);
  });

  it('cannot be changed while the prompts could not be read', async () => {
    const { app, backend } = await started();
    backend.prompts.mockRejectedValue(fail('Galamay is not running.'));
    const { target } = render(SkillsScreen, { app });
    await settle();
    expect(byTestId(target, 'prompts-load-error').textContent).toContain('Galamay is not running.');
    expect(byTestId<HTMLButtonElement>(target, 'prompt-add').disabled).toBe(true);
  });
});
