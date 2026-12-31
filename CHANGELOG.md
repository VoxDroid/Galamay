# Changelog

All notable changes to Galamay. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.5.0] - 2026-12-31

Less to set up, less to read, and the AI's work in the middle.

### Changed

- **A new copy works at once.** It starts in Bypass, a folder you add has commands on,
  and when your browser pairs, Galamay makes a `Galamay` folder in your home folder
  and, unless it is a portable copy, starts with your computer, hidden in the tray. Home says so once, with a way
  to change each. A copy you use already keeps its mode and its folders, and is offered this
  once ("Let it work" or "Keep it as it is"); one that was in Bypass when it last quit
  goes on in Bypass.
- **Bypass is kept** when Galamay closes. What Galamay sends by itself (scheduled
  messages, news of a program, messages through the control server) leads to work with the
  rules of Auto until you write in that chat.
- **A few commands ask in every mode**, Bypass too: erasing a disk, destroying
  restore points or boot data, deleting a drive, the home folder or a system
  folder. This catches the plain cases, not every one.
- **Home shows the AI's to-do list** while it works, with an arm that reaches down to
  the step in progress. Setting up is one page: the extension, the code, a folder.
- **Running** has its own place in the menu: the AI's programs, one line each with
  Stop and a button for the page each one serves, and the scheduled messages.
- **Tools** is one page with a card and a switch for each program (Blender, Roblox
  Studio, Figma, a browser and others) and one box to paste any other into:
  its command, its address or the block from its README.
- **Settings has six rows**, and what is rarely needed is folded. A closed group says
  what in it you changed. Approvals leaves the menu while the mode is Bypass.
- The approval mode and "Stop everything" are in the title bar. "Stop everything" is in
  the tray too.
- A request for your approval shows what happens and where, then the buttons. Why it
  asks is one click away, and Deny says how many later steps it skips.
- A folder is added with one press and is Everything, Files only or Look only.
- The side panel has the work in the middle: Stop, the to-do list, running programs and
  steps of one line. A new installation of the extension works in every chat, opens
  its pairing page by itself, and sends the code at its sixth digit. A browser that is
  paired can type another code there.
- The chip on the chat page shows how far the list is, stops the task, and opens the
  side panel (Chrome and Edge).
- Closing the window of a new copy keeps Galamay in the tray, and says so once.
- Help is half as long, and texts no longer promise that Galamay asks.

### Added

- The app brings the browser extension with it: load it once from the folder the app
  shows, and it then stays up to date with the app (Chrome, Edge and Brave). An
  extension loaded from a downloaded folder says once how to change over; you pair again.
  One of 0.4.2 or older cannot say so: Home does, with a button to Settings, Browser.
- The AI is asked to keep a to-do list for work of three steps or more. Each task keeps
  its own, and History shows how far it got.
- A folder dropped on the window can be added.
- A notice when a long task ends or pauses while the window is closed.
- A program can be stopped from the side panel.
- The window can be as small as 720 by 480, and Ctrl with plus, minus and 0 zooms what is in it.
- The extension lists the chat sites as host permissions in Chrome and Edge, so
  that it can tell which open tabs need a reload.

### Fixed

- An undo no longer counts commands, calls of other programs and pages that were read
  as changes it failed to undo. It says that what they did stays.
- A tool server that failed is tried again by itself, a refused token asks for a new
  one, and one that stopped answering is no longer shown as connected.
- A `uv` or Node.js installed just now is found without restarting Galamay (Windows).
- To-do lists written the way other tools write them were refused.
- Scheduled messages did nothing in Bypass, and were paused for it. Those stay paused
  and say that they can go on.
- A program you stopped was shown as failed.
- "Allow all" with "Don't ask again" could leave a delete allowed while the window
  said that nothing was decided.
- A new copy switched to English at its second start.
- A chat page that crashed or was closed lost its task and Stop in the side panel.

## [0.4.2] - 2026-12-25

### Fixed

