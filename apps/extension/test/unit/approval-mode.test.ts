// @vitest-environment jsdom
/**
 * The app's approval mode in the extension (docs/protocol.md section 7,
 * "Approval modes"): the messages, the panel's row that can only step the
 * mode down, the cards of calls the mode let through, the request the panel
 * shows while the mode decides calls, and the words for late answers.
 */
import { describe, expect, it } from "vitest";
import { render } from "./render-body.ts";
import {
  validateEngineMessage,
  validateExtensionMessage,
} from "../../src/shared/validate.ts";
import {
  APPROVAL_MODES,
  type CallPreview,
  type Card,
} from "../../src/shared/protocol.ts";
import { limitsWords } from "../../src/ui/lib/text.ts";
import { mayLowerMode, parsePanelMessage } from "../../src/shared/internal.ts";
import {
  NOT_WAITING_WORDS,
  modeErrorWords,
  taskErrorWords,
} from "../../src/shared/app-error-words.ts";
import {
  EVERY_MODE_WORDS,
  MODE_WORDS,
  TASK_REMEMBER_WORDS,
  allowedByModeText,
} from "../../src/shared/approval-modes.ts";
import {
  applyApproval,
  applyCards,
  decisionParts,
  emptyState,
} from "../../src/background/state.ts";
import {
  canRememberForTask,
  isFolderMove,
  needsHold,
} from "../../src/ui/lib/text.ts";
import ApprovalModeRow from "../../src/ui/components/ApprovalModeRow.svelte";
import CardItem from "../../src/ui/components/CardItem.svelte";
import TaskPanel from "../../src/ui/components/TaskPanel.svelte";

const plain = (html: string): string =>
  html
    .replace(/<!--[^>]*-->/g, "")
    .replace(/<[^>]+>/g, "")
    .replace(/\s+/g, " ");

describe("the messages", () => {
  it("the extension asks for a mode by name; the app names the mode, with re only as an answer", () => {
    expect(
      validateExtensionMessage({
        v: 3,
        type: "set_mode",
        id: "x1",
        mode: "manual",
      }).ok,
    ).toBe(true);
    expect(
      validateExtensionMessage({
        v: 3,
        type: "set_mode",
        id: "x1",
        mode: "Manual",
      }).ok,
    ).toBe(false);
    expect(
      validateEngineMessage({ v: 3, type: "mode", id: "e1", mode: "bypass" }),
    ).toMatchObject({ ok: true, value: { mode: "bypass" } });
    expect(
      validateEngineMessage({
        v: 3,
        type: "mode",
        id: "e1",
        re: "x1",
        mode: "auto",
      }),
    ).toMatchObject({ ok: true, value: { re: "x1" } });
    expect(validateEngineMessage({ v: 3, type: "mode", id: "e1" }).ok).toBe(
      false,
    );
  });

  it("a card names the mode that let its call through, never manual", () => {
    const card = {
      id: "t:1:c1",
      call_id: "c1",
      tool: "fs.write",
      summary: "s",
      status: "done",
      reversible: true,
    };
    const cards = (extra: Record<string, unknown>) => ({
      v: 3,
      type: "cards",
      id: "e1",
      tab: 1,
      task: "t",
      cards: [{ ...card, ...extra }],
    });
    for (const m of ["accept_edits", "auto", "bypass"])
      expect(validateEngineMessage(cards({ allowed_by_mode: m })).ok).toBe(
        true,
      );
    for (const m of ["manual", "everything", true])
      expect(validateEngineMessage(cards({ allowed_by_mode: m })).ok).toBe(
        false,
      );
  });

  it("the panel asks the background for a mode by name only", () => {
    expect(parsePanelMessage({ k: "set_mode", mode: "manual" })).toEqual({
      k: "set_mode",
      mode: "manual",
    });
    expect(parsePanelMessage({ k: "set_mode", mode: "everything" })).toBeNull();
    expect(parsePanelMessage({ k: "set_mode" })).toBeNull();
  });
});

