<script lang="ts">
  // Settings, Advanced: what most people never open, in closed groups. Each
  // group's line says what in it is not as it was shipped: the AI's programs
  // (kept by the engine in process-settings.json), results and attachments,
  // instruction files and notes, the tool server for other programs, and the
  // control server.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ProcessSettings } from '../lib/types.ts';
  import Fold from './Fold.svelte';
  import SiteSizes from './SiteSizes.svelte';
  import InstructionFiles from './InstructionFiles.svelte';
  import ToolServerBlock from './ToolServerBlock.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import { refocus } from '../lib/focus.ts';
  import { CONTROL_MODE_WORDS, CONTROL_WORDS } from '../lib/text.ts';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  /** The engine's longest wait when nothing else was chosen (procs.rs, DEFAULT_MAX_WAIT_SECS). */
  const DEFAULT_WAIT = 600;

  // A box shows what was saved: when saving fails it goes back.
  async function toggle(
    e: Event,
    set: (on: boolean) => ReturnType<AppState['setStartInTray']>,
    saved: () => boolean,
    failed: (message: string | null) => void,
  ): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    failed(null);
    const r = await set(box.checked);
    box.checked = saved();
    if (!r.ok) failed(r.error.message);
  }

  // The AI's programs.
  let procError = $state<string | null>(null);
  let procNote = $state<string | null>(null);
  let clearing = $state(false);
  let clearButton = $state<HTMLButtonElement | null>(null);
  const procBusy = $derived(app.busy.has('process-settings'));
  const ps = $derived(app.processSettings);
  let waitText = $state('');
  $effect(() => {
    if (ps) waitText = String(ps.max_wait_secs);
  });

  async function setProc(change: Partial<ProcessSettings>): Promise<void> {
    procError = null;
    procNote = null;
    const r = await app.setProcessSettings(change);
    if (!r.ok) procError = r.error.message;
  }

  async function setWait(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const n = Number(waitText);
    if (!Number.isInteger(n) || n < 60 || n > 3600) {
      procError = tr('The longest wait is a whole number of seconds from 60 to 3,600.');
      return;
    }
    await setProc({ max_wait_secs: n });
    if (!procError) procNote = tr('A command in the foreground can now wait up to {seconds} seconds.', { seconds: n });
  }

  async function clearLogs(): Promise<void> {
    const r = await app.clearProcessLogs();
    clearing = false;
    refocus(() => clearButton);
    if (r.ok) {
      procError = null;
      procNote = trn(r.files, '{n} log file was deleted.', '{n} log files were deleted.');
    } else {
      procError = r.error.message;
    }
  }

  // Attachments, and the notes of folders.
  let attachError = $state<string | null>(null);
  let notesError = $state<string | null>(null);
  /** Whether the user wrote instructions of their own; the block says so once it has read them. */
  let own = $state(false);
  function written(has: boolean): void {
    own = has;
  }

  // The control server, and whether a program may send messages into chats. Both ask first when turned on.
  const control = $derived(app.control);
  const controlBusy = $derived(app.busy.has('control'));
  let controlError = $state<string | null>(null);
  let controlNote = $state<string | null>(null);
  let controlAsk = $state<'on' | 'send' | null>(null);
  let controlBox = $state<HTMLInputElement | null>(null);
  let sendBox = $state<HTMLInputElement | null>(null);
  let tokenShown = $state(false);
  /** The token hidden: the same number of dots whatever the token is. */
  const DOTS = '\u2022'.repeat(24);

  function changeControl(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    controlError = null;
    controlNote = null;
    if (box.checked) {
      box.checked = false;
      controlAsk = 'on';
      return;
    }
    void turnControlOff(box);
  }

  async function turnControlOff(box: HTMLInputElement): Promise<void> {
    const hadSending = control?.allow_send === true;
    const r = await app.setControlSettings({ enabled: false, allow_send: false });
    box.checked = control?.enabled ?? false;
    if (r.ok) {
      tokenShown = false;
      controlNote = hadSending ? CONTROL_WORDS.turnedOffSending : CONTROL_WORDS.turnedOff;
    } else {
      controlError = r.error.message;
    }
  }

  async function turnControlOn(): Promise<void> {
    const r = await app.setControlSettings({ enabled: true, allow_send: false });
    controlAsk = null;
    tokenShown = false;
    controlError = r.ok ? null : r.error.message;
    refocus(() => controlBox);
  }

  function changeSend(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    controlError = null;
    controlNote = null;
    if (box.checked) {
      box.checked = false;
      controlAsk = 'send';
      return;
    }
    void toggle(e, (on) => app.setControlSettings({ allow_send: on }), () => app.control?.allow_send ?? false, (m) => (controlError = m));
  }

  async function allowSending(): Promise<void> {
    const r = await app.setControlSettings({ allow_send: true });
    controlAsk = null;
    controlError = r.ok ? null : r.error.message;
    refocus(() => sendBox);
  }

  const programNotes = $derived([
    ps?.on_quit === 'leave_running' && tr('Left running after quit'),
    ps !== null && ps.max_wait_secs !== DEFAULT_WAIT && tr('Longest wait {n} s', { n: ps.max_wait_secs }),
    ps?.log_retention === 'forever' && tr('Logs kept until cleared'),
    ps?.local_time === 'off' && tr('Local time not told'),
  ]);
  const sized = $derived(app.siteSizes.filter((s) => s.changed).length);
  const resultNotes = $derived([
    app.attachmentSettings?.long_results_as_file === true && tr('Long results as a file'),
    app.attachmentSettings?.ai_attachments === false && tr('The AI cannot attach files'),
    sized > 0 && trn(sized, '{n} site with its own size', '{n} sites with their own size'),
  ]);
  const instructionNotes = $derived([
    app.workstyleSettings?.project_instructions === false && tr('Instruction files off'),
    app.safetySettings?.notes_in_new_chats === false && tr('Folder notes not sent'),
    own && tr('Your own instructions'),
  ]);
  const server = $derived(app.toolServer);
  const connected = $derived(server?.programs.length ?? 0);
  const serverNotes = $derived([
    server?.enabled === true && (server.problem ? tr('Not running') : tr('On')),
    connected > 0 && trn(connected, '{n} program connected', '{n} programs connected'),
  ]);
  const controlNotes = $derived([
    control?.enabled === true && tr('On'),
    control?.allow_send === true && tr('May write into chats'),
    control?.allow_mode_switch === false && tr('Cannot switch Gemini'),
  ]);