- Stop holds: when the AI finished the reply it was writing, its next calls were taken
  for a new task and carried out. Nothing runs in that chat now until you write
  there again. Stop and Undo in the app's window also stop the AI on the page, as
  Stop in the side panel does.
- ChatGPT: right after a message the page draws the newest exchange again, and the
  reply before could be taken for the new one, so an earlier call was carried out
  once more. That reply is never taken twice now.
- A page that reacts slowly to the send button got it pressed again, and could send
  one message two or three times (seen on Gemini). A slow page is given much
  longer now.
- Files: ChatGPT's "Processing" line was read as a refusal, so nothing could be
  attached there. On Claude a picture in a sent message was taken for a file
  still in the message box, and nothing more was sent in that chat.
- When a site does not take a file, the AI is told and the task goes on. It was
  paused before.
- Mistral: a reply in several parts is read whole; a request in the second part was
  missed.
- Google AI Studio: a reply is no longer cut short when the page freezes while it is
  drawn.
- Gemini: chats in its new Task design are known as such. A question Gemini asks in
  one is told in the side panel, and Stop also answers "Cancel response
  generation?".
- ChatGPT's notice "Chat memory full" is told.
- Mistral: Galamay's instructions in the first message are folded into one line again.
- A request the AI writes in a `<galamay>` tag instead of a code block (seen on
  DeepSeek) is answered with the right form. The task ended without a word before.
- The buttons you press and hold (delete, replace) show how far the hold has got.
  In the app's window nothing could be seen of it while the pointer was on the button.
- Switching Gemini's mode through the control server says so when Galamay is off in
  that chat.

## [0.4.1] - 2026-12-25

### Added

- A project page, with a question to answer for trying out how Galamay asks,
  and narrated films of real tasks with Gemini.

### Changed

- The documents match version 0.4.0: what each approval mode asks about, hooks,
  what goes to other chats and programs, and every file Galamay keeps.
- The tests go through every line, branch, region and function of the program on
  Windows, Linux and macOS together, and a check on GitHub keeps it so.

### Fixed

- A script that a tool server gets (for Blender, for example) is shown line by
  line before you allow it, with all its spaces. It was one long line of JSON, and
  the app left out repeated spaces, there and in text for the clipboard.
- Gemini asks a guest to sign in after a few messages. Galamay now says so, on the
  page and in the side panel; the chat looked idle before.
- The app's title bar: "Connected" stands level with the buttons beside it.
- The arm on Home no longer lies over the scrollbar.
- With one chat open in two tabs, approving a plan could approve a newer one that
  had just taken its place and that you had not seen. Only the plan you were shown
  is approved now.
- When you rejected a plan with a note and the AI sent a newer plan right after,
  the call that was waiting could be told only that a newer plan took its place.
  Your answer and your note now always reach it.
- "Clear now" for process logs no longer deletes the file a running terminal
  line saves its folder and variables to, or the log of a program that starts
  while the logs are being deleted.
- Asking for the facts of the system could wait far past its time limit when a
  program asked for its version left a helper running. What such a program
  starts is now ended with it.
- A Stop or a Quit that came just while a command was being started was lost: the
  command went on, and quitting could take 20 seconds.
- A note typed for one plan stayed in the box when the AI sent a newer plan. Each
  plan starts with an empty note now.
- Unpacking an archive could replace a file that was made under the new folder's
  name while it was unpacking (Windows). That file is now left as it is, and
  nothing is unpacked there.
- A file that you saved while Galamay waited for another program, a virus scanner
  for example, before it replaced that file could be overwritten (Windows). Your
  save is kept now.
- After a crash during the undo of a change to a file that had been empty, the
  file could stay empty, with your later version beside it under a temporary
  name. Your version is put back now.
- A crash at the wrong moment of a move to another drive could leave an empty file
  and a temporary one at the old place.
- On macOS, a name that is too long is now said in plain words, not in the system's.

## [0.4.0] - 2026-12-23