describe("only stepping down", () => {
  it("a mode below the one in force, toward manual; never the same, a higher one, or while not known", () => {
    expect(mayLowerMode("bypass", "manual")).toBe(true);
    expect(mayLowerMode("auto", "accept_edits")).toBe(true);
    expect(mayLowerMode("auto", "auto")).toBe(false);
    expect(mayLowerMode("accept_edits", "auto")).toBe(false);
    expect(mayLowerMode("manual", "manual")).toBe(false);
    expect(mayLowerMode(null, "manual")).toBe(false);
  });

  it("a refusal says plainly that only the app asks less, and which mode is still in force", () => {
    expect(modeErrorWords("mode_refused", "accept_edits")).toBe(
      "Only the Galamay app can turn on a mode that asks less. The mode is still Accept edits.",
    );
    expect(modeErrorWords("busy", "auto")).toContain("The mode is still Auto.");
    expect(modeErrorWords("bad_message", null)).toContain(
      "The mode did not change.",
    );
    for (const code of ["mode_refused", "busy", "internal"])
      expect(modeErrorWords(code, "manual")).not.toMatch(/_/);
  });

  it("a late answer says it was decided in the app or by the mode, and not that nothing changed", () => {
    expect(taskErrorWords("decision", "not_waiting")).toBe(NOT_WAITING_WORDS);
    expect(NOT_WAITING_WORDS).toContain("approval mode");
    expect(NOT_WAITING_WORDS).not.toContain("Nothing was changed");
  });
});

describe("the row in the side panel", () => {
  const row = (
    mode: (typeof APPROVAL_MODES)[number] | null,
    extra: Partial<{
      pending: boolean;
      note: string | null;
      canChange: boolean;
    }> = {},
  ): string =>
    render(ApprovalModeRow, {
      props: {
        mode,
        pending: false,
        note: null,
        canChange: true,
        onlower: () => undefined,
        ...extra,
      },
    }).body;

  it("says the mode is not known until the app names it, and offers nothing", () => {
    const html = row(null);
    expect(html).toContain('data-mode="unknown"');
    expect(plain(html)).toContain("Approval mode: not known yet");
    expect(html).not.toContain("mode-lower-");
  });

  it("names each mode by its plain label with one line saying what it lets through", () => {
    for (const mode of APPROVAL_MODES) {
      const html = row(mode);
      expect(plain(html)).toContain(`Approval mode: ${MODE_WORDS[mode].name}`);
      expect(plain(html)).toContain(plain(MODE_WORDS[mode].line));
      expect(plain(html)).toContain(EVERY_MODE_WORDS);
    }
    expect(MODE_WORDS.manual.line).toBe(
      "Asks before every change and every command.",
    );
    expect(MODE_WORDS.accept_edits.line).toContain(
      "copying or moving a single file without replacing one",
    );
    expect(MODE_WORDS.bypass.line).toBe(
      "Nothing asks, commands included, except the clipboard and screenshots. Blocked folders stay blocked, file changes can be undone, commands cannot. Galamay goes back to Manual when it restarts.",
    );
    expect(MODE_WORDS.accept_edits.line).toBe(
      "New files and folders, and copying or moving a single file without replacing one, go ahead without asking. Replacing a file goes ahead without asking until the AI has read a file's content in this task. Deleting and moving a folder always ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands always ask.",
    );
    expect(MODE_WORDS.auto.line).toBe(
      "Creating, copying or moving a single file, and replacing a file go ahead without asking. Deleting and moving a folder go ahead without asking until the AI has read a file's content in this task; then they ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands ask, unless one of your rules allows them.",
    );
    expect(EVERY_MODE_WORDS).toBe(
      "In every mode, file changes happen only inside folders you granted and can still be undone. Commands run only in folders where you turned them on, are not limited to your granted folders, and cannot be undone.",
    );
  });

  it("offers only the modes below the one in force; raising is done in the app", () => {
    expect(row("manual")).not.toContain("mode-lower-");
    expect(row("auto").match(/data-testid="mode-lower-[a-z_]+"/g)).toEqual([
      'data-testid="mode-lower-manual"',
      'data-testid="mode-lower-accept_edits"',
    ]);
    expect(
      row("bypass").match(/data-testid="mode-lower-[a-z_]+"/g),
    ).toHaveLength(3);
    expect(plain(row("manual"))).toContain(
      "To let Galamay ask less, change the approval mode in the Galamay app.",
    );
    expect(plain(row("auto"))).toContain("Switch to Manual");
  });

  it("a standing warning while Bypass is on, a quieter one for Auto, none otherwise", () => {
    expect(row("bypass")).toMatch(
      /<div(?=[^>]*data-level="bypass")(?=[^>]*data-testid="mode-warning")/,
    );
    expect(plain(row("bypass"))).toContain("Bypass is on.");
    expect(row("auto")).toMatch(/<div(?=[^>]*data-level="auto")(?=[^>]*data-testid="mode-warning")/);
    expect(row("accept_edits")).not.toContain("mode-warning");
    expect(row("manual")).not.toContain("mode-warning");
  });

  it("the buttons wait for the app: not before its word is trusted, not while a change is on its way", () => {
    const lowerButton = (html: string): string =>
      /<button[^>]*data-testid="mode-lower-manual"[^>]*>/.exec(html)?.[0] ?? "";
    expect(lowerButton(row("auto", { canChange: false }))).toContain(
      "disabled",
    );
    expect(lowerButton(row("auto"))).not.toContain("disabled");
    const pending = row("auto", { pending: true });
    expect(lowerButton(pending)).toContain("disabled");
    expect(pending).toContain('data-testid="mode-pending"');
    expect(
      plain(
        row("accept_edits", {
          note: "Only the Galamay app can turn on a mode that asks less. The mode is still Accept edits.",
        }),
      ),
    ).toContain("The mode is still Accept edits.");
  });
});

