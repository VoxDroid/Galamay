/**
 * Commands (protocol section 6, "Commands"): the approval of a `proc.run`
 * call, its card while it runs, and the processes strip of the chat.
 */
import { test, expect, pair, openChat, openPanel, readChanges } from './fixtures.ts';

const LINE = 'C:\\WINDOWS\\system32\\cmd.exe /e:ON /v:OFF /d /c ""C:\\Program Files\\nodejs\\npm.cmd" run dev"';

const RUN = {
  call_id: 'r1',
  tool: 'proc.run',
  summary: 'Run npm.cmd run dev in the background in C:/Users/me/Projects/site',
  risk: 'run',
  reversible: false,
  reason: 'Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay. Running one needs your approval every time.',
  effects: [{ op: 'run', path: 'C:/Users/me/Projects/site' }],
  command: {
    program: 'C:/Program Files/nodejs/npm.cmd',
    // An argument with a direction-changing character: shown as a marked escape, never acted on.
    args: ['run', 'dev\u202Etxt.exe'],
    line: LINE,
    background: true,
    wait_secs: 5,
    at_limit: 'background',
    limit_secs: 3600,
  },
};

test.describe('commands', () => {
  test('a command approval shows the program, every argument and the line in full, offers no "for this task", and is held to run', async ({ context, extensionId, engine }) => {
    engine.pathStyle = 'windows';
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'k1', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 'k1', cards: [{ id: 'k1:1:r1', call_id: 'r1', tool: 'proc.run', summary: RUN.summary, status: 'needs_approval', reversible: false }] });
    engine.send({ type: 'approval', tab, task: 'k1', calls: [RUN] });

    const cmd = panel.getByTestId('approval-command');
    await expect(cmd).toContainText('Run a command.');
    await expect(panel.getByTestId('command-warning')).toHaveText('Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay.');
    await expect(panel.getByTestId('command-program')).toHaveText('C:/Program Files/nodejs/npm.cmd');
    await expect(panel.getByTestId('command-arg')).toHaveCount(2);
    await expect(panel.getByTestId('command-arg').nth(1)).toContainText('\\u{202E}');
    await expect(panel.getByTestId('command-arg').nth(1)).not.toContainText('\u202E');
    await expect(panel.getByTestId('command-line')).toHaveText(LINE);
    await expect(panel.getByTestId('command-folder')).toHaveText('C:\\Users\\me\\Projects\\site');
    await expect(panel.getByTestId('command-how')).toHaveText(
      'It runs in the background. Galamay waits 5 s before the AI hears from it. It is stopped after 1 h 0 min if it is still running.',
    );
    await expect(panel.getByTestId('remember-task')).toHaveCount(0);

    // Locked until read, then held: a click alone runs nothing.
    await expect(panel.getByTestId('locked-hint')).toBeAttached();
    await readChanges(panel);
    const allow = panel.getByTestId('allow-call');
    await expect(allow).toHaveAttribute('data-hold', 'true');
    await expect(allow).toContainText('Hold to run command');
    await allow.click();
    await panel.waitForTimeout(800);
    expect(engine.all('decision')).toHaveLength(0);
    await allow.click({ delay: 800 });
    const d = await engine.waitFor('decision');
    expect(d).toMatchObject({ task: 'k1', allow: true, remember: 'once' });
    expect(d.calls.map((c) => c.call_id)).toEqual(['r1']);

    // While it runs its card says so; the app's words for how it went follow.
    engine.send({ type: 'task_state', tab, task: 'k1', state: 'running' });
    engine.send({ type: 'cards', tab, task: 'k1', cards: [{ id: 'k1:1:r1', call_id: 'r1', tool: 'proc.run', summary: RUN.summary, status: 'running', reversible: false }] });
    const card = panel.locator('[data-card-id="k1:1:r1"]');
    await expect(card).toHaveAttribute('data-status', 'running');
    engine.send({
      type: 'cards',
      tab,
      task: 'k1',
      cards: [{ id: 'k1:1:r1', call_id: 'r1', tool: 'proc.run', summary: RUN.summary, status: 'done', reversible: false, detail: { kind: 'text', text: 'Running in the background as p3.' } }],
    });
    await expect(card).toContainText('Running in the background as p3.');
  });

  test('the processes strip lists the chat\'s commands, their state and a time that goes on; a running one has Stop', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const chat = (await engine.waitFor('chat_ready', (m) => m.tab === tab)).chat;
    engine.send({
      type: 'processes',
      tab,
      chat,
      list: [
        { id: 'p3', command: 'npm.cmd run dev', running: true, state: 'running', started_at: Date.now() - 5000, running_ms: 5000 },
        { id: 'p1', command: 'cargo.exe test', running: false, state: 'exited with code 0', started_at: Date.now() - 60_000, running_ms: 41_200 },
      ],
    });
    const strip = panel.getByTestId('processes');
    await expect(strip.getByTestId('process')).toHaveCount(2);
    const p3 = strip.locator('[data-id="p3"]');
    await expect(p3).toContainText('npm.cmd run dev');
    await expect(p3.getByTestId('process-state')).toHaveText('running');
    await expect(strip.locator('[data-id="p1"]').getByTestId('process-state')).toHaveText('exited with code 0');
    await expect(strip.locator('[data-id="p1"]').getByTestId('process-time')).toHaveText('41 s');
    // The running one's time goes on between the app's updates.
    const first = Number(/(\d+) s/.exec((await p3.getByTestId('process-time').textContent()) ?? '')?.[1]);
    await expect.poll(async () => Number(/(\d+) s/.exec((await p3.getByTestId('process-time').textContent()) ?? '')?.[1]), { timeout: 5000 }).toBeGreaterThan(first);
    // Stop only on the running one; the ended one is folded away.
    await expect(strip.getByTestId('process-stop')).toHaveCount(1);
    await p3.getByTestId('process-stop').click();
    expect((await engine.waitFor('stop_process', (m) => m.tab === tab)).process).toBe('p3');
    // The newest list for the chat replaces it.
    engine.send({ type: 'processes', tab, chat, list: [] });
    await expect(panel.getByTestId('processes')).toHaveCount(0);
  });
});