**Before you update.** The four new chat sites need the browser's permission, so
Chrome, Edge or Brave may switch the updated extension off until you allow it on
the extensions page. Going back to 0.3.0 afterwards is not supported: with a tool
server over a WebSocket in the list it connects none of the tool servers, and it
forgets the settings it does not know.

### Added

- Fourteen languages besides English, under Settings, Look: Bahasa Indonesia,
  Deutsch, Español, Filipino, Français, Italiano, Polski, Português (Brasil),
  Tiếng Việt, Türkçe, Русский, 日本語, 한국어 and 简体中文. The window, the tray,
  the notifications, the browser side panel and the chip on chat pages follow
  it; what the AI reads stays English. The translations were made by a computer
  and not checked by native speakers. A new installation starts in the
  system's language, an existing one stays in English.
- Hooks, under Settings, Skills in the app: a program of yours that runs before
  or after a tool. Before a tool it can stop the call, after it it can add a
  note to the result; it can never allow anything. It gets the call as JSON on
  its standard input, with the arguments whole, runs without a shell, in every
  approval mode, and History shows each run. A hook for `proc.run` is also for
  lines in a terminal, restarts and text typed into a program, and is told the
  program, its arguments and folder. A hook limited to a folder is for the calls
  that name a place in it or a folder that holds it; a command can reach files
  its call does not name. While a hook runs before a call, the calls of other
  chats wait, and Stop, Undo and the chat's access level are looked at again
  after the wait. If the list of hooks cannot be read, nothing a hook may be for
  is run until you save it again in the app.
- Tool servers can be reached over a WebSocket: type a `wss://` address (or
  `ws://` for a server on this computer) in Settings, Tool servers. The same
  rules apply as for the HTTP ones: the address check, the token, the time
  limit per call, and Allow, Ask or Block for the server and each tool.
- Screenshots for the AI on Linux and macOS, by the system's own programs
  (`screencapture` on macOS; `grim`, `gnome-screenshot`, `spectacle`, `scrot`,
  `import` or `maim` on Linux). Only the whole screen can be captured there,
  not a single window; macOS needs Galamay allowed under Screen Recording.
  Written and tested with stand-ins; not yet tried on a real Linux or macOS
  desktop.
- Web search (`web.search`): the AI can search the web and gets a numbered list
  of titles, addresses and short texts. No API key. It asks like reading a page
  does, and no result page is opened. By default it reads DuckDuckGo's public
  results page, which can change or refuse a search; under Settings, Privacy
  and web you can name your own SearXNG instance instead.
- Sign in to a tool server at an address that asks for it (OAuth): a "Sign in"
  button under Settings, Tool servers names the host, then opens your browser.
  Not yet tried with a real service.
- A git worktree for a task (`git.worktree_add`, `git.worktree_remove`): the AI
  can work on its own branch `galamay/<name>` in its own copy of a repository,
  under `.galamay/worktrees`. Both ask every time and cannot be undone. Hooks
  and filters do not run, so a repository with Git LFS files is refused.
- The chosen model is shown with the chat, in History and in the side panel,
  and a change while a task runs is said; Settings, Safety can pause the task
  then. Read only, on the ten sites that show it; the name was seen in real chats
  on Grok and Qwen, the pause was not.
- "Attach a page" in the side panel puts the visible text of tabs you choose,
  as far as Galamay can tell, into the chat as a text file, without sending
  it. The browser is asked for the permissions at the click, and they are
  given back after. Until you send your message or say the file is gone,
  Galamay sends nothing of its own on that page, and the chip says "file
  waiting". Text only, not masked; tried on one real site.
- Four more chat sites: Z.ai, Perplexity, Qwen and Duck.ai. A first task (list,
  write, read back) went through on each real site. The long test ran on them,
  on all but Qwen only until the site's own limit for free use.
- On Qwen, which draws code again in an editor, the code is kept from before
  that or read from the page's own data. A reply with a code block that could
  not be read whole is not passed on, and the side panel says so.