describe("cards of calls the mode let through", () => {
  const card: Card = {
    id: "t:4:c1",
    call_id: "c1",
    tool: "fs.write",
    summary: "Create notes.md",
    status: "done",
    reversible: true,
    allowed_by_mode: "accept_edits",
  };

  it("say so in plain words, once", () => {
    const withoutMode: Card = {
      id: card.id,
      call_id: card.call_id,
      tool: card.tool,
      summary: card.summary,
      status: card.status,
      reversible: card.reversible,
    };
    const html = render(CardItem, { props: { card } }).body;
    expect(plain(html)).toContain(
      "Allowed without asking: the approval mode is Accept edits.",
    );
    expect(allowedByModeText("bypass")).toBe(
      "Allowed without asking: the approval mode is Bypass.",
    );
    const withDetail = render(CardItem, {
      props: {
        card: {
          ...card,
          detail: {
            kind: "text",
            text: "Allowed without asking: the approval mode is Accept edits.",
          },
        },
      },
    }).body;
    expect(plain(withDetail).split("Allowed without asking").length - 1).toBe(
      1,
    );
    expect(
      render(CardItem, { props: { card: withoutMode } }).body,
    ).not.toContain("card-by-mode");
  });
});

describe("a request the mode decides while it waits", () => {
  const preview = (id: string): CallPreview => ({
    call_id: id,
    tool: "fs.write",
    summary: "s",
    risk: "write",
    reversible: true,
    reason: "r",
    effects: [{ op: "write", path: `C:/${id}.txt` }],
    preview: id.padEnd(43, "P"),
  });
  const card = (
    id: string,
    status: Card["status"],
    step = 1,
    extra: Partial<Card> = {},
  ): Card => ({
    id: `t:${step}:${id}`,
    call_id: id,
    tool: "fs.write",
    summary: "s",
    status,
    reversible: true,
    ...extra,
  });
  function waiting() {
    const s = emptyState();
    applyCards(
      s,
      {
        v: 3,
        id: "e1",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [card("c1", "needs_approval"), card("c2", "needs_approval")],
      },
      1,
      "S",
    );
    applyApproval(
      s,
      {
        v: 3,
        id: "e2",
        type: "approval",
        tab: 1,
        task: "t",
        calls: [preview("c1"), preview("c2")],
      },
      1,
      "S",
    );
    return s;
  }

  it("the calls it allowed leave the request at once, with no answer and no buttons left for them", () => {
    const s = waiting();
    const t = s.tasks["t"];
    if (!t?.approval) throw new Error("no request");
    t.approval.sent["c1"] = "deny";
    applyCards(
      s,
      {
        v: 3,
        id: "e3",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [card("c1", "waiting", 1, { allowed_by_mode: "auto" })],
      },
      2,
      "S",
    );
    expect(t.approval.calls.map((c) => c.call_id)).toEqual(["c2"]);
    expect(t.approval.sent).toEqual({});
    applyCards(
      s,
      {
        v: 3,
        id: "e4",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [card("c2", "waiting", 1, { allowed_by_mode: "auto" })],
      },
      3,
      "S",
    );
    expect(t.approval).toBeNull();
  });

  it("lowered: mode, then cards (taken back without the mode, kept naming the new one), then the request with the calls taken back", () => {
    const s = emptyState();
    // In auto, c1 and c2 were let through; c3 waits for the user.
    applyCards(
      s,
      {
        v: 3,
        id: "e1",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [
          card("c1", "waiting", 1, { allowed_by_mode: "auto" }),
          card("c2", "waiting", 1, { allowed_by_mode: "auto" }),
          card("c3", "needs_approval"),
        ],
      },
      1,
      "S",
    );
    applyApproval(
      s,
      {
        v: 3,
        id: "e2",
        type: "approval",
        tab: 1,
        task: "t",
        calls: [preview("c3")],
      },
      1,
      "S",
    );
    // Lowered to accept_edits: c1 is taken back and offered, c2 is kept and names the lower mode.
    applyCards(
      s,
      {
        v: 3,
        id: "e3",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [
          card("c1", "needs_approval"),
          card("c2", "waiting", 1, { allowed_by_mode: "accept_edits" }),
        ],
      },
      2,
      "S",
    );
    applyApproval(
      s,
      {
        v: 3,
        id: "e4",
        type: "approval",
        tab: 1,
        task: "t",
        calls: [preview("c1"), preview("c3")],
      },
      2,
      "S",
    );
    const task = s.tasks["t"];
    if (!task) throw new Error("no task");
    expect(task.approval?.calls.map((c) => c.call_id)).toEqual(["c1", "c3"]);
    const byCall = Object.fromEntries(task.cards.map((c) => [c.call_id, c]));
    expect(byCall["c1"]?.status).toBe("needs_approval");
    expect(byCall["c1"]?.allowed_by_mode).toBeUndefined();
    expect(byCall["c2"]?.allowed_by_mode).toBe("accept_edits");
    const noop = (): void => undefined;
    const html = render(TaskPanel, {
      props: {
        task,
        connected: true,
        session: "S",
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;
    expect(html.match(/data-testid="approval-call"/g)).toHaveLength(2);
    expect(plain(html)).toContain(
      "Allowed without asking: the approval mode is Accept edits.",
    );
    expect(plain(html)).not.toContain("the approval mode is Auto");
  });

  it("a user message before the batch ran: every card says it was cancelled, and nothing is left to answer", () => {
    const s = waiting();
    const words =
      "Not run: your message in the chat came before these calls ran, so they were cancelled.";
    applyCards(
      s,
      {
        v: 3,
        id: "e3",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [
          card("c1", "denied", 1, { detail: { kind: "text", text: words } }),
          card("c2", "denied", 1, { detail: { kind: "text", text: words } }),
        ],
      },
      2,
      "S",
    );
    const task = s.tasks["t"];
    if (!task) throw new Error("no task");
    expect(task.approval).toBeNull();
    const noop = (): void => undefined;
    const html = render(TaskPanel, {
      props: {
        task,
        connected: true,
        session: "S",
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;
    expect(html).not.toContain('data-testid="approval-call"');
    expect(plain(html).split(words).length - 1).toBe(2);
  });

  it("a change not offered because an earlier change was blocked at planning says so in its card, and is not asked about", () => {
    const s = emptyState();
    const words =
      "Not offered for approval: call c1 earlier in this batch is blocked, so this change will be skipped.";
    applyCards(
      s,
      {
        v: 3,
        id: "e1",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [
          card("c1", "blocked", 1, {
            detail: { kind: "error", text: "Outside every granted folder." },
          }),
          card("c2", "waiting", 1, { detail: { kind: "text", text: words } }),
        ],
      },
      1,
      "S",
    );
    const task = s.tasks["t"];
    if (!task) throw new Error("no task");
    expect(task.approval).toBeNull();
    const noop = (): void => undefined;
    const html = render(TaskPanel, {
      props: {
        task,
        connected: true,
        session: "S",
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;
    expect(plain(html)).toContain(words);
    expect(html).not.toContain('data-testid="card-by-mode"');
  });

  it("a card of an earlier step with the same call id leaves the request alone", () => {
    const s = emptyState();
    applyCards(
      s,
      {
        v: 3,
        id: "e0",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [card("c1", "done", 1), card("c1", "needs_approval", 2)],
      },
      1,
      "S",
    );
    applyApproval(
      s,
      {
        v: 3,
        id: "e2",
        type: "approval",
        tab: 1,
        task: "t",
        calls: [preview("c1")],
      },
      1,
      "S",
    );
    applyCards(
      s,
      {
        v: 3,
        id: "e3",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [card("c1", "undone", 1)],
      },
      2,
      "S",
    );
    expect(s.tasks["t"]?.approval?.calls.map((c) => c.call_id)).toEqual(["c1"]);
  });

  it('the panel shows the cards as the app says and no "Denied" of its own', () => {
    const s = waiting();
    applyCards(
      s,
      {
        v: 3,
        id: "e3",
        type: "cards",
        tab: 1,
        task: "t",
        cards: [card("c1", "waiting", 1, { allowed_by_mode: "auto" })],
      },
      2,
      "S",
    );
    const task = s.tasks["t"];
    if (!task) throw new Error("no task");
    const noop = (): void => undefined;
    const html = render(TaskPanel, {
      props: {
        task,
        connected: true,
        session: "S",
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;
    expect(html.match(/data-testid="approval-call"/g)).toHaveLength(1);
    expect(plain(html)).not.toMatch(/\bDenied\b/);
    expect(plain(html)).toContain(
      "Allowed without asking: the approval mode is Auto.",
    );
  });
});

describe("moving a whole folder", () => {
  const move = (contents: boolean): CallPreview => ({
    call_id: "mv",
    tool: "fs.move",
    summary: "Move the folder",
    risk: "write",
    reversible: true,
    reason: "r",
    effects: [{ op: "move", from: "C:/a", to: "C:/b" }],
    preview: "P".repeat(43),
    ...(contents
      ? {
          contents: {
            files: 3,
            folders: 1,
            bytes: 10,
            sample: ["x.txt"],
            more: 0,
            complete: true,
          },
        }
      : {}),
  });
  const write: CallPreview = {
    ...move(false),
    call_id: "w",
    tool: "fs.write",
    effects: [{ op: "write", path: "C:/c.txt" }],
  };

  it("is a move with the folder contents; it needs a hold and is never allowed for the task", () => {
    expect(isFolderMove(move(true))).toBe(true);
    expect(isFolderMove(move(false))).toBe(false);
    expect(needsHold([move(true)])).toBe(true);
    expect(needsHold([move(false)])).toBe(false);
    expect(canRememberForTask([write, move(false)])).toBe(true);
    expect(canRememberForTask([write, move(true)])).toBe(false);
    expect(
      canRememberForTask([
        write,
        { ...write, call_id: "o", risk: "overwrite" },
      ]),
    ).toBe(false);
    const calls = [write, move(true)].map((c) => ({
      call_id: c.call_id,
      preview: c.preview,
    }));
    expect(decisionParts(calls, [write, move(true)], true, "task")).toEqual([
      { calls: [calls[0]], remember: "task" },
      { calls: [calls[1]], remember: "once" },
    ]);
  });

  it('"Also allow for this task" has the words the desktop app uses', () => {
    expect(TASK_REMEMBER_WORDS).toBe(
      "Also allow for this task: later calls of the same tool that create a new file or folder, or copy or move a single file without replacing one, run without asking until the AI reads a file's content. Deleting, replacing a file and moving a folder still ask.",
    );
  });
});

describe('what the app says a chat may do', () => {
  const base = { v: 3, id: 'm1', type: 'instructions', tab: 1, text: '[galamay instructions]' };

  it('is read from instructions, with groups this version does not know left out', () => {
    const r = validateEngineMessage({ ...base, limits: { access: 'read_write', plan: false, off: ['git', 'something_new'] } });
    expect(r.ok && r.value.type === 'instructions' ? r.value.limits : null).toEqual({ access: 'read_write', plan: false, off: ['git'] });
    expect(validateEngineMessage({ ...base, limits: { access: 'root', plan: false } }).ok).toBe(false);
    expect(validateEngineMessage(base).ok).toBe(true);
  });

  it('is said in plain words, plan mode first', () => {
    expect(limitsWords({ access: 'full', plan: true, off: [] }).name).toBe('Plan mode');
    expect(limitsWords({ access: 'read_only', plan: false, off: ['commands', 'web'] })).toMatchObject({
      name: 'Read only',
      off: 'Tools off in this chat: Commands, Web.',
    });
  });
});