</script>

<div class="folds">
  <Fold title={tr('Programs of the AI')} notes={programNotes} testid="fold-programs">
    <fieldset class="choices" disabled={procBusy || !ps} data-testid="commands-settings">
      <legend class="visually-hidden">{tr('Programs of the AI')}</legend>
      {#if !ps}<p class="muted sm">{tr("These can be changed while Galamay's engine runs.")}</p>{/if}
      <p class="strong">{tr('When Galamay quits')}</p>
      <label class="choice">
        <input type="radio" name="on-quit" data-testid="on-quit-stop" checked={ps?.on_quit !== 'leave_running'} onchange={() => void setProc({ on_quit: 'stop' })} />
        <span class="strong">{tr("Stop the AI's processes")}</span>
      </label>
      <label class="choice">
        <input type="radio" name="on-quit" data-testid="on-quit-leave" checked={ps?.on_quit === 'leave_running'} onchange={() => void setProc({ on_quit: 'leave_running' })} />
        <span
          ><span class="strong">{tr('Leave background processes running')}</span>
          <span class="muted sm">{tr("Galamay can then no longer stop, watch or show them; only your system's task manager can.")}</span></span
        >
      </label>
      <p class="strong">{tr('Local time in results')}</p>
      <label class="choice">
        <input type="radio" name="local-time" data-testid="local-time-on" checked={ps?.local_time !== 'off'} onchange={() => void setProc({ local_time: 'while_commands_on' })} />
        <span><span class="strong">{tr('While commands are on')}</span> <span class="muted sm">{tr('The AI is told your local time and time zone.')}</span></span>
      </label>
      <label class="choice">
        <input type="radio" name="local-time" data-testid="local-time-off" checked={ps?.local_time === 'off'} onchange={() => void setProc({ local_time: 'off' })} />
        <span class="strong">{tr('Never')}</span>
      </label>
      <p class="strong">{tr('Process logs')}</p>
      <label class="choice">
        <input type="radio" name="logs" data-testid="logs-seven-days" checked={ps?.log_retention !== 'forever'} onchange={() => void setProc({ log_retention: 'seven_days' })} />
        <span class="strong">{tr('Keep for 7 days')}</span>
      </label>
      <label class="choice">
        <input type="radio" name="logs" data-testid="logs-forever" checked={ps?.log_retention === 'forever'} onchange={() => void setProc({ log_retention: 'forever' })} />
        <span><span class="strong">{tr('Keep until cleared')}</span> <span class="muted sm">{tr('Size limits still apply.')}</span></span>
      </label>
    </fieldset>
    {#if ps}
      {#if clearing}
        <Confirm
          question={tr('Delete the logs of every process that is not running?')}
          confirmLabel={tr('Delete the logs')}
          busy={app.busy.has('clear-logs')}
          testid="clear-logs-confirm"
          onconfirm={() => void clearLogs()}
          oncancel={() => {
            clearing = false;
            refocus(() => clearButton);
          }}
        >
          {tr('Their output can then no longer be read, here or by the AI.')}
        </Confirm>
      {:else}
        <div>
          <button type="button" class="btn btn-outline" data-testid="clear-logs" bind:this={clearButton} onclick={() => (clearing = true)}>{tr('Clear the logs now')}</button>
        </div>
      {/if}
      <form class="wait sm" novalidate onsubmit={(e) => void setWait(e)}>
        <label
          ><Tr text={'<b>Longest wait for a command</b> {field} seconds'}>
            {#snippet b(words)}<span class="strong">{words}</span>{/snippet}
            {#snippet field()}<input type="number" min="60" max="3600" step="1" bind:value={waitText} data-testid="max-wait" disabled={procBusy} />{/snippet}
          </Tr></label
        >
        <button type="submit" class="text-btn" data-testid="max-wait-save" disabled={procBusy}>{tr('Save')}</button>
        <span class="muted">{tr('From 60 to 3,600, before the AI gets the result of a command that still runs.')}</span>
      </form>
    {/if}
    {#if procError}<Alert kind="failed" text={say(procError)} ondismiss={() => (procError = null)} testid="commands-settings-error" />{/if}
    {#if procNote && !procError}<Alert kind="done" text={say(procNote)} ondismiss={() => (procNote = null)} testid="commands-settings-note" />{/if}
  </Fold>

  <Fold title={tr('Results and attachments')} notes={resultNotes} testid="fold-results">
    <fieldset class="boxes" disabled={app.busy.has('attachments') || !app.attachmentSettings} data-testid="attachment-settings">
      <legend class="visually-hidden">{tr('Attachments')}</legend>
      <label class="box">
        <input
          type="checkbox"
          data-testid="long-results-as-file"
          checked={app.attachmentSettings?.long_results_as_file ?? false}
          onchange={(e) => void toggle(e, (on) => app.setAttachmentSettings({ long_results_as_file: on }), () => app.attachmentSettings?.long_results_as_file ?? false, (m) => (attachError = m))}
        />
        <span>
          <span class="strong">{tr('Send long results as an attached text file')}</span>
          <span class="muted sm">{tr("Attachments may count against the chat site's upload limits.")}</span>
        </span>
      </label>
      <label class="box">
        <input
          type="checkbox"
          data-testid="ai-attachments"
          checked={app.attachmentSettings?.ai_attachments ?? true}
          onchange={(e) => void toggle(e, (on) => app.setAttachmentSettings({ ai_attachments: on }), () => app.attachmentSettings?.ai_attachments ?? true, (m) => (attachError = m))}
        />
        <span>
          <span class="strong">{tr('Let the AI attach files to the chat')}</span>
          <span class="muted sm">{tr("Only files that a tool returned. Attachments may count against the chat site's upload limits.")}</span>
        </span>
      </label>
    </fieldset>
    {#if attachError}<Alert kind="failed" text={say(attachError)} ondismiss={() => (attachError = null)} testid="attach-error" />{/if}
    <SiteSizes {app} />
  </Fold>

  <Fold title={tr('Instruction files and notes')} notes={instructionNotes} testid="fold-instructions">
    <InstructionFiles {app} onown={written} />
    <fieldset class="boxes" disabled={app.busy.has('safety') || !app.safetySettings} data-testid="notes-settings">
      <legend class="strong">{tr('Folder notes')}</legend>
      <label class="box">
        <input
          type="checkbox"
          data-testid="notes-in-new-chats"
          checked={app.safetySettings?.notes_in_new_chats ?? true}
          onchange={(e) => void toggle(e, (on) => app.setSafetySettings({ notes_in_new_chats: on }), () => app.safetySettings?.notes_in_new_chats ?? true, (m) => (notesError = m))}
        />
        <span>
          <span class="strong">{tr('Show my notes to the AI at the start of a new chat')}</span>
          <span class="muted sm" data-testid="notes-in-new-chats-help">{tr('Put once into a new chat, marked as your notes. Off, the AI reads them when it asks.')}</span>
        </span>
      </label>
    </fieldset>
    {#if notesError}<Alert kind="failed" text={say(notesError)} ondismiss={() => (notesError = null)} testid="notes-error" />{/if}
  </Fold>

  <Fold title={tr('Other programs may use Galamay')} notes={serverNotes} testid="fold-programs-server">
    <ToolServerBlock {app} />
  </Fold>

  <Fold title={tr('Control server')} notes={controlNotes} testid="fold-control">
    <fieldset class="boxes" data-testid="control-settings">
      <legend class="visually-hidden">{tr('Control server')}</legend>
      <label class="box">
        <input
          type="checkbox"
          data-testid="control-server"
          bind:this={controlBox}
          checked={control?.enabled ?? false}
          disabled={controlBusy || !control || controlAsk !== null}
          onchange={changeControl}
        />
        <span>
          <span class="strong">{CONTROL_WORDS.label}</span>
          <span class="muted sm" data-testid="control-server-help">{CONTROL_WORDS.help}</span>
        </span>
      </label>
      {#if control?.enabled && control.endpoint}
        {@const endpoint = control.endpoint}
        <dl class="facts endpoint" data-testid="control-endpoint">
          <div>
            <dt class="muted">{CONTROL_WORDS.address}</dt>
            <dd>
              <span class="mono untrusted-path" data-testid="control-address">{endpoint.url}</span>
              <CopyButton text={endpoint.url} what={tr("Copy the control server's address")} testid="control-address-copy" />
            </dd>
          </div>
          <div>
            <dt class="muted">{CONTROL_WORDS.token}</dt>
            <dd>
              <span class="mono" data-testid="control-token">{tokenShown ? endpoint.token : DOTS}</span>
              <button type="button" class="text-btn sm" data-testid="control-token-toggle" aria-pressed={tokenShown} onclick={() => (tokenShown = !tokenShown)}
                >{tokenShown ? tr('Hide') : tr('Show')}</button
              >
              <CopyButton text={endpoint.token} what={tr("Copy the control server's token")} testid="control-token-copy" />
            </dd>
          </div>
        </dl>
        <p class="muted sm" data-testid="control-token-note">{CONTROL_WORDS.tokenChanges}</p>
      {/if}
      <label class="box">
        <input
          type="checkbox"
          data-testid="control-send"
          bind:this={sendBox}
          checked={control?.allow_send ?? false}
          disabled={controlBusy || !control?.enabled || controlAsk !== null}
          onchange={changeSend}
        />
        <span>
          <span class="strong">{CONTROL_WORDS.sendLabel}</span>
          <span class="muted sm" data-testid="control-send-help">{CONTROL_WORDS.sendHelp}</span>
        </span>
      </label>
      <label class="box">
        <input
          type="checkbox"
          data-testid="control-mode-switch"
          checked={control?.allow_mode_switch ?? true}
          disabled={controlBusy || !control?.enabled || controlAsk !== null}
          onchange={(e) => void toggle(e, (on) => app.setControlSettings({ allow_mode_switch: on }), () => app.control?.allow_mode_switch ?? true, (m) => (controlError = m))}
        />
        <span>
          <span class="strong">{CONTROL_MODE_WORDS.label}</span>
          <span class="muted sm" data-testid="control-mode-switch-help">{CONTROL_MODE_WORDS.help}</span>
        </span>
      </label>
    </fieldset>
    {#if controlAsk === 'on'}
      <Confirm
        question={CONTROL_WORDS.onQuestion}
        confirmLabel={CONTROL_WORDS.onConfirm}
        busy={controlBusy}
        testid="control-on-confirm"
        onconfirm={() => void turnControlOn()}
        oncancel={() => {
          controlAsk = null;
          refocus(() => controlBox);
        }}
      >
        {CONTROL_WORDS.onDetail}
      </Confirm>
    {:else if controlAsk === 'send'}
      <Confirm
        question={CONTROL_WORDS.sendQuestion}
        confirmLabel={CONTROL_WORDS.sendConfirm}
        busy={controlBusy}
        testid="control-send-confirm"
        onconfirm={() => void allowSending()}
        oncancel={() => {
          controlAsk = null;
          refocus(() => sendBox);
        }}
      >
        {CONTROL_WORDS.sendDetail}
      </Confirm>
    {/if}
    {#if controlError}<Alert kind="failed" text={say(controlError)} ondismiss={() => (controlError = null)} testid="control-error" />{/if}
    {#if controlNote && !controlError}<Alert kind="note" text={controlNote} ondismiss={() => (controlNote = null)} testid="control-note" />{/if}
  </Fold>
</div>

<style>
  .folds {
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
    max-width: 760px;
  }

  .wait {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
  }

  .wait input {
    width: 6rem;
  }

  .endpoint dd {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
  }
</style>