- A tool server for other programs, under Settings in the app, off by default:
  an editor, a desktop chat app or an agent in a terminal that speaks MCP can
  use Galamay's file, git, command and web tools, with your folders, approvals,
  History and undo. A program starts read only.
- Scheduled messages, under Settings, Scheduled messages: once, on chosen days
  or every few hours, into a chat that is open. Never in Bypass, with daily
  limits. Chat sites count them like your own messages, and some do not allow
  automatic use. Not yet tried with a real chat site.
- A switch per chat, off by default, that tells the AI when a command it left
  running ends while you are away. Not yet tried with a real chat site.
- After a message Galamay sent by itself, until you write in that chat, what
  the AI asks for there is judged as after it has read a file: Auto asks
  before a delete, a folder move or a change to what runs by itself.
- The AI in one chat can ask the AI in another open chat for part of the work
  (`chat.ask`) and read its answer (`chat.answer`). Off until you turn it on
  for both chats on Home. It asks in every mode but Bypass, and until you write
  in the second chat it may do no more than the first. Tried on one real chat
  site.

### Changed

- While the app is paired with one browser and another one tries to connect,
  Home says so and names both. When the paired browser is away, Home names it.

### Fixed

- A double click on Allow could also allow the next request, which moves up into
  the place of the one just answered. When a request leaves the list, in the app
  or in the side panel, or anything else moves the buttons, they now stay locked
  for a moment. A plan that has just appeared cannot be approved by such a press
  either.
- In the side panel, "Undo this task" asked in one tab could undo the task of
  another tab when you changed the tab before you confirmed. The question now
  goes with the task it was asked for, and so does "Not done" of another tab.
- Forgetting the pairing while the browser was pairing again left it paired. Now
  the pairing ends, also when the browser's storage fails at that moment.
- Some command lines were judged milder than they are: what follows
  `${x:-{a}` was not read as commands, and a command inside an unclosed `$(`,
  inside `a[...]=1`, in an ssh `ProxyCommand` or after an option of
  `Start-Process` was asked about without the warning it needs.
- Tool servers: pressing Edit on one server while Galamay asked whether to start
  another could save the second over the first, with its token. The question now
  goes away with its form. A form also closes when its server is removed.
- Settings, Processes: what was typed for one process (a time limit, a message)
  and the answer to a press are no longer shown under another one opened
  meanwhile, and the last lines a process writes always appear.
- The question before the approval mode is raised counts again when another
  change arrives while it is open.
- Turning commands off no longer says the folder's processes were stopped when
  one of them would not stop.
- Scheduled messages: the form no longer starts on a connected program, which
  cannot be chosen, and no other message can be opened while one is being saved.
- Home: the arm appears at once when a look with it is chosen, without a restart.
- What you had typed is no longer lost when you change the chat just as Galamay
  puts it back after a saved prompt that did not fit.
- Two messages sent quickly one after the other: when the page filled in the
  first one late, the answer to the second was never seen and the task waited.
- A saved prompt picked just after you opened another chat could empty the text
  you had begun there.
- After a short speed limit of the site, "Attach a page" was refused in that tab
  and a notice said that a message of the page could not be read.
- A tool request that comes first in a list item runs; before, nothing happened.
- The side panel names the clipboard and the screen as what they are; it called
  them tools of a program Galamay does not control.
- Results that were not seen going out and are sent again with the same words are
  recognised the second time; before, they were waited for and called not sent.
- The risk shown for a command was too low for a number of command lines, and in
  Auto a rule you had made could let some of them run without asking. Deleting
  commands inside a PowerShell method call, a comment, a cmd block or a shell's
  arithmetic, behind options such as `xargs -I` or `kubectl -n`, and downloads run
  through `eval` or `bash <(...)`, are now `dangerous`. A program Galamay does not
  know is never taken for a harmless PowerShell command because of its name, and
  a variable set in front of a command asks unless it is known to be harmless.
  `rm version` is no longer taken for a question about the version, printing a
  variable such as `$GITHUB_TOKEN` asks, and a line made to take very long to
  read can no longer stall or stop Galamay. Some common harmless lines, such as
  `git config user.name` and `Where-Object { … }`, no longer ask.
- A PowerShell command of several lines, or one with a here-string, `--%` or a
  block comment in it, could be called safe although it deletes files. Commands
  nested too deeply to be read are now `dangerous` as well.
- Opening a saved chat from a new chat that had no address yet: Galamay could
  take it for the same chat for a few seconds, or for good, and then type
  results of the first chat into it, take its last reply for the answer it
  waited for, or count it as chosen. Until it is clear which chat it is,
  nothing is typed, sent, read or told to the app. The same holds when you
  change the chat while a text or a file goes in: nothing more is tried there,
  only Galamay's own text and files are taken out again, and what you had
  typed yourself comes back without the instructions.
- With "Only when I ask", a new chat that got its address stays in use.
- Qwen: a result of more than about 10,000 characters no longer stops the task.
  The site keeps only the start of so long a message in its page, and Galamay
  took it as not sent.
- Perplexity: a used up free limit is reported as the site's limit, not as a
  missing send button.
- When a chat site waits because its page is not on screen, Galamay also names
  the other cause: another window that covers the browser.
- A message sent for a connected program into a chat page that was still
  loading, and then went to the background, goes out once the page is shown.
  Before, its text stayed in the message box.
- Results of one chat can no longer end up in another. When you opened another
  chat in the same tab in the seconds before Galamay sent its results (longer
  with files or while the site was slow), they were sent into the chat you had
  opened. Now nothing is sent there, and the text is taken out of the message
  box. A connected program's message was told as sent in that case, and stayed
  in the box; it is now told that the chat changed.
- A message a site had taken by itself, and was already answering, could be told
  as not sent when the page stood still. It is now told as sent once it shows.
- A chat tab closed while Galamay typed a result into it could leave that
  result without an answer to the app, when the browser told of the closed tab
  first. It is now always answered.
- When the browser's storage could not be read for a moment, the extension
  stopped looking for the app for up to half a minute. It now tries again.
- A message a connected program asked for, still waiting for its turn, is no
  longer typed into the chat once the app has been closed.
- On a slow computer a chat site may show your message minutes after you sent
  it. Galamay now still knows it as yours and reads the reply. Before, it
  waited 15 seconds, and the AI's request was left lying there without a word.
- A chat page opened while the app was closed is known to the app once it is
  started. Before, a tab that had shown another chat site stayed unknown until
  its chat changed.
- The extension finds an app that was just started within half a minute, also
  when the browser has put the extension to sleep. It took up to a minute.
- The chip on chat pages no longer covers a notice of the site, such as
  Duck.ai's line on when its daily limit ends, or the plan button on Kimi's
  start page: it moves just below it.
- Home shows the last request made in a chat whose site gives it no title, so
  two chats of one site can be told apart. An approval for a web page, the
  clipboard or a screenshot no longer says that it calls a connected server.
- The list of processes says who stopped one: "stopped by you" stood there for
  a process that the AI had stopped.
- A table in a reply is read row by row, with its empty cells. On Qwen it came
  apart into single words, also in the answer one chat gave another.
- A new chat on Kimi and claude.ai is no longer called by the site's own page
  name, which both sites had changed.
- The chip's line about an attached file fits on the chip.
- After the browser extension was updated or reloaded, open chat pages lost
  Galamay without a word and the next message went out without it. The mark on
  the page now stays and says to reload the page.
- While the app was closed, the browser extension copied the messages that wait
  for it once a minute, until the queue was full and older ones could be
  dropped. Each message now waits once.
- Pairing and finding the app again are quicker and no longer fail at random.
  Browsers hold back a program that tries many closed ports, so a search could
  take half a minute and then give up on the right one. The extension now tries
  the last port first, waits longer for it, and pairing no longer waits for a
  search that is running.
- A message Galamay sends while the chat's tab is in the background is pressed
  once and then waits until the tab is shown. Before, some sites (seen on Z.ai)
  did nothing until then, and Galamay paused the task as not sent.
- A site's message limit is also told while the site's own pop-up about it covers
  the page.
- The preview of a file in an approval shows the spaces at the start of a line.
- The mark on the chat page no longer stays away when a tab goes straight from
  one chat site to another.
- The git tools also turn off hooks set in git's settings, which newer versions
  of git have, and run nothing in a repository that names a filter with `=`,
  which could not be turned off.
- A git command is not run when git does not tell its settings (for example
  when it takes too long to answer); before, it ran without the repository's
  hooks and filters being turned off.
- A changed file kept by Git LFS is no longer committed by `git.commit`:
  Galamay runs no filters, so the commit would have held the whole file in
  place of its pointer. The AI is told why.
- A web page could lock the control server for 15 minutes with a few requests
  that had no token. Only a wrong token is counted now, and requests a browser
  marks as its own are refused.
- A message you wrote just before a scheduled message or a process update was
  typed no longer makes the AI's reply to Galamay's message count as asked by
  you. A message Galamay could not send is taken out of the message box again,
  and a chat where a message of yours is on its way is left alone.
- In the app, an approval unlocked its buttons once the box holding a long text,
  a change to a file or a long list of paths was on screen, though its end was
  still out of sight inside the box. Now each box has to be scrolled to its end.
- An approval, a file preview and other shown text could hide text in
  characters that draw nothing, such as variation selectors. Those are now
  shown as escapes like other hidden characters, and the text of an approval
  also shows a fourth or later combining mark in a row as one.
- While the file of chat access levels was damaged, the AI turning plan mode
  on wrote a new file that gave new chats full access. What the AI does no
  longer writes over a damaged file.
- Commands could hide from the check for dangerous ones: behind a quote, a `\` or
  a line break that a shell reads in another way, in a here-document, in a
  default such as `${x:-rm -r y}`, in the list PowerShell's `Start-Process`
  passes on, or by a variable that changes which programs run, however it is
  set. They are now found.
- On Windows, commands, processes and tool servers kept running when Galamay
  crashed or was ended from the Task Manager. They now end with it, except
  processes you set to be left running.
- Files could be lost when Galamay was cut off while it moved or deleted
  something to another drive, or undid that, and something was written or linked
  at either place before the next start. The next start now copies nothing back
  and removes from the old place only what is the same at the new one; what
  stays there is named. Nothing is removed when the drive is not connected, or
  when another one is there under the same name.
- A file edited at its new place while a move to another drive was still
  removing the old one could be lost. The edit now stays, the old version is put
  back, and the AI is told that the file is at both places.
- An undo that could not put back what it had set aside now says where it is.
- Reading a notebook or a database did not count as reading content, though it
  should: a change you had allowed for the whole task then ran without asking
  again.
- `git.commit` asks again when a path of it leads to another file than the one
  the approval named, and `fs.restore` waits for the next message when the same
  message changes its file, because the approval showed another version.
- The browser profiles of Chromium browsers installed as a snap or Flatpak on
  Linux are now protected like the others.
- `fs.zip` left out folders it could not read, and what lay deeper than 32
  folders, without a word. It now refuses the first and packs the second.
- An approval showed the command of a `.cmd` or `.bat` program with other quotes
  than it ran with when an argument held a `+` or ended in a `\`.
- A small PDF made to do harm could keep Galamay busy for minutes or fill the
  computer's memory, although reading was meant to stop after 8 seconds. The
  limits now hold for every part of a PDF, and a PDF of which something was
  left out, by a limit or because it is damaged or packed in a way Galamay does
  not know, is no longer called whole.
- The history a connected program reads left out new steps of an older task
  once newer tasks had enough of them.
- In a folder too large to be watched whole, a file that was still there could
  be told as deleted, or an old one as new.
- `proc.shell` refused every command of more than one line, or with a tab in it.
- An undo that was made but could not be written to the journal was shown as not
  made. It now says what happened, writes it down before it changes anything
  else, and the next start settles the step.
- A file changed after an undo was cut off was said to be as Galamay left it.
- `fs.zip` with two files or folders of the same name gave an error that did not
  say which.
- A patch that adds an empty file before the changes of another one left the
  empty file out without a word.
- A patch that added a line to a file of one line without a line break gave the
  file Windows line breaks.
- A command or a call to a tool server that was not run because the journal
  could not be written stayed in History as if it still waited.
- In a notebook that has a field twice, `notebook.edit` changed the one that is
  not used.
- "Try again" on the start screen dropped a setting that could not be saved,
  though Galamay had said it would hold until it quits.
- The end of a PDF whose text is longer than its file could not be read, text
  after many pages of pictures was not found, and a damaged PDF could stop the
  call that read it.
- `fs.search` counted an empty line after the last line break of a file, a patch
  that added an empty file with ` b/` in its name made one with a wrong name,
  and `sqlite.query` said that there are no rows when it was asked for those
  after the last one.
- A damaged file no longer costs you your settings: the lists of tool servers and
  of command rules and the task lists are put aside under another name before a
  new one is saved, and with a damaged file of web settings the web tools stay
  off until you set them again. Before, they were on again.
- Tool servers: when a server has forgotten the session, Galamay starts a new
  one and sends the call once more. When a server's program ends, waiting calls
  end at once with the reason.
- The log of a process that is started again shows its new lines, and Galamay
  quits at once when processes are left running.
- A web request that is redirected to another port of the same host no longer
  takes its credential headers there.
- The git tools end after their time limit, too, when git left a program running
  behind it.
- `fs.replace` with letter case ignored refused a long text, and found nothing
  over a line break in a file with Windows line breaks.
- Coloured code on a web page was read without its line breaks.
- `fs.move` of something to its own place under another name was offered to you,
  though it could only fail.
- When a picture of the screen could not be offered, a change after it in the
  same step was not offered either, and the AI was told you did not allow it.
- After a move to another drive was cut off, a finished copy was not named when a
  file of the original could not be read.
- The text of a web page no longer ends at an `<embed>` or an empty `<svg/>`, and
  lists in it keep their levels.

## [0.3.0] - 2026-12-17

### Added

- Terminals: the AI can run a line in a shell (`proc.shell`), and the folder
  and the environment variables it leaves stay for the next line. Every line
  asks as any command does.
- The AI can type into a command that runs (`proc.write`), when it was started
  with its input open. The approval shows the whole text.
- Roles: set a chat up for one kind of work in one step, with what the AI may
  do, which tools are off and a few words about what you want. Reviewer, Writer
  and Builder are there to start from.
- Tools per chat: commands, Git, the web, tool servers, this computer and
  databases can each be switched off in one chat, on Home under Chats.
- A self-check on Home: Galamay tries its data folder, the link with the
  browser, your folders and the open chat pages, and says what to do about
  each. It runs by itself once the setup is finished.
- Saved prompts, under Settings, Skills in the app: start a message with `/review` or
  another name of yours and Galamay sends the whole text, or put one into the
  message box from the side panel. Five are there to start from, two of them to
  hand a long chat off to a new one.
- The AI can ask for an outline of code: the functions and types of a file or
  folder, or where a name is defined, without reading whole files.
- Commands of your own, under Settings, Skills: give a program with its arguments
  a name, and the AI can ask for it. You still approve the whole command line.
- "Tell the AI" on a process in the app: send its chat a message about it, or ask
  the AI to look at it.
- Tool servers that use the older HTTP transport (SSE) connect, and the AI can
  read the resources and prompts a server offers.
- The side panel shows the chat's access level, plan mode and the tools that
  are off.

### Changed

- The app and the extension say more plainly what Galamay is for, with more
  examples of what to ask, also for Blender, Roblox Studio and a web browser,
  and how a coding agent passes work to a chat.
- The tray and the notification count plans that wait for an answer too.
- Many small changes are quicker to read: from three on, making a folder or
  copying or moving a file takes one row with its full paths, instead of a card.
- The mark on the chat page says "not connected" while the app is not running,
  so you see it before you send a message the AI could not act on.
- The extension finds the app again within seconds after you start it, and at
  once when you open a chat page. It could take a minute.
- Grok: the line that stands for a results message shows its words again, not
  only the mark and "Show".
- An approval names what you asked last, not what started the task.
- "Undo all" counts only what can be undone: no commands and no Git commits.

## [0.2.0] - 2026-12-16

### Added

- Galamay for Linux (deb, rpm and AppImage) and for macOS (one disk image for
  Apple and Intel processors), with commands, ports, tool servers, start at
  sign-in, notifications and updates. Screenshots for the AI stay on Windows.

### Changed

- A rule of the Auto allow-list wider than exact arguments covers only what it
  says: "git with any arguments" lets commands that read run without asking,
  and no longer `git push` or a git option that starts another program. For a
  program Galamay does not know, such a rule still covers every command that
  is not dangerous. Rules you made stay, except one for a program that turns
  out to run code, such as `tofu`; what they no longer cover asks you.
- Commands that ask another computer (`ping`, `nslookup`, `git ls-remote`),
  print the environment (`env`, `printenv`), start what a configuration names
  (`terraform plan`) or run a Python module are no longer called safe.

### Security

- Options that make a harmless-looking program run another one or write a file
  are seen, such as `sed` with `e` or `w`, `fd -x`, `rg --pre`, `git grep -O`
  and `tar --checkpoint-action`. In 0.1.0 such a command could be shown as
  safe, and in Auto mode a rule you had made for that program with any
  arguments let it run without asking.
- Dangerous options cut short count as the whole option, such as
  `git push --del`, `git reset --har` and `rm --recur`, and so do options of
  archive programs that delete what they pack. In 0.1.0 such a command was
  shown with a lower risk, and a rule could let it run.
- A program inside a folder the AI may change is never called safe, whatever
  its name.
- The git tools and the system information tool pass over programs in folders
  the AI may change, also when a link leads there.

## [0.1.0] - 2026-12-16

The first release.

### What Galamay does

- An AI chat in your browser can work with the files in folders you grant:
  list, read, search, write, edit, move, copy, delete, zip and more. Every
  change asks you first, and every file change can be undone.
- It can run commands in folders where you allow them, show what they print,
  keep them running and stop them. Commands cannot be undone, and each one
  shows its exact line and its risk before it runs.
- Four approval modes, from asking for everything to asking for nothing, an
  access level for each chat, and a plan mode in which the AI first says what
  it wants to do.
- It works on Google AI Studio, Gemini, ChatGPT, Grok, claude.ai, DeepSeek,
  Mistral Le Chat, Kimi, OpenRouter and T3 Chat.
- Tool servers (MCP), with ready-made steps for Blender, Roblox Studio, a web
  browser, Chrome DevTools, documents, programming guides, GitHub and Figma.
- Web pages and web requests, project instruction files,
  skills, folder notes, and files attached to the chat.
- Values that look like passwords and keys are masked before anything goes to
  a chat, and keys, credentials and browser profiles are blocked even inside
  a granted folder.

### The app

- A window with five places. On Home, Galamay's arm holds up the question
  that waits for you.
- Settings, Look: lively, still or simple without any animation; three text
  sizes; light, dark or as Windows is set; roomy or compact.
- A setup program for one account, an MSI for the whole computer, and a
  portable zip that keeps everything in its own folder.
- It looks for new versions on GitHub, checks their signature, and installs
  one when you say so.

### Known limits

- Windows only. The extension is loaded by hand, for Chrome and Edge. The
  Firefox build has not been tried in a real Firefox.
- The newest tools have been tested with a stand-in chat, not yet on every
  real chat site.
- Windows warns before the first install, because the installer has no paid
  signing certificate.
