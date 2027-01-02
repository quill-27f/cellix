# Changelog

All notable changes to Cellix. Versions follow semver; each one is on the [releases page](https://github.com/quill-27f/cellix/releases).

## [Unreleased]

## [0.42.2] - 2027-01-02

Update Desktop first: it can open a workspace whose server is still 0.42.0 or 0.42.1. Save your notebooks and let running cells finish before restarting your workspace servers.

### Fixed
- **Vitrine and SSH workspaces stay open.** In 0.42.0 and 0.42.1 a remote workspace could close the moment it opened, when its first data was large.
- **Retry works on a Vitrine machine without SSH.** It goes back through the console instead of saying that rejoining needs SSH, or that the console is in use when it was Desktop's own last connection.
- **Finished helpers no longer come back as stopped tabs after a restart.** A helper returns only with the agent that started it, and the stopped card has **Close All**.
- **Updating Desktop also updates the `cellix` command from Homebrew**, so `brew upgrade` no longer upgrades it again. A pinned formula is left alone.
- **On a Linux machine you reach with Desktop, the `cellix` from `cargo install` is brought up to the version Desktop installs there**, so cargo doesn't build it again. One pinned to an exact version, or built from a folder or git, is left alone.
- **A side pane you hide while it's full screen comes back full screen.** Since 0.42.0 it came back at its usual width.

## [0.42.1] - 2027-01-02

Save your notebooks and let running cells finish before restarting your workspace servers to use the update.

### Fixed
- **Typing sends the map beside your code once, in its colours.** Each letter sent the whole map in grey and then again in colour, which made it flicker and cost about 70 KB a letter in a file of 400 lines, over SSH too. Only the rows that changed are sent now.

## [0.42.0] - 2027-01-02

Save your notebooks and let running cells finish before restarting your workspace servers to use the update. A window and its server both need this version for the new way of drawing; with an older one on either end the window works as before.

### Changed
- **Windows draw themselves.** A window now keeps the text it shows and draws it where you sit, in the terminal and in Desktop. What you type and scroll shows at once, without a trip to the workspace's server. You'll notice it most in Desktop with a workspace on an SSH or Vitrine machine. With `ssh` in a terminal and `cellix` run there, the window is on that machine too, so each key still makes the trip. The workspace's server still holds the files, agents and unsaved edits, and confirms each change. `CELLIX_STATE=off` goes back to windows the server draws.
- **Each window has its own place.** Two windows on one workspace can show different files, scroll positions, side panes and pages.
- Not yet in the new windows: Markdown, papers and notebooks open as their source with Vim keys on, and pages over 256 KiB do too. Several selections on a page are edited but only the last is marked.

### Fixed
- **An agent's write to a file you have open changes only the lines it wrote.** Your caret, scroll position and comments stay on their words.
- **A research to-do goes to the project on screen.** With several tracked projects, one could be added to the workspace's own instead.
- **Outdent keeps the caret on its letter.**
- **Hints and the right-click menu stand in the right column** on a line with emoji.
- In Review, a comment on a removed line stands under that line, and long function names end in "…".
- **Find marks the match it's on** in Review and the side pane's lists. Where several lines looked alike, it could mark the next one.
- "1 conflict left in this file" no longer reads "1 conflicts left".
- The install card and others in the corner no longer show a strip of their colour above their top line.
- In PDF tabs, Ctrl+L goes to a page and PageUp and PageDown scroll by one view with two rows of overlap. Ctrl+L still goes to a line in text files. (#495)

## [0.41.9] - 2026-12-30

Save your notebooks and let running cells finish before restarting your workspace servers to use the update.

### Added
- **Compare the results a study already has.** Compass's Brief compares recorded scores by dataset and protocol, with a choice of model, baseline and metric, before you track the project. It names each run's source and what's missing to replay it, and doesn't claim significance or a reproduction.
- **Scores on the Brief say what they are**: a mean and its seeds, one seed's run, or a method's best.
- **Show Log on a stopped workspace.** The card for a server that stopped shows its last few log entries, and pressing the status restarts it.

### Changed
- **Machine shows the memory your Mac's programs really hold.** The chart, the list and the biggest job go by resident RAM; a much larger footprint, as a Linux box's, stands beside it. A second line has btop's total, so the two can be compared.
- **Keep and Accept wait until you've seen the whole change.** Scroll through a long one first; Cellix says which part you haven't seen.
- **A proposal's buttons say whether they answer for one change or the whole file.**
- **Review has its own status bar**, and long paths keep their end.

### Fixed
- **Keep stages a change once, at its own lines**, and refuses one that changed on disk since you saw it.
- **Undo after a discard never overwrites a later edit**, a file made since or one Cellix can't read.
- **Post All no longer turns down an approved comment** because its quote was being looked up.
- **Names with line breaks** stay whole when you paste files into a page or an agent's message box.
- **Vitrine's box is on Machine** also when Cellix runs with a home folder of its own.

### Known
- Drawing windows from the workspace's data (`CELLIX_STATE=on`) is still being finished and stays off by default.
- A workspace on another machine still has no separate CPU and memory readings in Machine.
- A push with `git push --mirror` or all refs includes Cellix checkpoints.

## [0.41.8] - 2026-12-26

Save your notebooks and let running cells finish before restarting your workspace servers to use the update.

### Fixed
- **Desktop shows one Restart Server action after an update.** When the server already offers a restart in the bottom bar, Desktop leaves that action in place. Older servers that offer no restart still get one from Desktop.
- **A stalled connection no longer freezes other windows on the same workspace.** You can keep typing in one window while another catches up. The server limits how much it holds for a slow window and can disconnect it if it falls too far behind.
- **An agent can start a helper immediately after you reconnect with Always allow.** Cellix used to ask again if the request arrived while the window was connecting. Earlier requests still wait for your answer.
- **Local windows recover terminal-browser after an abrupt quit.** When two windows share a folder in local mode, closing the newer terminal can no longer leave the earlier window waiting on an abandoned socket.
- **Reviewing an extension link in Desktop leaves your file unchanged.** Pressing Enter in the link box could also insert a newline in the editor beside it.

### Known
- A workspace on another machine still has no separate CPU and memory readings in Machine.
- A push with `git push --mirror` or all refs includes Cellix checkpoints.

## [0.41.7] - 2026-12-26

Before you update:
- **Restart running workspace servers after the update**, or the old version goes on running in them. Let your notebooks' cells finish and save the notebooks first.

### Added
- **Machine names every workspace you have open**, with its numbers or why it has none: in Desktop those in a Vitrine box and on other machines too. A Linux box has a row of its own with its whole memory and CPU.
- **Stop a job from Machine**, after a question that says what ends.
- **Very large projects get their checkpoints ready in the background**, so the prompts after that have theirs at once.

### Fixed
- **A message no longer waits for ever if git hangs** while Cellix saves a checkpoint before it.
- **A file you ignore only after a checkpoint has seen it stays out of later ones.**
- **Undo leaves a file alone where it isn't sure who made it**, and names it.
- **A window no longer freezes while another Cellix that has the folder open is saving.** If your unsaved edits can't be put on disk for five seconds because of it, Cellix says so once. Opening a folder still waits for the other one.
- **Code blocks on a page:** Tab goes in at the caret, Enter only starts a line, Backspace takes one character, and the bar's line buttons leave the block alone. They keep a file's line ends and its front matter too.
- **With Track Changes on, Backspace crosses out hidden marks whole.**
- **Several messages sent to an agent at once are entered one by one**, each only where its own text was taken, and an empty message is refused.
- **A file dragged onto an agent goes in whole or not at all**, and Cellix says what became of it. A name with a line break in it is never typed in as keys.
- **The first picture waits for a window that's still changing its size.**

### Known
- **Stop** asks a job's programs to end and never forces them, so one can go on running: Machine then says so. It has been tried on programs our tests start, not yet on a real agent's job. Desktop has no Stop yet.
- A workspace in a box or on another machine doesn't show its own memory and CPU yet.
- In a very large project whose files are mostly new to git, a prompt sent before the background work is done can have no checkpoint, and in a tab waits up to 20 seconds for that. An agent in a terminal can need one prompt more. Cellix says where a turn has none.
- The first checkpoint of a very large project that was only just written can take a few seconds longer than before.
- Undo points from before the update leave new files in place, and name them.
- A message or paste to an agent that has stopped reading can be lost without a word, and the Enter behind a lost message can still send what stands in its box.
- On a very busy computer, quitting in the moment you come back to Cellix's window can leave a few odd characters at the shell's prompt: the terminal's answer about its colour.
- A terminal that takes longer than a quarter of a second to answer as Cellix starts, as over a slow connection, leaves that window without sharp pictures till you start Cellix again.
- When one window's connection is stuck, as over SSH with the network gone, other windows on the same workspace can stand still for 10 to 15 seconds.
- `git push --mirror` and a push of all refs take Cellix's checkpoints along.

## [0.41.6] - 2026-12-25

Before you update:
- **Restart running workspace servers after the update**, or the old version goes on running in them. Let your notebooks' cells finish and save the notebooks first.

### Added
- **Machine: what your computer is busy with, by workspace, agent and job.** A new tab beside Workspaces, All projects and Notifications, and a page of its own in Desktop's sidebar. The headline says whether memory is running short and which job holds the most. Below it, the machine's memory or CPU is drawn as an area for each workspace, everything else and what's free, then the totals with their last ten minutes, and a list of every workspace with its agents and their jobs. **Go to Tab** opens the agent. Open it with **View: Show Machine**. It reads the machine only while it's open, and it only shows: it ends or pauses nothing. What the system doesn't say is shown as not known, never as 0.
- **Memory short.** When the machine runs low on memory, the bottom bar says so, and in Desktop the foot of the sidebar with how much is free. A press opens Machine.
- **A short comment card says when your reply isn't on the document for sure.** In a narrow pane, a card you haven't pressed now shows its replies' count, and in red "yours may have been posted" or "yours wasn't posted". A press opens the card.

### Fixed
- **What you type as you come back to Cellix's window is no longer lost.** Cellix asks the terminal for its colours and the size of its letters then, and what you typed or pressed until the answer came, up to a quarter of a second or a second in tmux, went missing. It no longer waits for the answer. Moving or clicking the mouse in that moment no longer leaves pieces of the answer in your text, either.
- **A stop reaches an agent that was only just started.** One that has no tab yet is in the question, in `cellix server ls` and in Desktop. While a stop is being decided nothing new starts, and one that can't be reached is named apart as what may run on, never promised to end.
- **A stop that's refused stops nothing.** If what `cellix server stop` would end changes before the stop goes through, nothing is stopped, and your notebook's cells keep running.
- **An agent that ended by itself just as you quit** is no longer named as one that may still be running. On a busy computer it could be.
- **A workspace starts as soon as its server from before has let go of the folder.** A new server could end without a word in that moment.

### Known
- Machine works on macOS and Linux. For a workspace on another machine there's only the sign that memory is short, not the page. The tab's list doesn't keep its Memory and CPU headings in view as it scrolls.
- The memory a program is charged with can include compressed or swapped memory, so the sizes can add up to more than what's in use. Where they do, Machine says so.
- **A message to an agent that shows its answers as cards can wait for ever if git hangs** while Cellix saves a checkpoint before it, as with git-lfs and no network, or a network disk that's gone. The line says Working, and Esc doesn't end it. Close the tab and open it again.
- **Undo Turn can leave an agent's first new files in place** where the checkpoint before the turn took longer than three seconds, as the first one in a very large project can. Look through the changed files after an undo there.
- **Checkpoints are kept in the project's own git, under refs of their own.** Pushing a branch or an ordinary clone doesn't take them along. `git push --mirror`, a push of all refs, `git clone --mirror` and `git bundle --all` do, with small files that aren't in git, such as a `.env` that isn't ignored. Don't mirror a project you work on in Cellix.
- **A file you ignore only after a checkpoint has seen it stays in later checkpoints**, with its new contents. And after an undo, look over files that were ignored at one time and not at another: Undo can take one away that you made, or bring back one you deleted. The next version mends both.
- While another Cellix has the same folder open and is saving, the window waits for it. That's a moment, unless the other one hangs. What you type meanwhile isn't lost.
- If saving the workspace fails after a `cellix server stop` was decided, the server stays, but the notebook's cells it ended have ended.
- After an answer from the terminal was lost, presses in that window can be refused for up to 1.25 seconds as its size changes. Keys and the wheel go on.
- An Esc pressed in the same instant as the terminal's answer arrives can be read as Alt with the answer's next letter, and be lost. Press it again.
- Alt+Esc, or Esc twice at once, in the instant a terminal's answer arrives cut in two, can count as two presses of Esc.
- A terminal that takes longer than a quarter of a second to answer can write its answer into the shell right after you leave Cellix, as before.
- The other points under Known in 0.41.5 stand, except those about an agent started a moment before a stop, typing as you come back to the window, and a short card's replies, which are fixed here.

## [0.41.5] - 2026-12-25

Before you update:
- **Restart running workspace servers after the update**, or the old version goes on running in them. Let your notebooks' cells finish and save the notebooks first: a server from before this version doesn't keep their results as it stops.

### Fixed
- **Stopping a notebook stops its cells.** Closing its tab, Restart Kernel, Quit and closing the last window now stop the cell that's running and the ones waiting, and ask the kernel to end. Before a close or a quit stops cells, Cellix asks and says how many; Restart Kernel stops them without asking. Where the workspace can stay open without its window, Quit also offers Keep Running, which lets the cells go on. Stay Open cancels the closing, but cells that are being stopped already still stop. Cellix saves what it has received of a cell's output, unless you choose not to save it or the file can't be written. If Cellix can't tell whether a kernel has ended, a notification says so, with its process number where that's known, and stays until you dismiss it. While the workspace stays open, a click on it goes to the notebook's tab, or to the notebook that's at its path now; in Desktop, its button does.
- **A notebook's result that no longer fits its cell isn't lost.** One kept with your unsaved edits, whose cell has changed by the time you open the folder again, gets a notebook of its own, and Notifications says where.
- **A notebook's kernel that dies by itself** no longer leaves its cell showing as running. The next cell you run starts a new kernel.
- **An agent that may not have got the word to stop is named.** When you stop a workspace, Cellix waits, two seconds at most, until the word has gone out to each agent. Any it can't be sure of are listed by name in Notifications when you open the workspace again. After Stop and Quit, an agent with a conversation to resume is then told to stop once more, where Cellix can tell it for certain, and Notifications says what came of it. While that isn't certain, its card says so, and Resume asks first. Check that it has stopped before you choose Resume Anyway, or it can run twice.
- **A notification no longer brings up another agent in place of one whose tab has closed.** For an agent's ordinary news, its button says Show Agents then, and lists them. Closing what came up could end the wrong one.
- **An agent known to be in another terminal is no longer taken for one of your tabs.** Its news went to the tab of the same agent here: that tab was marked, rang, and stayed tied to the other session. While a tab's question waits, news from a second agent in the same program no longer hides it, unless that one asks too.
- **A comment or reply that may have been posted: look first, then retry.** Open in Doc is the button that stands out now, where Cellix knows the document's link, and Retry, which could post it twice, is always a plain one. The head of the pane counts such a comment as unsure and no longer as posted.
- **A press on the edge of a comment card's button is that button's.** On its lowest few pixels, the button below took the press: Post to Doc under Post Reply or Copy, or, on a narrow card, Send under Accept Rewrite. On its right edge nothing happened. Over the cards, the top edge of Send was Check My Review's.
- **The notice of comments left in a file of their own is no longer missed** when Cellix opens a folder's tabs again. It could stay away till the next open.
- **A harness lead whose start was cut short can be opened again when Cellix can tell that nothing started**, without restarting the computer. Where Cellix can't tell whether the lead runs, it says "may be running", why, and what to do. A start that's refused because a lead may already be running, or because the harness is paused, no longer changes which agent leads.
- **The window no longer goes deaf when the system changes between light and dark.** With a report from the terminal that Cellix doesn't know, every key and click was lost until you typed c or u.
- **Enter ends a line as the file does.** In a file with Windows line ends it put in a plain one. Commands that add, copy, move or comment lines do the same, and Backspace and Delete take such a line end whole.
- **Track Changes with several cursors.** A paste over a selection reaches every cursor, one Undo takes it back whole, and a Windows line end is no longer split. With words selected, Cut marks those and nothing else: it could leave them and mark the character before another cursor instead.
- **On macOS, `cellix server ls` and `stop` no longer miss a healthy server** that had answered and closed the connection already, or whose answer was long. It could be shown as not answering, and `--all` left it out.

### Known
- **If the Cellix process that runs a notebook is killed while a cell runs, the cell ends too**, and what it had printed since the last save is gone. That's the workspace's server where it has one; closing a window alone doesn't end it. Run the cell again.
- If a kernel takes too long to stop, the last of its cell's output can be missing.
- If you rename a notebook while its cell runs, the result stays in the open tab, unsaved, and goes into no file. Copy what you need before you close the tab.
- A program that a notebook's cell started on its own, in the background, can run on after the kernel is stopped. End it yourself.
- If you close a notebook whose old kernel may still be running and open it again, its first cell starts a new kernel without asking. The notification about the old one stays, with its process number if that's known.
- **A stop doesn't reach an agent the workspace hasn't joined yet**, as one started a moment before. It runs on, and you find it as a running tab when you open the workspace again, if it answers then. If there's no such tab, make sure that its process has ended before you start it again.
- **A question can go unseen in rare cases. Look in the tab itself:**
  - where the tab's command starts a program like tmux that Cellix doesn't know, and that doesn't pass on the tab's name;
  - where the agent runs in a tmux first started from another tab that has closed since;
  - where a second agent of the same kind runs in tmux inside a tab whose own agent has said something already;
  - where several tabs run the same agent and nothing in its news says which tab it's from;
  - where two agents give no session of their own: the second one's question takes the first one's place in the list.
- Before a tab's own agent has said its first word, one outside Cellix that can't be told apart can be taken for it.
- Where a harness lead's program may already have begun, or its start was cut short in an earlier version, Cellix can't tell whether it runs, even if it does: look for its tab. If it isn't there, restart the computer, then press Retry.
- If a lead's new agent can't start, as when it isn't signed in, it still counts as the lead. Change it back in Manage harness.
- If a server's list has changed since you were asked about a stop, cancel and press Stop again. Ctrl+C doesn't take back a `cellix server stop` that was sent.
- **Where a reply may have been posted**, look in the document before you press Retry.
- What you type in the first moment after coming back to Cellix's window can be lost, for up to a quarter of a second, or a second in tmux. If you switch away again in that same moment, Cellix can miss it, and a request that came while you were away may take your first press on return. Look before you press.
- With the pointer on the lowest edge of a comment card's button, or the top edge of Send over the cards, the button beside that edge can light up. The press is right.
- In a narrow pane, a card you haven't pressed doesn't say that a reply of yours failed or may have been posted, and the head's count is of comments only. Press the card to see its replies.
- On a disk that can't lock files, as some network drives, Cellix keeps your unsaved comments in their own file but doesn't tell you of it the next time you open the project. Look for `threads.mine-` files in `.cellix`.
- The other points under Known in 0.41.4 stand, except those named as fixed here.

## [0.41.4] - 2026-12-25

Before you update:
- **Restart running workspace servers after the update**, or the old version goes on running in them.

### Fixed
- **Undo in Comments keeps what came in since.** It takes back only the last comment action. An answer that arrived meanwhile stays, and so does a comment written after it.
- **Cellix checks for outside changes before it saves your comments.** If the comments file was changed elsewhere and yours changed too, or the file can't be read, Cellix leaves it alone and asks which to keep. Meanwhile it puts yours in a file of their own, `.cellix/threads.mine-1.json` or the next free number, and shows you the name once they're there. After a crash or a logout, it tells you of that file the next time you open the project.
- **A plan's comments go to the agent that sent the plan, as you left them.** One you edited, resolved or deleted before you answered could still go out as it was, and one could go to another agent that you wrote to first.
- **A comment or reply can't be edited while it's being posted** to a remote document. It could be shown as posted with words the document never got.
- **"An agent needs you" counts only agents that wait for you.** An answer to a comment, a port two agents want and a file two agents write are said, but no longer counted. Logs, locks and a tool's own database that several agents write aren't mentioned at all where they're outside the project or git ignores them. Dismiss in Desktop now reaches the bar at the bottom of the workspace too.
- **An agent's next question isn't hidden** when you dismissed the one before it with ×.
- **An agent's suggestion that is only a picture's name** is shown word for word instead of empty.
- **Desktop no longer refuses the first click for a resize it saw before it drew anything.** Right after a workspace opened, a click could be answered with "It moved as you pressed".
- **The side pane's header in a narrow window.** Where the pane has the window's top row, its tabs are on the left and its icons on the right, with one button to hide it. The icons go where there's no room for them; that button stays.
- **Keys, clicks and pastes that arrive in pieces**, as over a slow connection, no longer hold the window still.
- **Delete with several cursors no longer ends Cellix** when one stands at the very end of the file, and it takes the character at every cursor.
- **Enter between brackets leaves the cursor on the new line**, also where the selected text ended at the opening bracket. There it stood past the end of the file, and the next key could end Cellix. With several cursors, each stays.
- **Pasted lines end as the file's own lines do.** Some terminals, VS Code's among them, send a carriage return for each line's end, and Cellix saved it as it came.
- **`cellix server stop` works from a shell with another data folder**, and `--all` leaves the servers that report another data folder alone and names them. It says why a server can't be stopped, and says so where it can't tell what runs.
- **The notebook toolbar in a narrow pane.** The kernel's status no longer covers the buttons. Where there's no room for it, it's in the … menu.
- **A notebook's messages name a cell by its first line** and say what to do next.
- **A comment's … button in a very narrow panel** no longer lies over Send to Agent.

### Known
- **Save a notebook and let all its cells finish before you close its last window.** Don't rely on Cellix saving a cell's results by itself until all cells have finished and the notebook has no unsaved edits: a crash, or closing the last window before that, can lose them. After closing the tab, the running cell and the ones waiting still run, and what they print is lost. Quit and Restart Kernel don't stop a cell properly either: it can run on for a while or be cut off.
- **An agent can run on after you stop its workspace**, if you stop it within a moment of the agent's start or while the agent isn't taking input. Open the same workspace again: if the agent is still running, close its tab to stop it. If there's no such tab, make sure that its process has ended before you resume it from the list of stopped agents, as Resume could start it a second time.
- **In a script, wait until `cellix server ls` names an agent before you stop its server.** If the stop exits 6, that folder's server wasn't stopped: what it would end changed since it was listed, or couldn't be checked. List it again, look at it, and use the new `--expect`. "left running" says what ran at that moment, whatever the exit code.
- **If keys and clicks stop doing anything, type c.** A notice from the terminal that the system changed between light and dark, left on by another program, can make Cellix wait for one. What was typed before it is lost.
- **Where a reply may have been posted**, look in the document before you press Retry.
- On a disk that can't lock files, as some network drives, Cellix keeps your unsaved comments in their own file but doesn't tell you of it the next time you open the project. Look for `threads.mine-` files in `.cellix`.
- Enter adds a plain line end in a file with Windows line ends, and a paste over a selection with Track Changes can split one. Check such a file before you commit it.
- The tab row goes by where the tabs are as your press arrives. If one closes in that moment, you can hit its neighbour.
- A first click right after Cellix starts can still be refused: in a terminal if its size changed as Cellix started, in Desktop if you resize the window at that moment. Click again.
- If a notebook's kernel itself dies, its cell goes on showing as running. Use Restart Kernel.
- A change made to a file in the very moment a chat agent writes it can still be lost. So can one that another program makes to the comments file in the very moment Cellix saves it.
- Where Cellix can't write the file of its own for your unsaved comments either, as on a full disk, it says so, and a crash can lose them.
- Undo From Here takes back work begun while its question is open. Redo brings it back.
- If you type a reason to reject the same change in two windows at once and the change goes away, only the last one reaches your clipboard.
- Going back to a point can write a filtered file's filtered text, where a `.gitattributes` that git ignores, or one above a workspace in a subfolder, was removed since. The point to redo has the file as it was.
- In a workspace that is a folder inside a larger repository, Commit also takes what's staged outside that folder, without showing it. Look at `git status` first.
- An approved plan can differ from what the agent goes on with, if the plan file changes while you read it. A plan you edit and save before you approve may not reach the agent: don't save it first.
- What you type in the first moment after coming back to Cellix's window can be lost, for up to a quarter of a second, or a second in tmux; longest where the terminal is slow to answer or doesn't. If you switch away again in that same moment, Cellix can miss it, and a request that came while you were away may take your first press on return. Look before you press.
- `cellix server stop --all` can still stop a server of 0.41.3 or earlier that belongs to another data folder, as that server can't say which it is. Name the folder instead.

## [0.41.3] - 2026-12-25

Before you update:
- **Restart running workspace servers after the update.** With a server from 0.41.2 or earlier still running, changing the window's size during a drag can set a picture's width, complete a click in a program in the side pane, or type a file's name into an agent's prompt.

### Fixed
- **A press lands on the button you pressed after a font zoom.** Where Cellix is drawn as pictures in a terminal, a press made just after the size of the characters changed could land on a neighbouring button, Allow instead of Deny for example. Cellix now takes no press from the moment the window changes until it's drawn at its new size, and says so. A drag under way is let go of, so nothing is dropped in the wrong place. The wheel and the keys go on working.
- **A chat agent can't write over what it hasn't read.** Once it has read part of a file, it may replace that file only if it was given all of what stands there now, saved or not. Otherwise it's told to read the whole file first.
- **Notebooks and chat agents.** An agent that reads an open notebook gets the notebook itself, your unsaved edits included, and what it writes back is checked before it's taken.
- **A cell's result goes only under the code that ran.** If that cell's code changed meanwhile, or Cellix can't tell for certain which cell it was after the notebook changed on disk, the result is dropped and Cellix says so. A cell that's running or waiting can't be run again. A finished result that couldn't be saved stays in its tab, and its cell can't be run again until a save succeeds.
- **Words outside a notebook's cells aren't lost without a word.** Save refuses such a page, keeps your text and tells you to undo or to move the words into a cell.
- **`cellix --wait` takes several files**, and each gets its own comments. A file that can't be written no longer costs the others theirs, and what couldn't be handed back is printed.
- **`cellix --wait` leaves the project's waiting comments alone.** It could take them away, or write them into the file it opened.

### Changed
- **Track Changes doesn't cover notebooks.** Its marks could end up inside a cell's code. Outside changes to a notebook are shown directly, and Apply as Suggestion is refused there; Accept Rewrite works.
- **Under `cellix --wait`, only the files waited for take comments**, and rejecting an agent's change asks for no reason, as nobody would read it.

### Known
- **Let a notebook's cells finish before you close its tab, quit or restart the kernel.** After closing the tab, the running cell and the ones waiting still run, and what they print is lost. Quit and Restart Kernel don't stop a cell properly either: it can run on for a while or be cut off.
- **Look before you undo something in Comments.** Undo puts the whole comment back as it was before, so an answer that has come in since is lost, in the saved file too. If you delete the newest comment and write another, Undo can replace the new one with the old.
- Comments on a waiting plan can go to another agent that you write to before you answer the plan. Answer the plan first.
- If you edit or delete a comment on a plan kept outside the project, the agent can still get it as it was. Say what changed in a new comment.
- If you edit a reply while it's being posted to a remote document, Cellix can show your new words as posted though the document got the old ones. Wait until it's posted.
- In a narrow notebook, the kernel's status is drawn over the toolbar's icons. The buttons still work.
- An agent's suggestion that is only a picture's file name is shown empty. Look at the file after Accept Rewrite.
- If a notebook's kernel itself dies, its cell goes on showing as running. Use Restart Kernel.
- A change made to a file in the very moment a chat agent writes it can still be lost.
- Undo From Here takes back work begun while its question is open. Redo brings it back.
- If you type a reason to reject the same change in two windows at once and the change goes away, only the last one reaches your clipboard.
- Going back to a point can write a filtered file's filtered text, where a `.gitattributes` that git ignores, or one above a workspace in a subfolder, was removed since. The point to redo has the file as it was.
- In a workspace that is a folder inside a larger repository, Commit also takes what's staged outside that folder, without showing it. Look at `git status` first.
- An approved plan can differ from what the agent goes on with, if the plan file changes while you read it. A plan you edit and save before you approve doesn't reach the agent: don't save it first.
- **Approve on…** answers whichever plan waits when the other machine replies. Leave the plan open until it has.
- What you type in the first moment after coming back to Cellix's window can be lost, for up to a quarter of a second, or a second in tmux; longest where the terminal is slow to answer or doesn't. If you switch away again in that same moment, Cellix can miss it, and a request that came while you were away may take your first press on return. Look before you press.
- Over a slow connection, a key, a click or a paste that arrives in pieces can hold the window still until the rest is there. Where another program has left the terminal's input in non-blocking mode, such a click could answer a change that came in between.
- `cellix server stop --all` can also stop the server of another Cellix data folder that has opened the same project. Name the folder instead.
- Dismissing an agent's question with × in the terminal can hide its next one. Look at the agent's tab.

## [0.41.2] - 2026-12-25

Before you update:
- **Turns saved before 0.41.2 can't be undone afterwards.** Until now Cellix didn't record which worktree a turn belonged to, so undoing an old one could bring in another worktree's files. Undo what you still want to undo before you update. Turns made after the update can be undone as before.
- **If an agent worked while a PDF was open in Cellix, look at that PDF.** 0.41.1 and earlier could empty or damage it (see below). `git status` shows it if the PDF is in git.

### Fixed
- **Undo keeps worktrees apart.** Undo Turn, Undo From Here and Redo use only what was saved in the worktree you're in. Before, linked worktrees of one repository shared their turns, and undoing in one could write another's files.
- **Undo Turn takes back only what it names.** The question lists the files it's about. If a new turn has begun since you were asked, nothing is undone and you can ask again. A turn whose end wasn't saved is no longer offered.
- **Undo and going back to a point never write over what no point holds**, such as a file over 10 MB, a file git ignores or one saved a moment ago. Those files are left as they are, and a list gives the reason for each.
- **Undo also takes back a change to a file's executable bit**, and no longer writes through a link to the file it leads to.
- **Discard, Stage and Unstage take a file's name as it is.** A name with `*`, `[` or `:` in it could reach other files too. A file whose place was taken by a folder is no longer discarded together with that folder.
- **You answer the change you see.** Accept, Reject, Keep, Discard and Allow count only when the change was really on your screen, whole and uncovered, and the button stood where you pressed it. Otherwise nothing is sent, and Cellix says why. This holds over a slow connection too.
- **A waiting change is no longer lost** when you open Settings, a sidebar page or Compass, or press Esc. The status bar says it waits, and it comes back once that page closes; after Esc, press it there. The words you typed for a rejection go to your clipboard if the change goes away.
- **Comments under `cellix --wait` reach a file outside the project.** Every comment on such a file, a plan in `/tmp` for example, was lost without a word since 0.2.2.
- **PDFs can't be emptied or damaged through Cellix.** With a PDF open as a tab, an agent that saved it through the editor connection, or a chat agent that read it and wrote it back, could leave it empty. Replace All and comments under `cellix --wait` could change a PDF made up of plain text.

### Changed
- **`cellix --wait` takes text files only.** For a PDF, a picture or a notebook it says so at once; open those with `cellix <file>`. Comments made on a PDF that way were lost without a word before.
- **Replace All leaves PDFs out** and says how many it left.
- **A rename that's only partly staged can't be discarded in one go.** Cellix tells you the steps.
- **Saving a page you can only read** says that it's read only.

### Known
- Undo From Here takes back work begun while its question is open. Redo brings it back.
- If you type a reason to reject the same change in two windows at once and the change goes away, only the last one reaches your clipboard.
- Going back to a point can write a filtered file's filtered text, where a `.gitattributes` that git ignores, or one above a workspace in a subfolder, was removed since. The point to redo has the file as it was.
- In a workspace that is a folder inside a larger repository, Commit also takes what's staged outside that folder, without showing it. Look at `git status` first.
- An approved plan can differ from what the agent goes on with, if the plan file changes while you read it. A plan you edit and save before you approve doesn't reach the agent: don't save it first.
- **Approve on…** answers whichever plan waits when the other machine replies. Leave the plan open until it has.
- What you type in the first moment after coming back to Cellix's window can be lost, for up to a quarter of a second, or a second in tmux; longest where the terminal is slow to answer or doesn't. If you switch away again in that same moment, Cellix can miss it, and a request that came while you were away may take your first press on return. Look before you press.
- Over a slow connection, a key, a click or a paste that arrives in pieces can hold the window still until the rest is there. Where another program has left the terminal's input in non-blocking mode, such a click could answer a change that came in between.
- With several files after `cellix --wait`, only the last gets its comments. Give one at a time.
- `cellix --wait` can take away comments that wait to be sent to an agent in that project.
- `cellix server stop --all` can also stop the server of another Cellix data folder that has opened the same project. Name the folder instead.
- Dismissing an agent's question with × in the terminal can hide its next one. Look at the agent's tab.
- **Notebooks and chat agents.** A chat agent that reads an open notebook gets Cellix's page, not the file, and writing it back breaks the notebook; a very large file still loading is given only in part. Close the tab, or wait until it has loaded, before a chat agent works on it.
- With **Track Changes** on, a notebook changed twice from outside can show its raw text. Don't save it then: close it without saving. Saving can write a notebook without cells.
- A chat agent's edit can overwrite a change made on disk while the same file has unsaved edits in Cellix. Save first.
- If a notebook changes on disk while one of its cells runs, Cellix can crash, or put the result in another cell and save it there. Let the cell finish first.

## [0.41.1] - 2026-12-24

Before you update:
- **Security: Keep, in Review, went past git's filters.** In 0.41.0 and every version since 0.1.0, keeping a change in a file that git filters as it's staged put the file's own text in git's index. A password or key that your filter takes out was staged as it is, and with Git LFS the whole file was, instead of its pointer. Only repositories with such a filter (`filter=` in `.gitattributes`) are affected.
  - **What to check:** if you have used Keep in such a repository, look through what's staged (`git diff --cached`) and the commits made since. If a secret was committed and pushed, change it.

### Fixed
- **Keep refuses a file that git filters, and says what to do.** It sends you to Source Control to stage the whole file only where the filter is set up on this machine and its rule on disk is the staged one. Otherwise it says what to check first. Files with `ident` or an encoding of their own are refused the same way.

### Known
- In a repository that converts line endings (`eol=crlf`, `autocrlf`), Keep can still stage the endings as they are on disk. The file then shows as changed again.
- If a file changes just as you press Keep, or holds the same block twice, Keep can stage older text or the other block. It never changes the file itself. A fix is under way; until then look at `git diff --cached` before you commit.
- In a workspace that is a folder inside a larger repository, changed files can be looked for in the wrong place. Open the repository's top folder instead.
- The note in 0.41.0 on answering a proposed change while you see it still holds.

## [0.41.0] - 2026-12-24

Before you update:
- **Programs already running keep the old way of taking a size until they end.** The fixes to sizes below reach a terminal or an agent started after the update.
- **A proposed change can still be answered or lost out of sight.** While an agent waits for your answer to a change, opening Settings, a sidebar page or Compass, or pressing Esc, can put the change away: it can then only be rejected. Answer it while you see it. A fix is under way.

### Added
- **Helpers stand under the agent that started them, in its colour.** A lead has a colour of its own, cyan or orchid, on its row, on the lines its helpers hang from and at the start of each helper's tab, in the side pane and in the agents layout. It keeps the colour when Cellix restarts.
- **Fold a lead's helpers away** with the arrow after its name. Folded, it says how many there are, and still says when one of them needs you.
- **Put Under**, in an agent's menu, shows an agent under another. When a lead has ended, its helpers stay together under a quiet line, and Put Under moves them all at once. It changes only what's shown: who may read, stop or answer an agent stays as it was.

### Changed
- **What needs you says so the same way everywhere**: an agent's row, Compass and the notifications use the same words, shape and colour. A failure's red is stronger on the dark theme.

### Fixed
- **A new size always reaches a running terminal or agent.** After a zoom, a change of font or a resize, a program could keep its old size until you typed in it.
- **`cellix attach` passes on its terminal's new size**, and typing no longer brings the old one back.
- **Words stand in the middle of their boxes** in the agents layout, and in the line that says what an agent asks. Agents' names stand level with the time beside them.
- **An idle agent's dot keeps clear of a tab's shortened name** in the agents layout.

## [0.40.1] - 2026-12-24

Before you update:
- **Security, on Linux machines you share with other accounts: they could read a page you opened in the browser, and stand in for your Cellix.** Three things were kept in the temporary folder every account shares, without checking who had made the place first.
  - In 0.40.0 and every version since 0.1.0, **Open in Browser** on a Markdown file wrote the page to a fixed folder there. Other accounts could read it, and one could prepare the place so that your Cellix wrote the page over a file of yours.
  - In 0.36.0 to 0.40.0, undoing an agent's turn could leave copies of the file there, for a moment, where other accounts could read them.
  - In 0.38.0 to 0.40.0, a window could connect to a server another account had put where yours belongs, which would then see what you type. In versions since 0.1.0, a plan sent for review and pictures of the side pane could be written to a folder another account had made.

  0.40.1 keeps pages in Cellix's own cache, readable only by you. It uses its shared folder only where you made it and nobody else can write to it, and otherwise says what's wrong and what to do. A server running when you update is still reached.

  Until you update, stop the servers that run (`cellix server stop --all`), as they aren't found from the new place, and start Cellix with `TMPDIR` set to a folder only you can enter: `mkdir -p -m 700 ~/.cellix-tmp && export TMPDIR=~/.cellix-tmp`, in every terminal you use it from. Desktop started from its icon doesn't see what a terminal sets. A Mac gives each account its own temporary folder and isn't affected.
- **A container that runs as another user** and mounts `~/.local/share/cellix` can't read Cellix's plugins there any more. Run it as your own user, or give it a copy of the folder.

### Fixed
- **A page over a file no longer lets keys change that file.** In 0.40.0 and earlier, with Settings, Compass, Review, Project setup or Task open, some keys still reached the file behind it: Backspace and Delete in Settings, and plain letters, undo and a paste in Compass. With autosave on, the change was saved. Nothing typed, pasted or run on a page changes the file behind it now, and Save there says the file isn't saved. If you have used those pages with a file open, look over your latest changes with `git diff`.
- **Ctrl+F in Settings stays with Settings' own filter**, and the project search and Ask Compass's question never take each other's typing.
- **What Cellix keeps is readable only by you.** Since 0.1.0, much of what Cellix keeps in `~/.cache/cellix`, `~/.local/share/cellix` and `~/.config/cellix` could be read by other accounts on the same machine, Macs too, where your home folder let them in: review comments not yet sent, figures typeset from your documents and what LaTeX said of them, side conversations, the files you opened lately, your spelling words. Cellix now closes its own folders to everyone else each time it starts, and Desktop closes its own. What earlier versions left inside isn't changed, but nobody else can reach it. A folder you linked elsewhere yourself is left as it is, so close that one yourself (`chmod 700`).
- **A conversation moved from another machine is readable only by you** where it's kept.
- **Open in Browser says why** when a file's page can't be written, rather than that there's nothing to open.
- **Your word list, recent files and unsent comments aren't written over when they can't be read**, as after running Cellix with `sudo`.

## [0.40.0] - 2026-12-23

Before you update:
- **Security: in 0.39.2 and earlier, an ACP agent's permission card didn't show the command.** When an agent Cellix runs over the Agent Client Protocol asked to run a command, its card showed only the agent's own title for the request, and a title could describe something other than the command. In 0.40 the card shows the command itself, whole. Until you update, press Allow on an ACP agent's card only when you know what it would run. Agents in a terminal tab (Claude Code, Codex, Gemini CLI) ask in their own terminal and aren't affected.
- **Update every machine before moving agents between them.** A 0.39 window and a 0.40 server still open each other, but a 0.39.2 window can't dismiss a 0.40 server's notifications until it's reopened.
- **Known limitation: one card still cuts a long command.** The card asking whether an agent may start another shows a long command cut with "…", and Allow works on it.
- **Known limitation: a logout ends some agents.** A workspace server ended by a logout or a signal keeps your edits, then ends the agents it runs itself (those in a chat view) and terminals not held by a host of their own. The next open lists what ended; a conversation's text isn't kept.
- **Known limitation: two rare cases after a move (#225).** An agent marked "may still be running" can be cleared by a later agent given the same internal name, and a resume whose start fails after it took the record can lose that record.

### Added
- **The ACP permission card shows what will run.** Its heading says what is asked ("asks to run a command", "asks to edit a file"), the agent's own title stands under it, and the command, the folder it runs in, the workspace's folder and, from another machine, which machine are shown whole. Allow stays dimmed until every row has been on screen long enough to read ("Read 3 more rows to allow"); Deny always works. An edit's card names each file and the size of its change.
- **Link an agent to a harness role from Manage harness.** A role nobody is offers **Link an agent…** beside its Open while an agent other than the lead is running. Its menu lists those agents, each with what it's doing and who started it, or the role it is now. Picking one makes it that role, moving it from any other, and keeps it after a restart. A linked role has **Unlink**, which takes the label off while the agent runs on. The menu does what `cellix agent role` does.
- **Quitting keeps your unsaved edits and their undo.** Quitting the last window on a workspace where nothing runs asks nothing: the workspace keeps your unsaved edits with their undo, and Undo still works after a restart. Only **Stop and Quit**, offered where agents or jobs run, ends the workspace. Desktop asks before closing only where something would end.
- **Edits kept for a folder are asked about when Cellix can't match them to its files.** It asks "Put back the edits kept for this folder?" rather than opening them. **Keep Aside** sets them aside, and **File: Put Back Kept Edits…** asks again later. A damaged copy, or another folder's, is kept, never deleted.
- **Agents rows say which agent is which.** Each row shows the name other agents reach it by, then its tab's title. A press opens the agent wherever you are. Right-click a row for Open in Tab, **Send to Background** (the tab goes, the agent runs on), Rename… and Stop…, which says what stopping loses.
- **Desktop's sidebar says what each workspace wants:** who needs you ("Codex and 1 more need you"), a failed run, or a finished turn you haven't seen.
- **Desktop's machine page lists its workspace servers**, with what runs, memory and CPU, and **Restart** and **Stop**. Stop says first what it would end.
- **Desktop's Split button has a menu:** the workspace to put beside this one, or, with a split on, change a side, swap sides or close the split.
- **A machine can have several terminals in Desktop.** Each press of the terminal button beside a machine's name opens another: Terminal, Terminal 2, Terminal 3, each with its own row and closed on its own. Before, a second press went back to the first.
- **Agents can check the pages they build.** The Claude Code, Codex and Gemini CLI plugins teach them to look at a page at phone, tablet and desktop sizes in light and dark, and to audit it for console and network errors, layout overflow and shift, and accessibility with `cellix browser`.
- **`cellix todo parent N M|none`** moves a to-do under another, or back to the top.
- **A Vitrine workspace opened through its console has Desktop's browser and ports**, carried to the machine's own `localhost`. Mac only, and not yet tried on a real Vitrine machine.

### Changed
- **Deny from Notifications; Allow on the card.** In the terminal's Notifications, a row that asks something now has **Deny** beside **Go to Tab**. Deny answers only the request the row showed, unchanged, once it has stood 300 ms. A row that changed or moved under the pointer just before the press is left alone, and the layer's title says so. Allow stays on the request's own card, where all of it shows, and the row says so: "Allow it on its card" under its title, with its badge reading ASKS rather than APPROVE. Allow stays there because the list doesn't yet show which checkout a command would run in when two workspaces share a folder's name, so it returns to the list once a row tells them apart. Desktop's Notifications page keeps Go to Tab only.
- **Ports:** the address is the link, and a quiet stop square ends the forward. In a narrow pane the program's name is cut first, never the port.
- **A stopped server's bar offers Quit.**
- **Dialogs:** buttons line up and stand apart from the words, and a destructive button's red is easier to read. In the light theme, the other workspaces' names and "needs you" stay readable at the foot behind a menu.
- **Menus cover the words they open over whole, or not at all.** A site's question in the browser sets the asking site apart and shows a long address whole.
- **The branch looks the same in the Explorer's and Source Control's headings.**
- **`cellix server ls`, `stop` and `restart` only look.** They never say nothing runs where something does, and `ls` also lists what runs in a folder with no server.
- **The state route is still opt-in** (`CELLIX_STATE=on`).

### Fixed
- **The harness's roles are linked to agents, whoever started them.** A lead asked to start the harness started its reviewer, and Manage harness didn't show it as the reviewer. An agent started with `cellix agent run --role reviewer` is now that role on Team's row, with its state and an **Open** that shows it, and in Give, after Cellix or the Mac restarts too. Started with no task, it gets its role's words. The lead is told how on its next start, with no approval again. An agent started without `--role` is told the roles, and `cellix agent role NAME ROLE` says which one it is afterwards. Two agents with one role are both shown, with the one Give picks. A role is only a label: it gives an agent nothing it couldn't do without one, and nothing can be named the lead's role.
- **Harness approvals last across a restart.** A Mac can give a folder's disk another number when it restarts, and approvals keyed to it were refused. Approval records now also keep the disk's own identity, which lasts. A record approved before this update gains it the first time it's read; one first read after a restart can't be matched, and Cellix says so: `cellix harness set-aside` keeps it aside, then approve the harness again. A 0.39 Cellix refuses a record 0.40 has updated.
- **Nothing is committed or deleted that you weren't shown.** Review's **Commit** commits what Review showed as staged, or nothing; before, files an agent staged while you typed the message were committed with it. Source Control's **Commit** and **Commit All** commit what they listed, or nothing. **Discard** of an agent's worktree and **Remove Worktree** list what git can't bring back (ignored files such as `.env`, and new files over 10 MB), and discard nothing if something new has appeared. **Merge** names new files too large for Review and offers **Leave It Out** or **Include It**; before, they went into the project's history unseen.
- **Save never writes over a change it hasn't asked about,** even one made just before you pressed. An ACP agent's write is refused where the file has unsaved edits it wasn't given, and Review's Discard checks the file is still what it showed.
- **Cellix no longer ends what you left running.** 0.39.0's three cases are closed. An agent that another started runs on when its starter can't be reached, and its row says so until you stop it. An agent moved to another machine whose end was never seen here is shown as "May still be running", and starts here only after you say so in a question that names the machine.
- **An ACP agent's request can be answered in Desktop.** In 0.39.2's Desktop, Allow, Always Allow and Deny on such a card all did nothing, saying "this question wasn't all in view" however large the window was. Until you update, answer it by opening the same folder with `cellix` in a terminal, or stop the turn with Esc.
- **A request counts only the time you could see it.** A card that came while its window was hidden, behind another window, in a background tab or under a dialog could have Allow lit the moment you came back. Its time now starts when you see it, in the terminal and in Desktop; what you had already read stays read.
- **A stopped agent's card takes each press once.** Two quick clicks on Close could close a second card you hadn't seen. 0.39.2 has this too.
- **Your edits are kept before Cellix lets the terminal go.** A stop as the terminal closed could end Cellix while it was still keeping them. 0.39.2 has this too.
- **A workspace card's Stop ends only what the card showed,** not a job or helper started since.
- **The card asking to start an agent shows over every page and layout.** A lead asked from Manage harness waited on a card nobody could see.
- **A workspace server with a chat view open ends on a logout or a signal.** It ignored them until the system killed it.
- **A page an agent opens that fails in the terminal browser asks you again** when sent on to Desktop, and so does `terminal-browser open` in the side pane.
- **A restart whose new server comes too late fails and says why,** naming the process. Your folder stays with the old server.
- **The Chrome Web Store's own Add to Chrome button goes through Cellix's review,** as Install does; before, it offered to save the extension's file. Tried in a real window on a page of our own with the same button, not yet on the real store.

## [0.39.2] - 2026-12-22

Before you update:
- **Known limitation: read a request before you press.** When a hidden Desktop window or workspace comes to the front with a request on it, its buttons work at once, so read before you press. A button still answers only the request it shows, with the button you see. Planned for 0.40.
- **Known limitation: a long command is shown cut.** A card asking whether an agent may start a long command shows it cut with "…", keeping its start and its end, and a command of several lines shows its first with how many more it has. Allow still works on it. A later version shows the whole command.

### Changed
- **Notifications opens a request; it no longer answers it.** In the terminal's Notifications and on Desktop's Notifications page, a row that asks something now has **Go to Tab** instead of **Allow** and **Deny**. It opens the request's own card, which answers it, and says so if the request has gone. A window of 0.39.0 can't answer from its list either: the workspace refuses. Why: a list can't yet show which request you saw, so a row that changed under the pointer just before a press could approve another agent's request. Answering from the list returns in 0.40, once Cellix can prove which request the row showed and that it stood long enough to be read.

### Fixed
- **Two agents asking to start the same name each get their own card.** Allow on one never starts the other, nor a later request under that name. The question's number comes from the workspace's server. A Cellix of before 0.39.2 still running a folder can't tell two such cards apart: its card says so and answers nothing until it's restarted.
- **A card answers only the question it showed.** The card asking whether an agent may start another, and an ACP agent's permission card, take no press when another question came in its place since the window last showed it, and a press takes the button the window showed where you pressed, even if the window was resized since. After a resize, or once a menu or Notifications that stood over a card has gone, the card waits until it shows again. A press on a question that has just appeared waits 300 ms, as dialogs do. Allow on a card that wasn't all in view, cut short by the window's edge or partly under another card, does nothing and says to make the window larger or answer what covers it; Deny works wherever it shows whole. Words a card cuts short are marked with "…" in every terminal, with or without pictures, and a press grants nothing if the card's words didn't show as it laid them out. A tab or other control character in a command shows as a mark (⇥, ␛), and a card too narrow to show 24 columns of its title asks you to make the window larger before Allow works.
- **Go to Tab on a request waiting behind another says so.** It opens the request in front and says which one comes first, rather than showing another's card without a word. Every window shows waiting requests in the order they were asked, and a card stays up until the workspace has taken your answer.
- **Allow never means "always".** An ACP agent that offers only to allow, or deny, for good gets a button saying **Always Allow** or **Always Deny**, and plain Allow and Deny are shown only when the agent offers them. Each ask is numbered by Cellix, so an agent reusing a request number, or starting again in the same tab, can't have an old answer taken for the new one.
- **A press on a Notifications row or a workspace card acts on what you saw, or on nothing.** A row or card that moved or changed under the pointer just before the press is left alone, and the status bar says so. Dismiss and a card's Stop wait 300 ms after another row comes under them.
- **An agent's write no longer erases your saved change.** When an agent that writes files through Cellix (an ACP agent) had read a file and the file changed before it wrote, as when you saved it while its Allow card waited, its write replaced your change. The write is now refused and the agent is told to read the file again. Agents in a terminal tab write files themselves and aren't covered.
- **Review and To-dos act on the row you saw.** Keep and Discard in Review, and every press in To-dos, act on the change or the to-do the window showed where you pressed. If the list has just moved under the pointer, the press does nothing. **Clear done** takes only the finished to-dos you have seen.
- **An open to-do's finished sub-tasks fold away** under **Show 1 done**, so what's left is what you see.
- **Closing a remote document takes its comments out of the Comments tab**, and says how many unsent ones it keeps.
- **Desktop's browser:** you can click and type in the Extensions panel's link box, an empty tab no longer looks as if it's loading, and the loading line stays inside the address box.
- **Closing a workspace in Desktop lets its Cellix end.** One still writing to its window as it closed could stay running.
- **A narrow window with a list open over the file** shows the pane's icons at its left again, draws the whole line under its tabs, and its hide button hides the list, not the pane under it.

## [0.39.1] - 2026-12-22

### Fixed
- **Cellix Desktop opens again on a Mac.** 0.39.0's Desktop crashed each time it was opened, before its window showed: on its first launch it asks the Mac's WebKit for browser profiles older versions kept for SSH machines, to remove them, and it asked before WebKit had started. The terminal Cellix wasn't affected. If you use Desktop 0.39.0, update with `brew upgrade --cask cellix-desktop`, or download Desktop from the release page.

## [0.39.0] - 2026-12-22

Before you update:
- **Chromium needs a fresh sign-in.** Desktop's browser is now Chromium. Sign-ins from the old WebKit browser stay there; sign in once in the new one.
- **Remote browser profiles are removed from this Mac.** An SSH workspace's browser data, snapshots and downloads live on that machine.
- **Extensions are off in remote workspaces.** Chromium has no way to run them there without keeping their data on this Mac; the Extensions button says so. They work in local workspaces.
- **The state route is opt-in.** Cellix 0.39 draws as 0.38 does. `CELLIX_STATE=on` tries the new route, where a window draws from the workspace's data; it is planned to become the default in 0.40.
- **Known limitations: Cellix can still end what you left running in some cases (to-do #137, planned for 0.40).** Cellix no longer ends what an earlier Cellix left running except when you close its tab. These cases, already there in 0.38.3, remain: Stop can end a session whose notes it can't read; Move can misjudge a dropped connection; and a lost agent connection can end its helpers.
- **Known limitations of device emulation on the terminal browser (#117).** Colour scheme and other media settings hold only inside one action, because Electron drops them after each DevTools session; the tab's marker says "dark in actions". Background tabs aren't supported there, so a sweep across sizes opens a visible tab.
- **A known cost: more image data per edit.** On a terminal that shows pictures, typing and selecting send about 60% more image data per edit than 0.38.3, because the new default code font (JetBrainsMono Nerd Font, 14 pt) has taller rows. Scrolling and everything else measured the same.
- **Dialogs that would lose work wait 300 ms.** After one appears, its button is dimmed; press again once it lights. Esc and Cancel act at once. An older Cellix window answers these dialogs only by their buttons and Esc. Known limitation (to-do #138): a few timing cases aren't covered yet, such as a hidden terminal and a click in the same moment as a resize.
- **Known problem: a late key on a very busy machine.** In our tests under heavy load, a key pressed right after changing the font or interface size, or while the palette was open, was sometimes answered late or not at all. Press it again if that happens. We are still looking for the cause.

### Added
- **Ports.** A Ports tab lists the ports an SSH workspace forwards to this Mac, with **Open** and **Stop** on each. Open is dimmed, with its reason ("nothing listens on 8080 yet"), until something listens on the port, and a number is never cut short, however narrow the pane. Stop frees the port for reuse.
- **Open files on your computer from a workspace on another machine.** Right-click a file or folder in the Explorer for **Reveal in Finder**, **Open with Default App**, **Open in Browser** and **Download…**: Cellix copies it down, with a progress banner and **Cancel**, and opens or shows it here (a copy over 2 GiB says so and stops). A copy that opens is read-only and says it is a copy, so edits to it aren't mistaken for edits on the server; on a Mac it carries the "downloaded from the internet" mark, and scripts, installers and link files (`.webloc`, `.fileloc`, `.command` and the like) are shown rather than run. A folder comes with its shape; links, sockets and names this computer can't keep are left out, with how many.
- **Drop files onto a remote workspace to upload them.** Files from this computer go up one at a time to the folder the Explorer is on, with progress and **Cancel**, up to 512 MiB each. They never replace a file, nothing shows under the real name until the upload is whole, and a folder reached through a link is refused.
- **Every notification says what it wants.** A pill names it: amber **APPROVE** (leave to run something, or a plan), amber **ANSWER** (a question), red **FAILED**, green **DONE**, in Notifications, Desktop's inbox and each agent's tab. Everything that needs you is amber now, and red means a failure only.
- **Every agent's helpers are listed and open.** A helper has its row from the moment it starts, a press opens it, and its permission question can be answered in place, in Desktop's Agents layout too.
- **Restart a workspace server yourself.** `cellix server ls` lists the servers on the machine (folder, version, windows, agents, memory, uptime); `cellix server restart [FOLDER | --all]` and `cellix server stop` steps one down, keeping its sessions and unsaved edits, and starts the installed Cellix; **Server: Restart Workspace Server** in the palette does it for the window's folder. One that has hung is ended only when you confirm (or pass `--force`), and the windows follow the new server.
- **Chromium in Desktop's browser (macOS).** A full Chromium in each tab, with Chrome extensions (from the Chrome Web Store or unpacked) in local workspaces. Agents use it as before with your approval and now also emulate a device and capture the full page or one element; you see the agent's cursor and can interrupt its input at once; a development site you approve is remembered for that project and machine. Desktop must be the signed package to show pages.
- **Ctrl+click and Cmd+click in Desktop's shell panel** open the file a path names (at `path:line`) or the page an address names, and the pointer shows the hand wherever Cellix asks for it.
- **Notifications reach the window you were last in,** and the inbox is shared by every window.
- **Settings are grouped by who owns them** (this window, this workspace, this machine), each client chooses its own code font, and shortcuts stay with the client.
- `cellix todo show N [--json]` prints a to-do whole: state, owner, priority, sub-tasks and description.
- A terminal says "Starting the workspace server…" instead of a blank screen while a server starts, and waits up to a minute for one that is slow, as on a busy machine or after an update.
- A workspace server ends by itself when its folder is deleted or moved.
- `cellix agent` and the hooks work from a linked git worktree.
- **Windows see each other (#108).** A quiet note in the status bar says when the workspace is open in other windows ("Also open in Desktop on studio"), so an edit arriving from another window isn't a surprise; where there is less room it shortens a phrase at a time rather than being cut mid-word.
- **Restart Workspace Server in Desktop (#116).** It is on a workspace row's menu and in Connection details; it runs the restart over the machine's own connection, local or SSH, and the window rejoins the new server. A server that doesn't answer is ended only after you confirm, in a dialog that says its unsaved edits will be lost; a restart that fails gives the reason and the exact command, with **Copy Command**.
- **Ctrl+1 to Ctrl+8 show the first eight tabs, Ctrl+9 the last (#139).** In the side pane when it has the focus, else in the file's tabs; where a terminal reports Ctrl+digits (kitty's keyboard protocol), and in Desktop. Terminals that send Ctrl+3 and Ctrl+4 as Escape and split keep doing so.
- **Clicks after a resize land where you pressed.** Over a slow SSH link or a busy machine, a terminal's late answer about its cell size is now used, not dropped for a guess, so a click lands on the line you pressed.
- **Agents can emulate a device in the browser (#117).** Viewport, colour scheme, phone and touch; they can capture a page and sweep it across sizes. A marker on the tab shows it, with Clear to undo. Emulation of size, touch, pixel ratio, CPU and network holds between actions.
- **Desktop offers its own Cellix to an older server (#109).** When a workspace's server is an older Cellix than Desktop's own, its bar offers Desktop's Cellix; one press restarts the server into it, keeping your sessions, and an older Cellix window reconnecting no longer brings the old server back.

### Changed
- Needs-you signs are amber everywhere (the bell, filters, chips, workspace tiles, tab dots), and Compass's failures use the failure red.
- A terminal's Find draws its match clear of the Find bar, zoomed or in a short terminal too.
- Reading a to-do with `cellix todo describe N` no longer clears its description; `describe N ""` does.
- The terminal's keys typed just after resizing a window on a Mac are read at once, not at the next key.
- **What changed is blue.** Modified files and changes read in a blue (a deepened VS Code blue in light, a lighter one in dark) apart from the amber of what needs you, in the Explorer, Changes, the worktree count and the gutter; it reads at 4.5 to 1 on a picked row in both themes. What used the modified colour for a warning keeps the yellow.

### Fixed
- A file sent to Cellix with kitty's file transfer arrives whole on a busy machine. A packet whose first byte was read on its own was taken as keys, and the transfer was refused ("sent 8322 of 12418 bytes").
- A workspace server that stops ends the git it was running to read a file's history, and a Cellix whose terminal hangs up ends its own; on a slow machine one could run on for half a minute. A file's history now gives up after 20 seconds.
- Restarting a workspace server on a very busy machine no longer leaves the window on the old server: the restart waits for the new one to be ready.
- The status bar's items at the right end line up with its words, 40 px apart, each lit chip the same height; a stopped server's bar keeps no room for what it doesn't show.
- Settings' font pickers open from the control that opens them.
- A close of a file in one window no longer takes a split with it in another window, and Don't Save in a Quit question throws away only the edits it asked about.
- A stopped forward leaves the list once SSH has cancelled it, and gives its port back; about 15 open-and-stop cycles no longer made the next fail.
- Desktop follows a workspace server that restarts, instead of saying the session ended, and offers **Start again** in the same SSH folder when the original server has stopped.
- An SSH workspace keeps its identity and retries an interrupted stream after an outage.
- A shell nobody used is ended by itself only once its folder is gone and it shows no sign of work; any other is left running, listed by `cellix server ls` under the folder that went and ended by `cellix server stop FOLDER`.
- A hung server is found from its socket and replaced only once confirmed, and only a Cellix process of yours is ever signalled.
- Test servers that outlived their tests and left the machine slow are ended.

## [0.38.3] - 2026-12-16

### Fixed
- **The terminal's browser no longer fails silently.** When it can't start, its tab stays with the reason and a way forward: **Install** when terminal-browser is missing or too old, **Retry**, or **Open in Desktop** to show the page in Cellix Desktop's browser. A broken terminal-browser launcher shows macOS's own message instead of an internal error, and a fresh launch opens the page you asked for.

## [0.38.2] - 2026-12-16

### Added
- **A full browser in Cellix Desktop.** Tabs, back and forward, a loading bar and the connection's security state, find in page, zoom, downloads, pop-up windows and clear error pages, in light and dark. **Cmd+Shift+B** shows or hides it, and its tabs stay open while it's hidden. Sign-ins persist across restarts in a browser profile of Cellix's own for each machine. On an SSH machine, `localhost` is that machine's.
- **Agents use the browser, with your approval.** `cellix browser` lets an agent open pages and tabs, read a page as text or by its structure, find elements, click, type, fill forms, scroll, take a screenshot and read the console and network requests, in Desktop and in the terminal's browser. The first time an agent acts on a site, you approve it once, always or not at all, and you can revoke it later. While an agent drives a page, **Take over** hands it back to you.
- **Previews:** `cellix browser preview <url> -- <command>` starts the project's dev server and opens it in a tab; a port already in use is named.

## [0.38.1] - 2026-12-16

### Added
- **Restart after an update.** When Desktop or the Cellix it runs has been updated, a popup offers **Restart now** or **Later**. Restarting keeps your workspaces and agents running, as Keep Running does, and the new Desktop joins them again.
- **The browser in Desktop works for SSH workspaces:** `localhost` in the pane is the remote machine's, reached through the machine's existing connection, with nothing to install there.

### Fixed
- **Pictures paste into SSH workspaces in Desktop again:** Cmd+V with a screenshot, a picture copied from an app or a picture file copied in Finder no longer does nothing.
- **Desktop finds your agents** when your shell's startup stops at a prompt or takes its time, and in fnm and other version managers' folders; Desktop stays responsive while it looks.
- **Big files open without freezing.** A large file loads in the background and you can work while it arrives; only the visible part of a big source file is coloured, and the command palette answers in under 80 ms with a 30 MB log open (it took up to 360 ms).
- Cmd+1 to Cmd+9 (and Ctrl+Shift+number) pick the open workspaces in the order the sidebar shows them.
- **Mac text keys:** Cmd+Left/Right go to the start and end of the line, Cmd+Up/Down to the start and end of the file, Option+arrows move by word, Shift selects as they go, and Cmd+Backspace deletes to the start of the line, in the editor, every field and an agent's input.
- The terminal's browser button opens the browser when your terminal sets `PIXEL_EMBED` or `PIXEL_TTY`, instead of a tab that closes at once; if the browser can't start, its reason stays on screen with Retry, and an install can be cancelled.
- A workspace opened through an alias or linked folder reconnects after sleep, a dropped connection or Keep Running, instead of saying its original session ended.
- Scrolling with several busy sessions in hidden tabs is as quick as in 0.37.1 again, and typing over a remote connection sends a third of the data it did.
- Spacing under Keep Running in the quit dialog.

## [0.38.0] - 2026-12-15

### Added
- **Cellix runs as a server, and every window attaches to it.** Each folder has one workspace server; the terminal and Desktop are its windows. Two terminal windows on one folder share unsaved edits, agents and questions, each with its own size, layout, menus and theme. A Save or Quit question shows in every window and the first answer closes it everywhere. A window that closes or crashes leaves the workspace, its unsaved edits and its agents running, and the next window picks them up; a server that crashes restarts once by itself, and an upgraded one asks to Restart Workspace and keeps your unsaved edits. This is the default on macOS and Linux; `cellix --wait` or `CELLIX_SERVER=local` keeps the workspace in its window as before. From a terminal: `cellix serve` (`workspace-broker` still works) and `cellix attach --stdio`.
- **Cellix Desktop draws your workspaces itself,** on this Mac and over SSH, from the server's frames instead of a terminal's: sharp at any display scale, with buttons, tabs, menus, dialogs and tooltips drawn natively, soft shadows, hover and press shown at once, and menus that fade in (not with Motion off). A machine with an older Cellix keeps the terminal view; unticking **Draw Cellix directly** in Desktop's Settings brings the terminal view back for workspaces you open next.
- **A browser pane in Desktop (macOS):** a web page in a tab beside your file, with back, forward, reload and an address field. Comment on an element of the page as you would on a line of code and send it to an agent, attach a screenshot as evidence, and when an agent drives the page it says so, with **Take over**. The terminal keeps `terminal-browser`.
- **An agent's conversation beside the file in Desktop:** an ACP agent's messages, tool calls and their results, Allow/Deny cards and the input with context chips, in a tab of the side pane. An edit it made shows inline with **Keep** and **Discard**, which act on what Cellix wrote for it. The conversation lives in the workspace, so it is still there when a window closes and opens again.

### Changed
- **Faster.** A warm start draws its first frame in about 210 ms, against 480 ms in 0.37.1. With an agent writing into an open paper, Cellix uses about 16% less CPU and sends a quarter of the screen updates; typing and scrolling respond as fast or faster than in 0.37.1, and sessions printing in hidden tabs no longer wake every view.

### Fixed
- The zoom control stays on the bar beside a long message, and a port conflict notice keeps the port's number while a language server starts.
- The first words typed after reopening go to the agent in front, not into the editor.
- Spacing in Settings (shortcut keys, filters), the project objective, Compass and conflict choices, the toolbar's alert and Git's Incoming row.

## [0.37.1] - 2026-12-14

### Fixed
- Cellix Desktop: a Vitrine workspace left with Keep Running reopens at the next launch through the guest's console, joined to what kept running, instead of stopping with an SSH error on a guest without an SSH server.
- Cellix Desktop: a local workspace left with Keep Running that had nothing running opens its folder again at the next launch, instead of asking you to Reopen folder.

## [0.37.0] - 2026-12-14

### Added
- **One Give action hands out work.** On a to-do's row, in its dialog, on Manage harness's To assign and on a Compass recommendation, one press gives the work to your default agent (or to whoever the harness would pick); ▾ picks an open tab, a new agent or a harness role. The agent gets the to-do as its prompt and becomes its owner. To-dos have an Owner, set in their dialog or with `cellix todo owner`.
- **Manage harness opens on Now:** who leads and what its tab is doing, what's being done and for how long, what's next, and one button for the next press (Start the lead, Retry with why, Give #n to whoever takes it). Team and how it's going follow; the harness's settings are folded until you open them.
- **Plans fan out.** An approved plan whose steps say which depend on which goes to the harness's roles at once: steps that wait on nothing start together on free roles, and the rest follow as what they wait on finishes. Choose how a piece of work runs, on the plan's bar or when giving it out: as subagents reporting to the lead (the default) or as a team whose roles message each other.
- **Approve on…** sends an approved plan to one of your machines over SSH, where the agent carries it out in that machine's copy of the project. Its tab here is named with the machine and reconnects after a drop; Review Changes from the machine reads what it changed. From a terminal: `cellix plan send <machine>`.
- **Moving an agent keeps its conversation.** Claude Code resumes after Stop and Quit, a restart or a switch between a terminal and Desktop even without Cellix's plugin, Gemini CLI resumes too, and Move to Machine / Move to This Machine take an agent and its transcript between machines. When a conversation can't come back, the stopped card says why.
- **Each agent in its own worktree:** tick the box under START in the Agents tab and every agent you start works on a branch of its own (`agent/codex`). Review lists its work under its name, Merge into your branch takes one press once each file is read, a conflict is named before anything changes, and Discard removes it all.
- **Agents that collide are named before they fail:** when one agent's server holds a port another's command wants, or two write the same database file, Cellix says so with both names on the bar, in Notifications and on both agents' rows.
- **Any agent that speaks ACP.** Add an agent from the Agent Client Protocol registry by its command line (Add Agent, Works like: ACP agent) and it runs in a side-pane tab Cellix draws: your messages, its streamed reply, its tool calls and its plan, with Allow/Deny cards for its edits and commands. Its files go through Cellix, so Review lists each turn under its name.
- Project setup's choices and New Workspace say what each choice does; New Workspace shows the whole path a folder will be made at, and git and harness are two ticks.
- When no agent is found, Start says what Cellix looked for and where, and a click copies it for a report.

### Fixed
- **Cellix Desktop finds your agents.** Opened from the Dock, and in a new workspace over SSH, it asks your login shell for its PATH once, so Claude Code, Codex and others installed through nvm, fnm, asdf, pnpm or your shell's startup files are found. After upgrading, quit Desktop once so its background processes start with the new PATH.
- **Pictures paste into SSH workspaces in Desktop:** a copied screenshot, a picture copied from an app, or a picture file copied in Finder (up to 20 MB) is kept in the project's `.cellix/pasted` there and pasted as its path. Other copied files stay on your computer, and the banner says which. Paste from Clipboard on a comment works there too.
- **Ctrl+J is a new line in an agent's chat again**, including an agent you started by typing its name in a Terminal tab, where it closed the pane; a key imported from VS Code can no longer take Ctrl+J from a running agent.
- **Desktop:** a workspace whose folder is reached through a link on its machine is one workspace under the name you opened it by, not two, and stopping it leaves no dead row. While a machine connects or reconnects, its workspaces say Connecting… or Reconnecting… instead of looking frozen, and a failed connection says why, with Retry. Typing in Add workspace's folder field works when it's opened from a machine's page.
- A message on the bottom bar that runs out of room beside Compass's count is cut after a whole word with an ellipsis.

## [0.36.0] - 2026-12-14

### Added
- **Review moves faster.** Review lists TO REVIEW first: each agent turn since the last commit that changed files and hasn't been opened, oldest first. A hunk says Keep or Discard, and a discard can be undone. When several agents changed things, files are grouped by agent with shared files first. Agents attach proof with `cellix evidence <file>`, listed under EVIDENCE beside their turn. Source Control's Review button starts a reviewer on what a commit or push would take.
- Undo Turn takes back only what that turn wrote, keeping later changes; the old whole-folder rewind is Undo From Here.
- A comment card has one Send to the agent, with Reply and Resolve; the rest is under ⋯.
- **Compass answers so you don't ask twice.** Ask Compass on a project's Brief ("where are we on sync?", "why did we drop SSH?") gets an answer from the project's files with its sources; agents use `cellix compass ask` when asked for status in chat. A project's summary can keep itself current (Settings › Integrations › Compass summaries, off by default). Plans you approve and your answers to an agent's questions become decisions waiting for your yes, linked to the files they changed; `cellix compass why <file>` lists them.
- **Compass research scoreboard.** The Research view sets your best run against the target, the best published result and production, flags when a newer paper moves the bar, and says whether the results carry a paper (seeds, an interval, a second dataset, an ablation). Scout the literature starts an agent that adds paper rows and suggestions; a suggestion becomes a planned run with one press, and the ideas ledger says what came of each. Runs training over SSH or on SageMaker are copied in while they train.
- **Harness work starts from a prompt.** Tell the lead what to do in its tab, or assign a to-do; to-dos are optional. Manage harness's State comes from the sessions (Not started, Starting the lead, Lead failed to start with Retry, Working on #n), work can wait on another to-do, and the page uses plain words.
- **Attention.** An agent that asks says what in a line at the top of its pane ("Claude Code is asking to run cargo publish"), and its tab's tip says Running, Needs you, Done or Failed. Every count of what needs you agrees: the bar, the bell, Notifications, Compass and the Agents list. A question goes to the exact tab that asked, Cellix's own asks take Allow or Deny, and the bell counts Compass's open decisions too.
- The Agents list shows each agent's context and tokens under USAGE, and Cellix warns before a context compacts. Blame and the Timeline name the agent that made a change.
- The welcome page has a GET STARTED walkthrough beside START, with a Start row for each agent found on the machine and done steps ticked. Preferences: Import VS Code Settings and Keybindings brings your keys and settings across.
- Drag a file from the Explorer onto an agent's tab to give it as context; messages sent while an agent works show as queued chips.
- Review, Settings, Project setup and Compass fit a narrow window, with the sidebar behind its button.
- Cellix Desktop's Notifications has Clear finished, as the terminal's has.

### Fixed
- Assign in Manage harness gives out the to-do beside it, in order, and says what came of the press under the rows; the note to the lead waits up to ten minutes while you type in its tab.
- Cellix Desktop no longer asks you to choose an app before its first notification.
- In Cellix Desktop, Cellix's rows fill the pane down to its foot, and its status line stands level with New machine.
- A lead's failed start keeps its own words and the Cellix version after the plain-words cause, so a report from another machine carries it.
- Icons on the status bar name themselves on hover, and the layouts button has an icon of its own.

## [0.35.1] - 2026-12-13

### Fixed
- The browser opens again in a Cellix window after another window on the same folder closes. The window that's left takes back the socket `terminal-browser` reaches it on within a second.
- Cellix Desktop's notices above a workspace, such as Copy requested text to this computer, a warning, Find in terminal and the remote login line, stand in one frame with space from the top bar, from each other and from the workspace.

## [0.35.0] - 2026-12-13

### Added
- A Vitrine machine signs in once on its console, and every workspace and terminal on it runs as its own channel of that console, so a second workspace no longer fails with "console is already open". Closing one keeps the others, and `exit` in a guest terminal closes that terminal. The guest needs Python 3.
- Agents and the sessions holding them run apart from the terminal or app that started Cellix: a launchd job of their own on macOS, and a systemd user scope on Linux when lingering is on, so quitting Ghostty or Cellix Desktop shouldn't take them down. On macOS an agent working under Documents, Desktop or Downloads may ask for privacy access as `cellix`.
- Quitting Cellix Desktop asks Stop and Quit or Keep Running from every quit: the window's close button, Cmd+Q, the app menu and the Dock. After Keep Running, the next launch reopens the workspaces attached to their running sessions. Logging out or shutting down never waits on a silent session.
- Quitting Cellix in a terminal while Cellix Desktop shows the same workspace offers Close Here Only first, which leaves the agents running in Desktop, or Stop Everywhere.
- A Codex tab whose session was lost offers Resume on its own conversation, found from Codex's saved sessions.
- Your replies in a comment thread have Validate and Polish, told the comment and the replies before them. On a remote doc a posted reply keeps Validate; Polish is for a draft.
- Comment actions can be undone: dismissing a suggestion, Resolve, Reopen, Delete, Edit, Use This and Keep Mine. A notice offers Undo, and Ctrl+Z undoes the last comment action until you go back to the document.
- Vitrine console logins and SSH accounts are saved separately in Keychain, and the signed-in console can browse, complete and create a workspace folder.

### Fixed
- Team starts the harness lead first and opens the other roles only once it has. If the lead doesn't start, the reason and the next step show under the button rather than at the top of the page, and the same button retries. A lead you open from the Project lead role counts as the lead, so reviews reach the reviewer through To assign.
- An agent's ask to start another stays in Needs you until you answer, past its 90 second wait, and a late Allow or Deny reaches the agent.
- Dragging a divider in Cellix Desktop keeps up with the pointer: Desktop takes in a whole frame of Cellix's output each frame instead of 32 small reads.
- Cellix Desktop leaves space between its top bar and the workspace, and the bar is taller so a selected button and its badge clear the bar's lines.
- Cellix Desktop finds Codex, Claude Code and custom runners when macOS starts it from Finder without a shell.
- In the agent layouts the + and maximize buttons stand at the header's right end, drawn as elsewhere. Narrow windows stack the panes, give the Agents list less room, keep each tab clear of the +, and inset the agent's text from the border. The status bar never cuts "An agent needs you".

## [0.34.6] - 2026-12-12

### Added
- New machine saves a connection without creating a workspace. On machines that accept remote commands, Desktop checks for a matching Cellix version, installs or updates it when needed, and lists running workspaces automatically.
- Vitrine can browse, complete and create folders in the signed-in guest console without SSH. Local, SSH and Linux connector pickers also support Tab completion and creating a folder with optional Git initialization.

### Fixed
- Desktop keeps Vitrine setup messages and actions on separate rows. If the matching Linux package is unavailable, the message identifies the requested version and the installer command stays hidden.
- The launcher icon has a square outline and a continuous rim along the top and bottom.
- Closing an agent keeps its pane available in the selected layout. Files, Changes and Layouts sit together, with the Layouts icon centered on hover.
- If an attached local session ends, use Reopen folder to join the current session or start a new one in the same tab. Retry still checks the original session.
- Global Compass keeps the machine selector visible when reopened and during reconnects. Its controls and the connection banner are vertically aligned.
- Vitrine uses your machine display name and opens Cellix automatically when the console shell signals a fresh prompt. For an existing prompt or a shell without integration, choose Start Cellix after signing in.
- Command+Backspace sends Ctrl+U to the editor and terminal programs on macOS. At the end of a command this clears the pending line in Bash and zsh.

## [0.34.5] - 2026-12-12

### Changed
- Global Compass shows tracked projects, timelines and Manage actions per connected machine.
- Close Notifications and other Desktop views with Escape or a second click. The inbox groups agent updates in cards.
- Open workspace starts Cellix after the Linux update. On Vitrine guests with only a console, sign in and choose Start Cellix at an empty prompt.
- Open a terminal directly from a machine without creating a workspace.
- Remove a saved workspace from the sidebar or workspace list. The folder and its files stay on the machine.
- The window title centers when space allows. Toolbar icons in the editor match Desktop's size and spacing on wide screens.
- Agent history and input panels adapt to light and dark themes even when a session replays its original background colors.

## [0.34.4] - 2026-12-12

### Changed
- Vitrine terminals prefer the console. Use Open workspace for remote commands or Open console to sign in. SSH accounts can save a password in the system keychain.
- Select a machine to browse its workspaces. Close confirmation and connection details open over the current workspace.
- Cellix and Desktop share typography, icon sizes and colors. Agent panes refresh when switching themes.
- Exiting a docked shell returns focus to the editor. Copy and paste are available from the keyboard and right-click menu.
- Option+Left and Option+Right move by word in local shells. Option+Backspace deletes the previous word.
- Embedded Cellix leaves Settings, notifications and workspace closing to Desktop. Use the gear beside a machine for Cellix preferences. The window gear opens Desktop settings. Close a single workspace, one machine’s workspaces or the entire window with confirmation.

## [0.34.3] - 2026-12-12

### Changed
- Agents keeps its four panes down to 80 columns and 12 rows. Code and agents keeps both groups when the side pane fits them. Empty panes offer Start session.
- Desktop uses one window bar with workspace actions on the right. macOS keeps its native traffic lights. Windows and Linux include minimize, maximize, restore and close controls. Drag empty space to move the window or double-click to maximize and restore.

## [0.34.2] - 2026-12-12

### Changed
- Desktop on macOS and Linux renders the graphical Cellix interface with proportional labels, icons and pixel-accurate mouse input. Shells and Windows ConPTY keep the cell renderer.
- The sidebar lists workspaces by machine. Add folders directly under a machine. The switcher and notification center span all machines.
- Agents and layout controls now show grouped tabs, focus borders, workspace badges and session status. Search and form fields center their text.
- A new Cellix icon appears in the Desktop launcher and window, Finder, the macOS Dock and the Windows executable. The Linux archive includes a PNG for desktop launchers.
- On macOS, upgrade with `brew upgrade --cask quill-27f/tap/cellix-desktop` or download the new application bundle. Earlier standalone Mac updaters do not recognize the new signed icon resource.

## [0.34.1] - 2026-12-12

### Changed
- Desktop opens on a new launcher with session restore, local and remote profiles, bookmarks and a keyboard quick switcher.
- The workspace sidebar groups projects by environment. Switch Spaces, check connection health and open agent notifications from the toolbar.
- Split two workspaces, resize the divider or use Focus to give one workspace the whole window. The workspace terminal docks below the editor.
- Global Compass shows connected projects and pending requests across open workspaces.

## [0.34.0] - 2026-12-12

### Added
- **[Cellix Desktop preview](https://github.com/quill-27f/cellix/blob/v0.34.0/desktop/README.md)** for macOS, Linux and Windows. Keep the included CLI with the app. SSH, Vitrine and custom Linux connectors install the matching CLI on supported Linux hosts. Desktop manages workspaces, theme and agent notifications across open local and remote sessions. Select an alert to return to its workspace.
- Install on macOS with `brew install --cask quill-27f/tap/cellix-desktop`. Manage automatic updates in Desktop Settings.
- Open a shell alongside Cellix, search scrollback and copy or paste text locally or over SSH. Desktop asks before accepting clipboard writes from terminal applications.
- Save and restore layouts, switch between built-in arrangements and move panes by dragging or using the keyboard.
- Interface size now goes up to 200%.

### Fixed
- Settings adapt to narrow panes at large sizes. Editor and terminal text use consistent sizing and small interface icons scale with them.
- Changing an agent type in harness management updates the Agents pane and future launches. Existing processes keep running.

### Preview limits
- Desktop uses the cell renderer. Reconnecting to an existing session requires a persistent broker. Windows local sessions do not survive closing the process. macOS bundles are ad hoc signed.

## [0.33.4] - 2026-12-11

### Fixed
- **"Needs you" only when an agent is waiting on you.** A workspace said needs you while its agent was idle with background tasks: a command that only held a test program's words, such as a paper build ending in `grep`, was taken for a failed test run, and a failed run counted as needing you. Now a test run is a command part that starts with a test program, and a failed run is news, listed under Finished with the finished turns (Clear finished lets it go), not a reason to mark the workspace or turn the bell red.
- **Notifications say what happened.** A failed run reads "cargo test failed" with its own part of the command, never the whole command line; the bar says the same.

## [0.33.3] - 2026-12-11

### Fixed
- **A file copied in Finder and pasted over SSH.** It pasted as its path on your own computer, which doesn't exist on the server. A Finder copy puts the file's path and icon on the clipboard, never the picture inside it, so in Ghostty Cellix still pastes the path but says in the bar that it's on your computer and to open the picture and copy it. In kitty, Cellix fetches the file over the connection into `.cellix/pasted` and pastes its path on the server. The file's icon is never taken for the picture.
- **Receive Files and Save to Local finish in kitty again.** With paste events on (kitty 0.44.1 and later), every reply of kitty's file transfer was read as a clipboard message, so both waited out their time and failed.

## [0.33.2] - 2026-12-11

### Fixed
- **A file an agent names in its output opens when you Ctrl+click it.** The hand showed over any word, but the click needed a file, and a path at the end of a sentence kept its full stop, so `docs/plan.md.` opened nothing. Now the hand shows only over a path whose file is there, a file the agent wrote a moment ago included. A path is looked up from the agent's own folder (a worktree, a subfolder, a shell after `cd`) and then the project's. A trailing full stop, curly quotes and a table's `│` end a path, and `file.md:2` opens at line 2.

## [0.33.1] - 2026-12-10

Zooming a file out from the keyboard, and choosing its size from the bar.

### Changed
- **Ctrl+- zooms the file out**, as Ctrl+= zooms in and as VS Code and browsers have it. Go Back moves to Ctrl+Alt+-; Go Forward stays Ctrl+Shift+-.
- **The bar's "Zoom 125%" is a button.** A click opens a menu: Reset to 100% first, then 50% to 200% with the size shown checked. Sizes past what the rows hold are greyed, with a note that taller rows in Settings give them room.

## [0.33.0] - 2026-12-10

Fixes and options from a week of a new user's real use: agents started in a Terminal tab are tracked, agents stopped at quit come back to resume, a harness's lead's work can be assigned, Settings moves to the bar at the foot, the Explorer selects several rows, and the side pane can stand on the left.

### Added
- **Choose several rows in the Explorer.** Ctrl+click (Cmd+click where the terminal sends it) adds or removes a row, Shift+click selects a range, Esc lets go. Right-click on the selection acts on all of it, as in VS Code: Delete asks once and deletes them all, Cut or Copy then Paste Files moves or copies every file, Copy Path gives a path a line.
- **Side pane on the left.** Settings → Appearance → Side pane: Left puts the agents' pane at the window's left, then the sidebar, then the file. Right stays the default.

### Changed
- **Settings is on the bar at the foot**, after the bell and before Quit, since it's for every workspace; it left the sidebar's row of views.
- **Stop and Quit keeps your agents to resume.** Stopping them at quit used to forget them, so each had to be resumed by hand; now the next Cellix in that folder offers Resume and Resume All for each agent's own conversation, as after a restart. The quit dialog says Keep Running lets them go on working while Cellix is closed, and either way they're here next time.

### Fixed
- **Agents started at a Terminal tab's prompt are tracked.** A `claude` typed in a Terminal tab (`claude -r` included) didn't load Cellix's Claude Code plugin unless it was installed for every session, so its tab showed no working, idle or needs-you mark and the Agents list didn't list it. A Terminal tab now gives Claude Code the plugin.
- **Assign gives out the work a harness's lead made.** The lead makes to-dos with `cellix todo add`, which names the agent as their owner, and Assign refused them as already owned. The owner a to-do had when it was pinned no longer blocks it; only one who took it since does, and the message names them.

## [0.32.0] - 2026-12-10

All of Cellix, larger or smaller: Interface size sets words, icons, code and rows together, as your terminal's zoom does, for Cellix alone.

### Added
- **Interface size.** Settings → Appearance, under Row height: 80%, 90%, 100%, 110%, 125% or 150% of your terminal's size. A click lays the whole window out again at once, the Explorer, tabs, bars, code, pages and Settings with it, and the window holds fewer columns and rows, or more, as a terminal's zoom does. It's kept for the machine (`interface_size` in `~/.config/cellix/settings.json`). **View: Larger Interface**, **Smaller Interface** and **Reset Interface Size** in the palette step through the same sizes, and searching Settings for "zoom" or "font" finds it. It works where Cellix lays out rows of its own, as in Ghostty and kitty; under tmux and on the cell tier the terminal draws every letter, so there it changes nothing and Cellix says to use the terminal's zoom.

## [0.31.0] - 2026-12-09

A harness opened from Manage harness gets going: its lead finds the next work and is told when work is given out. The Brief's summary is a status of where the project stands against its plan.

### Changed
- **The harness's lead starts with its role.** **Open N sessions** gives the lead its role as its first turn; it used to open with none, so it didn't know it led and a reviewer found an empty inbox. With nothing assigned, the lead reads the plans, progress, the Brief's recommendations and the open to-dos, and pins one to three to-dos to the harness for you to give out.
- **To assign says where work comes from.** With nothing pinned it says to open the lead, or that the lead pins work here, and it shows each to-do as the lead pins it, without reopening the page.
- **Assign tells the session.** Giving work out sends the lead's tab a line saying it has work in its harness inbox, so it starts at once instead of when it next looks.
- **The Brief's summary is a status.** Laid out as an agent answers "where are we against the plan, how ready is it?": a bottom line against the plan and its deadline, a section per deliverable, what blocks it and what's next, as points. The agent reads the project's plans, progress and review files and cites them beside Compass's facts, and may round a number it cites. A summary written before keeps showing until you press **Update summary**.

## [0.30.0] - 2026-12-08

Run a harness from Manage harness: open its roles with one press, give its work out without a terminal, and replace or remove it. The Agents tab opens at once.

### Added
- **Team, on Manage harness.** The harness's roles, the lead first, and your other roles, each with a checkbox and the agent it opens in (Claude Code or Codex, kept for next time). **Open N sessions** opens every ticked role that isn't running: the lead as the harness's lead, the others in tabs of the side pane with their role's words. A role open already says it's running and isn't opened twice.
- **To assign, on Manage harness.** The to-dos pinned to the approved harness that nobody has. **Assign…** asks in the page's foot which open session takes each (the lead, or for a stage like review the tab Team opened for that role), and its button gives it out, as `cellix harness native schedule` does after you type confirm. The agent takes it from its harness inbox the next time it looks: Cellix sends it no message.
- **Replace or remove a harness.** **Replace…** takes the harness off and opens setup's first screen, to have an agent read the project again or answer the questions; **Remove…** takes it off and leaves the project without one. Both ask first, with a reason. `.cellix/harness.json`, the agent's draft and the roles you haven't changed are deleted; the approval record is kept aside in Cellix's settings with your reason.

### Changed
- **The Brief's Schedule work opens Manage harness.** It makes the recommendations to-dos pinned to the approved harness and opens Manage harness on them, to give out under To assign, instead of a terminal tab asking you to type confirm once a to-do.

### Fixed
- **The Agents tab opens at once.** Opening it listed every worktree on the spot, with a `git status` each; a repository with a hundred worktrees held it for seconds. The list now comes in the background, the last one shown until it does.

## [0.29.0] - 2026-12-07

Manage harness is a page, a project's harness is kept in `.cellix`, and the sidebar's button works over Compass and Settings.

### Added
- **Manage harness, a page.** Manage harness, from the approved harness's Review, the Agents tab, a project's Brief or Harness: Manage project, opens a view of the Project setup page in place of a terminal prompt. It says whether work runs or is paused and why, who leads and who the harness falls back to, each agent it can use with whether it's available and who said so, and how the approved revision is going: reviews, accepted to-dos, cost and what the evaluation suggests. **Pause…**, **Resume…**, **Move to …** and an agent's switch each ask in the page's foot first, with a box for why, which is required; nothing changes until you press the foot's button. Moving the lead records who leads; you start that agent from Agents. `cellix harness manage` stays for terminals, SSH and scripts.

### Changed
- **A project's harness lives in `.cellix/harness.json`**, beside its draft and the roles it writes, instead of `cellix-harness.json` at the project's root. A project with the old file keeps working: it's read where it is, and the next save moves it into `.cellix`.

### Fixed
- **The sidebar's button over Compass, Settings and Project setup.** With a project's Compass page (or Settings, or the setup page) in front, the button at the start of the tabs that shows or hides the sidebar wasn't drawn and didn't respond, though its tooltip still showed. It's drawn and works there as on a file's tabs.

## [0.28.1] - 2026-12-06

The Edit Agent dialog shows what a runner works like as a list of the agents, and a to-do can be deleted from its own dialog.

### Changed
- **What your agent works like, as a list.** In Settings › Integrations, Add Agent and Edit list the agents a runner can work like as choices, in two columns where there's room: each with its mark, its name and its program, the picked one outlined. A line under them says what the choice gives (that agent's marks, hooks and how a session resumes), the command says when it's on the PATH, and the foot reads Cancel then Save, as the To-do dialog's does.

### Added
- **Delete in a to-do's dialog.** A to-do you open has Delete at the left of its foot. It asks once, in place ("Delete #12 and its 3 sub-tasks for you and every agent?"), and removes it as the list's Remove does; Keep it or Esc leaves it. Tab now reaches the foot's buttons too.

### Fixed
- **A shell tab lets go of an agent that's gone.** After an agent typed at a terminal's prompt exited, the tab could keep its conversation linked while already reading "Terminal": the agent's process could still lead the terminal for a moment and be taken for it again. A shell with nothing running in front now holds no agent.

## [0.28.0] - 2026-12-06

Roles live in the Agents tab, a harness is set up on a page of its own (or proposed by an agent that reads the project), open files zoom, and the Compass Brief says where a project stands with an agent's summary.

### Added
- **Roles in the Agents tab.** ROLES lists every role with where it lives (this project, yours, built in); a press starts it. **New Role…** writes a role for this project or all your projects and opens it; a right click edits it, copies it to the other place or deletes it, and a built-in one is copied before it's edited. HARNESS, above them, sets up the project's harness or, once one is approved, names its workflow and opens **Manage harness**.
- **An approved harness writes its roles.** Approving writes `.cellix/roles/<role>.md` for the lead and each part of the workflow, with the agent it prefers, its stages and how it takes work. A role file you already have, or edited, is never overwritten.
- **Project setup, a page of its own.** Set up and Adopt open a page instead of a terminal. An existing project chooses **Scan with an agent** or **Answer the questions**; a new one goes through its outcome and team to a Review that shows the harness in plain words and changes any part in place. Save a draft, or approve it and start the lead from the same page. A saved draft reopens on its Review; an approved harness opens read-only.
- **An agent proposes a harness.** The built-in **Harness Architect** role reads the project (instructions, docs, plans, tests, CI, history, to-dos) and offers a proposal with its reasons, which opens on the setup page with each reason under its choice and guesses marked.
- **Setup in a terminal takes changes too.** `cellix harness setup` shows the proposal in words and changes the objective, criteria, kinds of work, lead, workflow or a role's agent by number before `yes` saves it; `--from FILE` opens a proposal written elsewhere, and `cellix harness offer FILE` opens it in the running Cellix.
- **Zoom for open files.** Ctrl+= and Ctrl+0, **View: Zoom In / Zoom Out / Reset Zoom** and Ctrl with the wheel zoom a Markdown or LaTeX page (words, formulas, tables, code boxes) or code (larger letters, with clicks, selections and Find on them), per tab, kept across restarts and shown in the status bar.
- **The Brief says where a project stands.** It opens with a line built from the evidence (the objective, runs and the comparison that holds, releases, decisions) instead of the last commit; findings are grouped (what shipped, decisions and trade-offs, not pursued, validation, experiments) with their sources behind a button, and no kind is said twice.
- **An agent's summary on the Brief.** A catch-up writes a 150–300-word summary as its last step; **Write summary** or **Update summary** asks your default agent. Compass keeps it only when every paragraph cites real facts and every number appears in them. `cellix compass brief prompt` gives an agent the facts and the instructions for a science or product project.

### Changed
- **Setting up a harness moved from Compass to the Agents tab.** Compass's sidebar no longer offers Adopt harness; the Brief says when a project has no harness, with **Set up** beside it.

### Fixed
- **A finished catch-up closes its tab.** The catch-up agent's tab stayed open after it finished, and closing it said it hadn't. It now finishes when its turn ends, even if its start of work went unheard, and its tab closes once it's had its turn on the summary.
- **Claude Code inside Cellix opens no second Cellix.** Run in Cellix's side pane, Claude Code tried to open a Cellix pane of its own, which stayed on "Cellix". It now knows it's inside one; `/cellix <file>` opens the file in the Cellix around it.
- **To-do and journal locks wait their turn.** A lock taken in one try could fail when a forked process still held it; locks now wait briefly and are released explicitly.

## [0.27.1] - 2026-12-06

Markdown and LaTeX pages can number their lines.

### Added
- **Line numbers on pages.** **View: Toggle Line Numbers on Pages** numbers a typeset Markdown or LaTeX page's source lines beside it, as code's are, so you or an agent can point at "line 42" of a paper. Each row that shows something carries the line it starts on, in the page's own font, the caret's line brighter; rows the page keeps empty carry none. The choice is kept for every page, and the same command turns it off.

## [0.27.0] - 2026-12-06

Each project gets a harness of its own: a short survey proposes how its agents should work and what counts as done, Compass opens on a Brief that says where the project stands and what to do next, and the work it recommends goes to your Claude Code and Codex sessions, or to a client like Claude Desktop, under one project state.

### Added
- **A harness for each project, from a short survey.** New Workspace offers **Create it and set up a project harness**, and an existing workspace has **Adopt harness** in Compass and the palette. A few questions (what outcome, engineering, UI or science, publication or production) give a proposal you can read and edit: the project's objective and acceptance criteria, the methodology modules it needs, the roles, the lead, and the workflow, from a single lead to a lead with a separate reviewer. Saved, it's a portable `cellix-harness.json`; nothing you already have (instructions, To-dos, worktrees, sessions) is overwritten, and running it again changes nothing. `cellix harness survey`, `preview`, `validate` and `save` do the same from a terminal.
- **What counts as done stays fixed while the way of working can change.** Approving a proposal records an immutable revision of its contract (objective, criteria, gates, limits). Strategies (roles, providers, workflow stages, parallel workers) can be proposed by an agent as Harness Architect, compared with `cellix harness diff`, activated, and rolled back without touching the contract or the revision work was pinned to.
- **Compass opens on the Brief.** Every tracked project, and any workspace read-only before you track it, opens on a short account of what was achieved, learned and decided, what is still unvalidated, and three to five recommendations, each with its reason, evidence and acceptance criteria. A science project compares measured runs with reproduced and published baselines only where dataset, protocol and metric match, and says so where they don't. Refresh re-reads the facts without calling a model.
- **Act on a recommendation.** Discuss, defer, ignore, view the evidence, or request work: one or several at once become shared To-dos, never twice. On an approved harness the button reads **Schedule work**: Cellix picks the lead's live session and, where a stage needs one, a worker by the role's provider preference and reported availability, shows you the assignment with its checklist, and the worker pulls it from its own turn once you confirm.
- **Claude Code and Codex hand work to each other.** A pinned To-do is bound to a lead and a worker session; the lead delegates, the worker pulls, acknowledges and finishes with a report, and the To-do closes if nobody changed it meanwhile. Delivery survives a broker restart without being sent twice; a lost answer waits for you to reconcile it. Parallel workers each own a separate Git worktree.
- **Done isn't accepted.** Accepting an outcome takes each criterion's observed result and evidence file, and an independent finding where a gate needs one. A reviewer, native or external, can inspect reported work before you accept it. Reopening the task, changing the evidence or leaving an objection open withdraws acceptance.
- **Change the lead without starting over.** **Harness: Manage project** (and **Manage harness** on the Brief) shows the lead, run state and each provider's availability, and pauses, resumes, transfers leadership or marks a provider available or unavailable. A transfer carries the pending work and pinned revisions to the new lead. With an approved fallback order, a reported subscription exhaustion or outage moves leadership to an available provider; a provider coming back changes nothing by itself.
- **Start the lead from setup.** At the end of setup, `start claude` or `start codex` opens one idle native session with the approved project context, after checking the installed client signs in with your subscription. No prompt is sent for you.
- **Claude Desktop and other MCP clients join the same project.** `cellix mcp install`, `check` and `disconnect` add one workspace to a client's settings without touching its other servers. Over local stdio, a client can read the approved harness, request work, take a review, or take an assigned task as lead or worker under a private grant, and report its result, all against the same To-dos and receipts. Nothing is reachable outside the granted workspace and tools.
- **The harness looks at itself.** `cellix harness evaluate` groups acceptances and review findings by the revision that governed the work, and the Brief recommends investigating a finding reviewers keep raising across tasks.
- **Providers as they are.** `cellix harness discover` reports the installed Codex and Claude clients' account mode, models, reasoning efforts and, when asked, Codex's usage windows; models can be pinned per project from a registry you write, each capability with its source.
- **Research draws its model.** A model configuration that declares components and connections becomes a figure in Compass Research, linked to its file.

### Fixed
- **A space typed in a table cell stays in that cell.** In a Markdown table, a space typed after a cell's words sent the caret, and what came next, into another cell or the row below. It stays in the cell now.
- **`cellix reply` takes a comment's number as Cellix shows it.** An agent replying to `#3` was refused, and a reply that reached a Cellix without the comment said only that there was no such comment. Replies now take `#3`, try the folder's own Cellix and then its repository's, and where none has the comment say which Cellix was asked and which comments are open there.
- **The preview's Fit button stays inside its shape.** While a picture or PDF was fitted, the Fit button's colour filled whole cells, so it spilled above and below its rounded chip. The chip alone is filled now, its word in the accent and centred in it.
- **Runs keep the selected chart in view.** Choosing a run near the foot of a long list left its chart off the page, and long published titles ran into their status. The selection, chart and value now stay visible together, and Research keeps its column labels while you open a deep result.
- **A failed run is never a finished one.** A failed run could count as finished and supply Table 1's best value, and a run marked finished with no result passed acceptance; neither does now.

## [0.26.0] - 2026-12-05

Training gets its monitoring: Compass's Runs tab charts every run of a research project, and the catch-up feeds the data in from wherever training runs.

### Added
- **A Runs tab in Compass, W&B's way.** A research project's runs stand beside their published results, each with its state; a picked run's history charts step by step, a second run pinned on the same axes in its own colour, and the pointer says the exact sample. The keys walk the samples, Tab walks the pick, and a run's detail in the results table offers View history, straight to its chart.
- **The status in words.** Over the chart, one line says where the charted runs stand: each series' trend ("loss falls 1 → 0.5"), the run's final numbers against the best ("Recall@10 0.0701 best", "NDCG@10 0.035 behind TIGER's 0.0384"), and "so far" for a run still going. On a narrow window the pieces wrap at their own seams, never cutting a metric in two.
- **Training watched wherever it runs.** Each run writes `runs/<name>/history.jsonl`, one sample a line; the charts follow it live as it grows. The catch-up's agent brings the data points in from anywhere — this machine, a Kubernetes cluster, SageMaker — matching samples to runs by folder, step and metric, appending only what's new, and leaving a run whose log is gone with its real final numbers.
- **The charts are live, and true to their runs.** Histories are keyed by the run's folder and re-read on the file's whole stamp, so a pick and a pin hold their runs however the rows reorder; a held sample stays where the keys put it while new samples arrive; and a chart scrolled off the top keeps drawing its foot.

### Fixed
- **Shared settings edits never lose each other.** Two windows, or a window and the CLI, editing the settings at once could write away each other's tracks and looks. Every edit now lands in the latest shared record under the operating system's own file lock, and a look never brings back a project someone untracked.
- **The Compass reader dropped re-reads.** After you looked at a project, every later read was discarded, so new commits never reached a window without a settings file.

## [0.25.5] - 2026-12-04

A catch-up reaches Claude Code however its hooks stand, a hover no longer resizes a full-screen program, and catch-ups write the plan and a research project's runs and paper.

### Fixed
- **A catch-up reaches Claude Code whose hooks don't reach Cellix.** The work went in only once the agent said it was ready, which a corporate build or a wrapper never does, so the tab opened empty. The work now goes in as the program's own argument — Claude Code's first prompt — so it owns its startup, its trust question and submitting it, with nothing typed in and no readiness to wait on. The card says "starting" until the start has answered; a start that never answers offers **Send instructions now** after the longest a start may take, never sending the whole work again on a guess where the start itself carried it; and a catch-up taken on by a new window after a restart offers the button rather than pretending the work was sent.
- **A hover no longer resizes a full-screen program.** Moving the mouse over a Codex session sized the program to the window, making it reflow and blink until it settled. Mouse reports now reach the program without ever sizing it, the mouse-reporting modes replay as the terminal takes them — the last asked for wins — and a session started by the folder's broker is fitted to the pane at once.
- **Catch-ups write the plan, and a research project's runs and paper.** Projects tracked before a plan file existed showed "There's no plan file to compare" and an empty Research tab. The catch-up now reuses the plan Compass reads (`docs/PLAN.md` and the others), copies one that lives elsewhere such as `paper/PLAN.md`, and only where none exists writes `docs/PLAN.md` from the history. In a research project it sets up what the Research view reads: the manuscript under `paper/`, reference rows from the paper's published numbers with their sources, and run rows from actual results. The Plan tab's empty state says a catch-up writes the plan.

## [0.25.4] - 2026-12-04

A catch-up starts after an upgrade and reaches Claude Code however it's set up, Compass keeps its cards on the page, and programs rejoined after a restart aren't answered old questions.

### Fixed
- **A catch-up starts after Cellix is upgraded.** On Linux, the background process that keeps sessions ran on after `cargo install` replaced the binary, and every catch-up then failed at once with "ended before it finished", even after Try again. Cellix now starts its sessions from the binary that's installed now, replaces a background process whose binary is gone, and shows the real error when a start fails. A session name already taken is retried under a new one.
- **A catch-up reaches Claude Code when its hooks don't answer.** Where Claude Code runs through a wrapper or with hooks turned off, the catch-up's work was never typed in. Cellix now types it once Claude Code is ready and idle, and after a minute the card offers **Send instructions now**. Nothing is typed while Claude Code is asking a question.
- **A Compass detail stays on the page.** A decision opened near the foot of a long list ran off the page and over the bottom bar. It now opens under the row you pressed on a narrow page, stays beside the rows in view on a wide one, and the page scrolls just enough to show it. Nothing on a Compass page draws past it any more.
- **A project with notes and no history says where it stands.** With 21 decisions waiting, a project that has no commits, releases or progress file said "Nothing recorded yet." It now says how many decisions wait for your yes, or else the latest decision.
- **Programs rejoined after a restart aren't answered old questions.** Joining a session again replayed the terminal's questions from before, and Cellix answered them again, so a shell or agent could get stray text typed at its prompt. Only questions asked after the join are answered now.

## [0.25.3] - 2026-12-04

Ask's answers read like a page, tables and all, and a to-do's description scrolls as a page does.

### Fixed
- **Ask's answers show their Markdown as a page does.** An answer with a table showed rows of pipes and dashes; headings, lists, code and quotes lost their shape. Answers, and comments whose words are Markdown, are now laid out by the same code as a Markdown file: tables in columns with their cells wrapping to the card, code blocks, quotes, lists and links that open. Copying still gives the Markdown as written, and Keep in Notes saves it.
- **A to-do's description scrolls as a page does.** In the to-do dialog the description moved one row per wheel step however fast you scrolled, so a swipe that runs down a page crawled through it. It now takes a page's step, up to as much as its box shows.

## [0.25.2] - 2026-12-03

Fixes from using 0.25: a catch-up that never ended, Merge Cells losing its cells, scrolling with Find open, Copy File's clipboard, and wide tables in documents.

### Changed
- **A table or code block wider than the text widens the page around it.** Text keeps its 88-column reading width, but a wider table or code block now takes the pane's spare room, evenly on both sides, and only scrolls sideways once it's wider than the pane. A table column holding sentences still wraps at the reading width.
- **Copies from the side pane need you.** What a program in the side pane copies reaches your clipboard only just after you pressed a key, clicked or pasted there, so an agent's copy, or an old one replayed when Cellix joins a session again, can't replace what you copied.

### Fixed
- **A Compass catch-up finishes.** It could wait for ever when the agent's turn ended before Cellix heard that the work had gone in; it now ends on the agent's turn in either order. **Try again** no longer fails at once in a normal window, a running catch-up has **Stop catching up**, and a catch-up still running when you open the window again is followed to its end.
- **Merge Cells keeps the cells you took.** Right-clicking in the space after a selected cell's words dropped the selection, so Merge Cells was greyed out. Anywhere in the cells you took now keeps them, in LaTeX and Markdown, dragged or Shift+clicked.
- **The wheel scrolls while Find is open.** With Find's bar open nothing scrolled: not a file, a page, Review, a list in the side pane or a terminal. It now scrolls what's under the pointer, and Find keeps its words, matches and focus.
- **Copy File puts the file on your clipboard.** It only kept the file inside Cellix for Paste Files, so pasting elsewhere gave whatever was copied last, often an agent's answer. Now the clipboard gets the file's text, or its path for a picture, a PDF or a file over 1 MB.

## [0.25.1] - 2026-12-03

The way back from Workspaces, All projects and Notifications is a button like the others.

### Fixed
- **Back to your workspace looks like every other button.** The **Back to … Esc** button at the right of the layer's tabs was drawn its own way: shorter, with less air round its words, more of it before "Back" than after "Esc", and "Esc" too dim to read easily. It now has the same height, word size and air on both sides as the buttons in Cellix's other tab rows, keeps clear of the lines above and below it, and shows "Esc" in the same grey as the tabs beside it.

## [0.25.0] - 2026-12-03

A layer above your workspaces for what spans them: Workspaces, All projects and Notifications. Compass catches an older project up on its history with an agent, table cells merge and take colours, the bell tells news from what needs you, and New Workspace can make the folder.

### Added
- **Above your workspaces.** What covers many workspaces no longer opens inside one. **Workspaces**, **All projects** and **Notifications** are tabs of a layer over the whole window, above every workspace, with the bar still at the foot and a way back to the workspace you came from (Esc). The squares at the right of the bar open Workspaces, Compass's item All projects, and the bell Notifications; pressing the one that's open puts it away. The palette has **View: Show Workspaces**, **View: Show All Projects** and **View: Show Notifications**.
- **Workspaces** shows a card for every workspace Cellix keeps on the machine, running or stopped: its folder and branch, each agent and what it's doing, its Compass status and what it last did, with **Open** or **Resume**, and **Stop** or **Close**. A card at the end opens a new workspace.
- **Notifications** puts what needs you first and finished turns after, each under its workspace, with chips for **Needs you** and **Finished**, a chooser for one workspace's, and **Clear finished**. A row's button opens the prompt, plan, session, thread or failures in its workspace.
- **New Workspace can create the folder.** Type a path to a folder that isn't there yet, such as `~/dev/newproj`, and the finder offers **Create folder ~/dev/newproj and open it**, and under it the same with a new git repository. It makes the folders over it that are missing too, up to three. When it can't, the row says why: a file is in the way, the name has a letter no folder can have, too many folders are missing, or you can't write in the folder over it. The finder's hint says you can type a new path.
- **Table cells merge and take colours, in LaTeX and Markdown.** Drag across cells, or click one and Shift+click another, then right-click: **Merge Cells** joins them, **Split Cell** parts them again, and **Cell Colour** offers seven light tints and **No Colour**. In a paper this writes `\multicolumn`, `\multirow`, `\cellcolor` and, for a whole row, `\rowcolor`, and adds `\usepackage[table]{xcolor}` and `\usepackage{multirow}` to the preamble when they're missing, in the main file if the table is in one it takes in. A Markdown table asks first, then becomes an HTML table with `colspan`, `rowspan` and the colours (GitHub keeps the merged cells and drops the colours); inserting, aligning and deleting rows and columns keep working on it. The page shows merged cells across their columns and rows and coloured cells on their colour, as the PDF does. Each change to the file is one undo.
- **Shift+F10 opens the right-click menu at the caret**, so a table's cells can be selected, merged and coloured from the keyboard.
- **Compass catches a project up on its history.** A project tracked mid-life has months of history whose reasons nobody recorded. Compass offers to catch up on it: **Start** runs your default agent in the side pane, which reads the commits with their messages, the tags, the changelog and the design, plan, decision and progress files with their history, and notes the decisions, reversals, dropped approaches and changes of plan it finds, each with its reason, its day and where it found it. **Catch up with an agent** does the same at any time, from the sidebar, a project's page or the palette, and after a first one reads **Catch up since** its date. While it runs the card says so with a link to its tab; finished, it says how many notes it left; stopped, it says so, with **Try again**.
- **A catch-up's notes are reviewed together.** **Review them** opens Decisions with only those notes, oldest first, each with **Yes** and **No**, or **Record all** and **Dismiss all**, which ask once. An answered note leaves the list at once.
- **`cellix compass note` takes `--at` and `--from`.** `--at` is a date or a commit, whose date is used; `--from` names a commit or a file and line. A note found in the history stands on the map and in Decisions at the day it happened.

### Changed
- **The bell says whether anything needs you.** It's yellow while all that waits is news, such as an agent that finished its turn, and red as soon as something needs you: an agent asking, a plan to review, an answer to your comment, or a failed test run, and then it has a dot as well, so the two differ in shape too. A workspace's tile in the bar follows the same rule.
- **All projects** moved from a tab in whichever workspace was in front to the layer above them all. Each project is a row with a wider name column, and a press goes to its workspace (opening it if it isn't open) with Compass and the project's map open there. Workspaces Compass doesn't track are offered with **Track it**. The sidebar's Compass view shows this project only.
- **The side pane has no Inbox tab any more**: what was in it is Notifications, above the workspaces.

### Fixed
- **Long links and words stay inside a comment's card.** A web address, a path or a word wider than the card ran past its edge. It now breaks inside the card, after a `/`, `?`, `&`, `=`, `-`, `_` or `.` where it can, and between letters where it can't. A broken link is still one link: each of its rows is underlined, and a click on any of them opens the whole address. The same goes for agents' answers, the box you write a comment in, the Ask card, the to-do dialog and an agent's page in a terminal without pictures.

## [0.24.0] - 2026-12-02

Compass: where every project you track stands, what changed and why, and what needs you.

### Added
- **Compass tracks the projects you choose.** Track a workspace from the compass in the views row, or with **Compass: Track this workspace** (tick **It's research** for a research project). Compass reads what a project already keeps: its commits, releases, changelog, decision and progress files, to-dos and side branches. Nobody keeps it up by hand.
- **Compass in the bar at the foot** says what needs you across every tracked project and opens **All projects**: what changed since you last looked, and each project's lane over the weeks with its releases, decisions, changes of plan and what waits on you.
- **A project's page** has its **Map** (press a mark to read what happened, why, and where that comes from), its **Decisions**, and its **Plan then and now**: the plan's headings kept, added and gone, with the changes in between.
- **A research project's Research tab** has a results table like a paper's Table 1. Published numbers come from `runs/reference.json` with their sources, and your runs from each `runs/<name>/results.json`. The best of each column is bold, and a run still going shows its progress. The tab also lists the manuscript's sections from `paper/main.tex` (written, draft, not started or out of date, opened at the heading with a press) and the paper's figures with their captions. A running row or an unfinished section can become a to-do.
- **Agents add only the why.** An agent in a tracked project is told to record a change of plan or a decision with its reason, as one plain sentence, and never to type numbers into a note. What it writes is a card that waits for your **Yes, record it**. `cellix compass` shows the same from the shell, and `--json` gives it to scripts.

## [0.23.1] - 2026-12-02

Agents know what's left on the to-do list.

### Added
- **An agent starting in the side pane is told what's left to do.** It used to hear only that the workspace has a to-do list. Now it's told how many to-dos are open, how many are urgent, and the first three by priority with their numbers, so it knows #12 is urgent without having to look.

### Fixed
- **Claude Code's newer to-do tools fill the list.** Claude Code can keep its to-dos with `TaskCreate` and `TaskUpdate`, one task at a time, as well as with the older `TodoWrite`. Only the older one reached Cellix's list. Now each task Claude Code creates, starts, finishes, renames or deletes shows in the list as it happens.

## [0.23.0] - 2026-12-02

terminal-browser opens its pages in Cellix, and "needs you" says so when an agent asks and only then.

### Added
- **terminal-browser opens its pages in Cellix's browser tab.** An agent following a terminal-browser skill runs `terminal-browser open <url> --split right`, which asks the terminal it runs in for a new pane. Run in Cellix's side pane, it asked the terminal outside Cellix, or found none. Cellix now answers terminal-browser's terminal socket for the programs its side pane starts, and the page opens in the browser tab, as `cellix open <url>` does. Only terminal-browser opening a page is run this way, and nothing is offered that would type into a pane.

### Fixed
- **An agent shows "needs you" as soon as it asks.** Cellix heard of a Claude Code question or permission dialog from Claude Code's notification, which comes six seconds after it shows, so the agent read "working" while its question waited. It's heard as the dialog shows now.
- **And until the one that asked goes on.** Any tool finishing marked the agent working again, a subagent's too, so a question waiting while subagents worked read as answered, and a subagent's question read as the whole agent's. Cellix now keeps track of which of the agent's workers asked: the agent needs you until that one goes on or ends, or the turn ends.

## [0.22.0] - 2026-12-02

Agents that know where they run, can read your terminal and show you a page, and a few things fixed from a day's use.

### Added
- **Agents can read your terminal.** `cellix agent ls` lists your own Terminal tabs as `terminal`, `terminal-2` and on, and `cellix agent read terminal` gives what one shows, so an agent you point at "the error in my terminal" reads it. An agent can't type in one or stop it: it runs commands with its own tools, which ask your leave as they always do.
- **`cellix open <url>`.** An agent shows you a web page in Cellix's browser tab in the side pane, as Open in Browser does, and is told where it went; where the pane can't show pages, the system's browser opens it and the agent is told why.
- **Agents are told what Cellix offers.** An agent started in the side pane (Claude Code, Codex or Gemini CLI) is told as its session starts, and again after it's compacted or cleared, that it runs in Cellix, the name other agents reach it by, and the commands it can use: opening files and pages, the other agents and your terminal, review comments, plans and to-dos. It no longer has to find a skill first, and one asked for a browser no longer reaches for a split Cellix doesn't make.
- **A to-do's creation date.** A to-do's dialog says when it was made, beside its owner and number, for reading only.

### Fixed
- **Every priority in a narrow to-do dialog.** At a narrow width the priority row had room for four of its five choices, and Urgent couldn't be picked. Its choices narrow to fit, all alike.
- **The card asking whether an agent may start another shows over a full-screen pane.** With the side pane filling the window, the card was drawn only once the pane was restored, so the agent waited on a question you couldn't see.
- **Codex scrolls after you come back to it.** Codex runs on the terminal's alternate screen and takes the mouse. A session host keeps the last 4 MB of what its program printed for the next Cellix to show, and in a long session the switch to that screen and to the mouse had gone from it, so a Cellix opened again after a dropped SSH connection showed Codex on the main screen and the wheel scrolled nothing. The host now follows the modes in force where what it keeps begins, the alternate screen, the mouse's reporting, cursor keys, focus and bracketed paste, and sets them again first.

## [0.21.1] - 2026-11-30

PDFs whose quotes read as their words do.

### Fixed
- **A PDF's words, as you read them.** Many PDFs write a word a letter or two at a time, kerned, and some place every letter on its own; Cellix ended a word at every piece, so a comment or a question on a German course quoted "Ge r m a n Le…". Words are now read from where their letters stand on the page, as PdfCraft reads them: letters close together on a line are a word, and a gap wider than the line's usual one is a space, written or not. A letter a PDF draws twice to fake bold is read once, and selections fit the words they cover.
- **Ligatures and hyphenated words.** A ligature a font draws as one glyph, ﬁ or ﬂ, reads as its letters, so a quote says "find". A word hyphenated at a line's end is joined in a quote, "ler-" and "nen" as "lernen"; a hyphen that's the word's own, "Deutsch-Englisch", stays.
- **Comments made before.** A comment whose quote was read with spaces between letters is still placed on its page, not marked as one whose words are gone.
- **Cellix ends at once when its terminal closes.** Since 0.21.0 a stop, or a terminal closed under it, could leave Cellix taking seconds to end on macOS: it waited on the folder's broker, which it had started as a child of its own, and the broker held on to what Cellix had open. The broker now starts on its own, as no child of the window's, with nothing of the window's open.

## [0.21.0] - 2026-11-30

Agents that keep talking when your connection drops, and PDFs with broken fonts that still take comments.

### Added
- **A folder's broker.** Agents in a folder now reach Cellix through a small process of the folder's own, started by the first Cellix you open there and kept apart from your terminal, as herdr's core is. A dropped SSH connection, a closed terminal or a hang-up ends the window, not the broker. It answers every `cellix agent` call and agents' hooks, and types messages into each agent through the session that holds it, so agents keep starting, messaging, reading and waiting for each other with no window open. The next Cellix you open in that folder attaches to it and finds them still running, with what they said. It ends once no window is attached and nothing runs there. What only you can answer stays with your window: whether an agent may start another is asked there, and with no window open the start waits its 90 seconds and is refused, unless you've said agents here may always start others. A message still waits while you're typing in its agent. `CELLIX_NO_BROKER=1` keeps the folder's socket in the window, as before.

### Fixed
- **A PDF whose font table is broken takes comments and questions.** 0.20.1 kept such a PDF from crashing Cellix, but the pages it tripped on came back with no words: a drag over the text moved the page instead of selecting it, and Comment and Ask never came. The broken table is now set aside and the letters read from the font's own encoding, so the words select, and comment and ask, as on any other PDF.
- **The To-dos list's hover stays inside it.** With the list open, moving the pointer up and down over the file beside it lit the row level with it and opened its tip: any point right of a row counted as its remove button. Nothing outside the list is on it now.
- **A pane inside Claude Code on a folder Cellix already serves.** It stopped at once when another Cellix had the folder; it now attaches to the folder's broker, and what Claude Code sends it reaches it whichever window is in front.

## [0.20.2] - 2026-11-29

Agents that answer the agent that started them.

### Fixed
- **A reply to an agent that's asking you something waits.** A message to an agent waiting on your answer, such as Codex asking leave to run a command, was refused at once, so a helper's report that came then was lost. It now waits until you've answered and goes in, and is refused only if you haven't by the send's `--timeout` (180 seconds). It's still never typed into the question.
- **A script that runs a known agent is that agent.** A wrapper such as `claude-ds`, running Claude Code on DeepSeek, counted as a plain command by its name, so what another agent sent it didn't say who sent it, and it had no one to report back to. Once its hooks say what it is, it's that agent: its task and messages are marked with their sender, it hears about its own helpers, and the Agents list shows it as such.

## [0.20.1] - 2026-11-29

PDFs that open whatever their fonts say, text selected as a reader selects it, and a to-do's description that scrolls.

### Fixed
- **A PDF whose font table ends early opens.** The text layer's reader panicked on such a font, on the worker that also draws the pages: the page stayed blank and the library's message was printed over the screen. Both PDF libraries now run contained; that page draws, without words to select, and nothing is printed.
- **Selecting a PDF's words.** A drag picked only the words inside the box it spanned and ringed them as one box. It now selects as a reader does, in reading order from the word it started on to the word under the pointer, the rest of the first line and the lines between whole, while the pointer moves, outlined the shape selected text takes. Alt with the drag still marks a rectangle. A keyboard selection is outlined the same way.
- **A to-do's description scrolls.** It opened scrolled to its end, and the wheel did nothing. It opens at its start; the wheel over the box scrolls it, with a thumb saying where it stands; a press on a row leaves the rows still, and a key that moves the caret brings its row back.

## [0.20.0] - 2026-11-29

To-dos with numbers and priorities, and a description written as a page is.

### Added
- **Numbers.** Every to-do has a number in its workspace, **#1**, **#2** and on, given when it's made and never changed or reused; a sub-task takes the next one too. It stands before the title in the list and in the dialog's header, and `cellix todo` takes `12` or `#12` wherever it took an id. A list from an earlier Cellix is numbered once, in the order its to-dos were made, and an earlier Cellix still reads a list written now.
- **Priorities.** None, Low, Medium, High and Urgent, each with a mark of Cellix's own, by shape and colour, and a letter where the window is text. The list goes by priority within each state, highest first. The dialog has a priority pick; `cellix todo add|set … --priority high`, and agents are told how.
- **The description's toolbar.** A to-do's description has the Markdown page's own toolbar inside its box, along the top: the heading menu, bold, italic, strike, code, link, bullets, numbers, tasks, quote, formula, table, picture, diagram and rule, with the page's keys, folding into More when narrow. It replaces the row of letters under the box.

### Changed
- `cellix todo add` prints the new to-do's number; `cellix todo list --json` has the id.

## [0.19.0] - 2026-11-29

PDFs from the keyboard, Ask that shows what it sends, and a search of a whole chat.

### Added
- **A PDF by keyboard.** Enter on a page puts a word caret on it: the arrows move by word and line, Home and End take a line's ends, Shift with them selects, and Alt+C or Alt+A comments or asks on the selection; Esc puts it down. **Alt+R** marks a region: the arrows move the rectangle, Shift with them resizes it, Enter picks it. Both work on the cell tier too, where the selection is said in a line under the page. A scan, with no words, marks a region the same way.
- **Ask shows what it will send.** Ask's card has **Preview**: the file, the page, the quoted words and the page's own words, exactly as the question will carry them, with no agent run. For a region, an agent that reads pictures, as Claude Code does, is given the crop of the page as it's drawn, saved under `.cellix/ask` and shown in the side pane first; an agent that reads only words is given the page's words instead.
- **Transcript: Find in All Turns…** searches a big chat's whole file in bounded reads, even a turn with a line many megabytes long, keeps up to 50 matches earliest first, and opens a page of the turns around the one picked with the words found marked. Esc stops it partway and says how far it read.

### Changed
- **Receive Files** and **Save to Local** check before moving a byte: the size the terminal lists, the free space where the file goes, and the terminal itself (kitty takes files; Ghostty, tmux and Zellij are said to be unable). A receive that gets more than it was promised, or a send whose file changes while it's sent, stops and leaves no half-written file behind.

### Fixed
- A hovered problem's whole message shows in a card beside it, with Ask Agent still in reach; before, it was cut short of the button.
- In the light theme a PDF's page edge, raised cards and quiet buttons stand off their ground; a lit comment is the accent throughout, its Edit and Delete readable on the tint; rings sit centred on the words they mark.
- The zoom bar says Fit once while fitting and a percentage when zoomed; Ask's Preview and Ask stand apart from its quick questions on the same row; the To-do dialog's marks stand between the field and the buttons; a turn's review ends with no commit control to look for.

## [0.18.0] - 2026-11-28

PDFs you read and review, documents that live elsewhere, and a paper's citations to follow.

### Added
- **PDFs as documents.** A `.pdf` opens as a normal tab with a reader of its own: page, zoom, Fit, scroll, a picked passage or a marked region, anchors and rings, comments beside the page, and Ask whose answer cites the pages it used. Each tab keeps its own place; two papers are independent, and two with one basename are told apart. A PDF is read-only: Save says so and leaves the file untouched.
- **Reading a PDF locally.** Document Notes keeps one editable entry per document, outside the file and saved with the last good copy. A passage or region is anchored with its page and quoted words; a comment on a PDF that changed is flagged where it can't be placed rather than dropped. Ask uses only what is sent, keeps an answer in Notes, and works offline.
- **Reviewing a shared document.** **Review Remote Doc…**, or `cellix review <link>`, has Claude Code read a document through its own doc tool into a read-only page: others' comments under their names, yours as drafts posted one at a time by **Post to Doc**. A draft keeps the copy of the words it was made on and the version it was read at; **Sync** merges by id and keeps drafts; a post names the copy and version and checks for your own same comment first, so **Retry** after a lost answer adds nothing twice. A passage that moved, was removed, lost its words or can't be told apart from another copy is refused with the reason, never placed on a guess. Replies, **Post All Drafts**, **End Review**, and a closed tab that stays closed.
- **Citations followed.** In a paper, Ctrl+click what a `\cite` prints to open its `.bib` entry (or an inline `\bibitem`), or what a `\ref` prints to open its `\label`; **Go Back** returns to the same paragraph. Right-click has **Go to Reference** and **Copy Key**.
- **Every turn of a chat.** A transcript bigger than its page shows the last 16 MB as text; **Show All Turns** reads all of it, so Find reaches an early match. Esc stops the read and leaves no page behind.
- **Exports.** Markdown exports to PDF through LaTeX with equations, footnotes and links, and **Export to Word** writes an editable `.docx` with your tracked changes as Word's own revisions. A multi-file LaTeX paper builds with BibTeX citations; the Word sample and the five-person review exercise are in `docs/ACCEPTANCE.md`.
- **Files across the terminal.** **Save to Local** and **Receive Files** through kitty's OSC 5113 transfer, both directions, over SSH too.
- **Try a document review.** A prepared exercise opens a methods section with a comment on the changed sample size, the cited table it follows and returns from, an agent's answer waiting, and an unresolved comment to resume at.
- An embedded browser's pane now gets the mouse in pixels when its session asks for SGR-Pixels.

### Fixed
- A parent's fold mark reads as a control in the title's ink; the To-do dialog sits closer; a review's front line stops after its title; a pager's disabled end is dimmed; severity has a shape; a two-line title is balanced; narrow headers keep their actions; quiet words keep AA contrast on tinted, raised and selected grounds.
- A PDF tab refits when the Comments pane opens beside it, and a picked passage is ringed in the accent rather than washed out.

## [0.17.0] - 2026-11-27

A shared list of what is left, for you and your agents.

### Added
- **To-dos.** A seventh view in the sidebar, and **View: Show To-dos**: one list per workspace, shared by you and every agent. In progress first, then to do, with done folded under **Show 2 done**. A row has its state's mark, its words, a parent's progress and its owner — the agent's own mark or a quiet **you**; a press on the box ticks it, on the words renames it in place, the × under the pointer removes it, and **+ Add a To-do** ends the list. One level of sub-tasks: the + on a top-level row adds a child, a parent's box ticks them all, its chevron folds them, and it is done only when all of them are. An item under way shows the agent's active form under its words. The list is `.cellix/todos.jsonl`, one event a line, so writers needn't coordinate and a line that can't be read costs only itself.
- **Your agents' lists.** Claude Code's `TodoWrite` appears and changes by itself through its PostToolUse hook. Other agents keep theirs with `cellix todo add|set|active|edit|rm|list`, which writes the log directly, with no Cellix running; the shared Claude Code, Codex and Gemini skill tells them how. A write from an agent or the CLI shows in a running Cellix on its next tick.
- **The drawer.** At 70 to 119 columns with the side pane open, any sidebar view, To-dos included, opens as a drawer over the file, stopping at the pane's edge; a press elsewhere closes it. The sidebar's minimum is 23 columns, seven views wide, so a 72-column window keeps 49 for the file.

### Fixed
- The file's tab row no longer shows through a drawer's views row.

## [0.16.3] - 2026-11-26

### Added
- The pointer takes the hand over a link a press opens: with Ctrl held on a page's link or a terminal's, in the side pane and in peek, and on a comment's card, where a plain click opens it.

## [0.16.2] - 2026-11-26

### Fixed
- Settings › Integrations' agents' switch list has a **Your agents** heading over it, its cards' actions stand on each card's title line as every other button does, the line under the Default agent sits evenly between the note and the cards, and the Remote docs card's copy reads cleanly.
- A settings note too long for its room ends with "…" instead of stopping mid-word.
- A gitignored file's name in the tree reads at 4.5 to 1 in both themes; it was 3.49 to 1 in the dark theme and 2.99 in the light.

## [0.16.1] - 2026-11-26

### Fixed
- Settings › Integrations' **Default agent** row keeps your runner's segment beside the agents left on. With agents turned off, the segment was placed after a full four-agent track: it began past where the choices ended and ran off the page, under the scrollbar, and the track stretched to the window's edge.

## [0.16.0] - 2026-11-25

Your own agents, and the whole review at once.

### Added
- **Your own agents.** A runner like `claude-ds` — a command that wraps an agent's CLI, for another model behind the same interface — is a first-class agent. Settings › Integrations' **Your agents** card lists yours with Add (a name, a command and the agent it works like), Edit and Remove, and offers runners found on your PATH with **Add as Claude Code**; Cellix reads only their names and the executable bit, never a runner's contents. Once added, a runner is offered everywhere an agent is — the + menu, START, New Worktree, Review with… and the **Default agent** row — and runs everywhere one does: in the side pane, in Ask, Polish and Validate, and as the reader of remote docs where it works like Claude Code, with that agent's marks, hooks, plugin and treatment, its cards saying its name. Kept sessions resume the like agent's way. One that needs something interactive (a Keychain prompt, a sign-in) says what it printed on the card, and suggests running it once in a Terminal tab.
- **Agents turn on and off.** Every agent, built-in or your own, has a switch in the same list (`disabled_agents`). Off, it's offered nowhere new; what's already running keeps its tab and can still be resumed, and the Default agent row, which Auto then answers for, stops offering it. The Agents panel says where the switches are when none are on.
- **The whole review at once.** At the top of the Comments pane: **Validate All** and **Polish All** run over your comments with no result yet, two at a time, with "Validating 2 of 5" and a **Stop** that lets what's under way finish and starts nothing more; on a remote doc, **Post All Drafts** asks first and posts one at a time, a refused one saying why on its card while the rest still go. A press on a kind's pill lists only that kind, and the row acts on what the pane shows. The question's detail wraps and the dialog grows with it; the row's buttons flow over rows where the pane has no room, each whole.
- **The Default agent** answers Ask, Polish and Validate, picked in Settings › Integrations. **Validate** checks one comment of yours against the whole document — it holds up, it doesn't, or it's already answered, with the kind and why — kept with the comment across sync and restarts. **Polish** works on a page's comments too, and your card's buttons are the same on a page and on a remote doc; only posting differs.

### Fixed
- The head's quiet "Others: N" keeps a 4.5-to-1 contrast in the light theme.
- Two pixel-tier tests named the harness's terminal rather than a plain one, so they could fail on a machine whose terminal config sizes tiles differently.

## [0.15.1] - 2026-11-25

A workspace you close stays closed.

### Fixed
- A workspace closed from its tile, with nothing running in it, opened again the next time Cellix started. A terminal or agent stopped on Quit or on closing its workspace kept its host waiting to tell a viewer that it had ended, and with Cellix gone nobody heard, so the next Cellix took it for something still running. The host now lets go once the program ends, and ends one that ignores the hang-up a few seconds later. A folder where something only stopped, as when the machine restarted, is now offered to resume (the folder picker, `cellix ls`) rather than opened by itself.
- Cellix's own tests left folders in your `~/.cache/cellix/sessions` each time they ran. They keep to a cache of their own now. Cellix skips the old ones, as their projects are gone; `rm -rf ~/.cache/cellix/sessions` clears them, along with the tabs each project had open.

## [0.15.0] - 2026-11-25

Review a doc that lives in another tool, commenting one paragraph at a time.

### Added
- **Review Remote Doc…** (the palette, or `cellix review <link>`): Claude Code reads a document and its comments in the background, through the MCP server of the tool it lives in, and Cellix opens it as a page under a cloud tab, with where it came from, when it was synced, **Sync**, **Open in Browser** and **End Review**. The first review asks which MCP server is the doc tool's (`remote_docs_mcp`, also in Settings › Integrations), and the agent is allowed that server's tools only. The copy is kept under `.cellix/remote`, which git ignores, until you end the review.
- Others' comments show under their names, with their replies. Yours are drafts until you press **Post to Doc** on one: that posts that comment, once, and its card then says when it was posted. Nothing else posts, not Sync and not Enter. A post that fails keeps the draft and says why, a sign-in that ran out included, with **Retry** and **Copy**.
- **Polish** has the agent make a draft short and clear; its version shows under yours with **Use This** and **Keep Mine**.
- Replies to any comment are drafts posted one by one the same way.

### Fixed
- Cellix's tests started your own login shell for their terminals, running its startup files; a slow one held a test run up for half an hour. Tests now always use `/bin/sh`, and you still get your own shell.

## [0.14.2] - 2026-11-24

A long question in Ask wraps, and all of it stays in view.

### Fixed
- Ask's field put a long question on one line, running past the box's edge where it couldn't be seen. It now wraps as the comment box does, a line at a time under one box, up to five lines and then keeping the line you're typing on in view; a click on any line puts the caret there. The follow-up field does the same.

## [0.14.1] - 2026-11-23

Settings' switches are round.

### Fixed
- A switch in Settings drew its knob as an oval and could stretch its track, depending on the font and the row height: its knob was sized in columns and lines, which are rarely the same width as height. Switches are now sized in pixels, a pill with a round knob in any terminal and at any row height.

## [0.14.0] - 2026-11-23

Every text box writes as the file does, and replies can be edited and deleted.

### Changed
- Every text box edits with the file's own code: the comment and reply boxes, Ask, the side pane's field, the commit message, the palette, Find, Rename and the other prompts, Go to Line, Search, Settings' filter, New Worktree and the emoji picker. Shift with any move selects; typing or pasting replaces the selection; copy, cut, undo and redo work; Option+Left/Right moves by word in every form a terminal sends it. Ctrl+A (Cmd+A) now selects the box's whole text, where it went to the start of the line.
- The mouse works in every box as in the file: a click puts the caret where you press, a drag selects, a double-click takes a word, a triple-click the line, and Shift+click extends. The comment box and Ask's field took no clicks before.
- With the `vim` or `neovim` keymap, the boxes you write in (comments, replies, Ask, the side pane's field, the commit message) follow Vim: they open in Insert, Esc goes to Normal, shown in the box, with motions, counts, operators, text objects and Visual, and Esc again closes them as before. One-line boxes keep the plain keys in every keymap, so Esc closes them at once. Boxes use Cellix's own Vim, not your Neovim config.

### Added
- Replies on a comment have Edit and Delete, as the comment does. Your own replies can be edited and deleted; an agent's can be deleted but not edited. Deleting an agent's "done" reply marks the comment not addressed again.

## [0.13.2] - 2026-11-22

Agents reach the Cellix you're looking at, and a file one opens comes into view.

### Fixed
- With a second Cellix open on the same folder, say one left running in tmux or behind an SSH connection that dropped, agents reached the one opened first: `cellix open` opened their file in it, out of sight, and their replies to comments you could see were told "there's no comment". The Cellix you opened last now takes the folder's agents. The other says so, and takes them back within a few seconds of that one closing. A Cellix stopped by a hang-up also no longer deletes the newer one's socket.
- A file an agent opened with `cellix open` could stand behind the side pane given the whole window, Review, or the sidebar in a narrow window, where Claude Code's own `openFile` brought it forward. It now comes into view either way, and the keyboard stays with the agent.
- `cellix open` said "ok" before Cellix had tried. It now answers once the file is open, and says when it opened in a workspace that isn't on screen, or why it couldn't open it, and fails then.
- A reply Cellix was too busy to take within two seconds was told "there's no comment N". It's now told Cellix was busy, and not to send the reply again.

## [0.13.1] - 2026-11-22

The keyboard starts in the agent, and Claude Code's cursor shows only where your typing goes.

### Changed
- A workspace that opens with an agent in front of its side pane starts with the keyboard in that agent, where it started in the file, so the first thing typed reaches it. Not where a file was named on the command line, or a dialog or Settings is open; a workspace you come back to keeps the keyboard where you left it.

### Fixed
- Claude Code's cursor showed in the side pane while the keyboard was elsewhere, so it looked as if typing would go there. A program in the side pane that asks to be told (focus reports) is now told when it gets the keyboard and when it loses it: a click elsewhere, another tab in front, another workspace, or Cellix's window behind another. Claude Code draws its cursor only while it has it. A session kept running while Cellix was closed is told again when Cellix comes back, and the file's caret hides while the pane has the keyboard.
- A helper shown live over the pane (peek) takes the keys while it's open; they went to the tab under it.

## [0.13.0] - 2026-11-22

Kiro CLI joins the agents, and a folder a click opened stays open.

### Added
- Kiro CLI, as an agent in the side pane: `cellix setup kiro` (or Install under Settings › Integrations) writes one file of Cellix's own, `~/.kiro/hooks/cellix.json`, among Kiro CLI's global hooks, and `--remove` takes back exactly that file; your Kiro agent files are left as they are. Kiro says when it's working, when it asks to run something (needs you, with what it asks) and when it's done, on its tab, in the Agents list, on the workspace's tile and in the Inbox, and its tab is named by what you first asked it. The + menu and START offer it where `kiro-cli` is installed, it has a mark of Cellix's own, Resume starts its session again with `kiro-cli chat --resume-id`, and `kiro-cli` typed in a Terminal tab makes that tab Kiro's. Its hooks need Kiro CLI 3.0 or later, which setup says on an older one. It takes your comments through Ask Agent; Ask isn't offered for it yet. It hasn't been tried with the real Kiro CLI.

### Fixed
- A click that opened a folder in the Explorer sometimes shut it again a moment later, as if clicked twice: a look at the disk that had started before the click came in with the tree as it was. Such a look now leaves the tree alone and only brings git's marks; the next one shows the tree as it is.

## [0.12.1] - 2026-11-20

The cursor blinks, every box edits text as the others do, and an agent's tab is named by the conversation it holds, wherever it runs.

### Added
- The cursor blinks, as VS Code's does, half a second each way: in files and pages, in every text box, and in a terminal pane unless its program asks for a steady cursor. Any key, click or move shows it solid and starts the blink again, and it stays still while Cellix's window is behind another. Settings › Editor › Cursor blinking turns it off (`cursor_blink` in `~/.config/cellix/settings.json`). In the cell tier the terminal blinks its own cursor; elsewhere a blink re-shows a picture the terminal already holds, a few hundred bytes a second, and a window in the background wakes for nothing.

### Changed
- An agent's tab is named by the conversation it holds, wherever it runs. Cellix reads Claude Code's own record of each running session (`~/.claude/sessions/<pid>.json`, under `CLAUDE_CONFIG_DIR` when set) for its conversation, and names the tab by that conversation's title or its first prompt, so a tab no longer depends on which `cellix` the plugin's hooks find first on the PATH. After `/clear`, `/resume` or a new conversation in the same tab, the name, the first prompt and the context meter start over.
- `claude` typed at a Terminal tab's prompt names and marks that tab as an agent's tab, by its conversation, where it read "claude"; its spinner and dots follow its hooks, and when it exits the tab is a terminal again.
- Every text box edits as the comment box does: Rename tab and every other prompt (Rename Symbol, a file's name, a stash's message…), both of the Find bar's fields, the Search sidebar's boxes, Settings' filter, the commit message and New Worktree. They have a caret that the arrows, Home and End move, a word at a time with Alt or Ctrl, Option+Backspace and Ctrl+W delete the word before it, Delete, Cmd+Backspace and Ctrl+K clear to the line's ends, paste goes in at the caret, and a click puts the caret where you press. Where they took letters and Backspace only, Ctrl+W in a box now deletes a word rather than closing the tab behind it.
- A box's caret stands where it is, between two letters and clear of both, and a text longer than its box shows the part the caret is in.

### Fixed
- Pasting while the Search sidebar or Settings had the keyboard went into the file behind them, and the emoji picker's field didn't take the word and line deletes.
- Claude Code tabs stayed "Claude Code" on a machine where the hooks' `cellix` was an older one, or where Claude Code was started from a Terminal tab.

## [0.12.0] - 2026-11-20

Ask: select words on a page, in code or in a terminal's output and ask the agent about them, as a side question that comes back on a card, not as a comment. Agents' tabs are named by what they're working on, every comment shows its number, and "#33" goes to comment 33, whose words you can now select and copy. Installing a language server works on Linux without root, and Settings says how each one installs before you press. The Agents list shows only agents you can act on here, the comment order you pick is kept for every Cellix on the machine, and a round of polish evens out tabs, buttons, cards and pages.

### Added
- **Ask.** A selection's buttons are Comment and Ask, on a page, in code and on a terminal's output, and Alt+A opens Ask: a card under the words with a field, and Explain, Define and Simplify for the usual questions. The agent's own command line answers in the background, read-only, with the whole document (the selection marked, the headings over it, a paper's `\input` files read in), so a question about one word is answered from everything around it. The answer streams onto the card, with Copy, Follow Up (which goes on in the same side conversation), Make a Comment (for when it was feedback after all) and Dismiss. Every later question about the same document goes on in its one side conversation. Where Claude Code works here, "With the agent's conversation" asks in a copy of what it already knows, and leaves its own conversation as it was. An answer is never a comment: it's never counted, sent or handed to the agent. Claude Code, Codex and Gemini CLI can answer; with none installed the card says what Ask needs.
- The order you pick in the Comments pane (Document order, Newest first, Oldest first) is kept in `~/.config/cellix/settings.json` as `comment_sort`, so every Cellix on the machine opens with it; one already running follows the next time you open the menu, show the comments or come back to the window. A workspace's `.cellix/settings.json` can set its own.
- Each language server in Settings › Editor says how it installs here, beside its name ("npm", "brew", "GitHub"), and the whole command when pointed at. The card that offers a server says it too, with the command set as code, and what Copy Command copies.
- "Set up more agents…" at the end of Review with… opens Settings at Integrations.
- A workspace's tile has the needs-you dot while its Inbox holds a failed test run or an agent's answer to a comment.
- Each comment's card ends its head with the comment's number ("You · Clarity · #1"), as do the glance card and the review's Markdown, and "#33", "comment 33" or "Comment #33" in a comment, a reply or a terminal's output is a link: a press opens that comment as its ◆ does (a resolved one is shown, and a missing one is said), a right click has Go to Comment #33, and in a terminal it's a Ctrl+click.
- A comment card's words can be selected: drag, double-click a word, triple-click a line or Shift+click, and Ctrl+C copies them, line breaks kept. A right click on a card has Copy, Copy Comment and Copy Quote, with Open Link and Copy Link over them on a link.
- The graph in Source Control stands each branch and tag as a chip before its commit's message, in its lane's colour, as VS Code's does; a long name is cut in its middle.

### Changed
- An agent's tab is named by what it's working on: the name it gives itself, else its conversation's title, else what you first asked it, cut at a word's end, where every Claude Code tab used to read "Claude Code". Tabs that still read alike are told apart by "(2)", the tab's tip has the whole name, and Rename still wins. The Agents list names them the same way.
- Ask Agent on one comment's card sends that comment alone. The agent used to be handed every other comment that waited too, and answered them all; they now wait for your next prompt or Send.
- Install for a language server runs the first way this machine has: Homebrew where it's on the PATH, npm into `~/.local` where npm's own folder isn't yours, the project's release build fetched into `~/.local/bin` (static musl builds on Linux where the project makes them), or rustup, `go install`, `dotnet tool` or `gem --user-install`. A server only a system package gives says what it needs ("Needs … or sudo dnf install …") with Copy Command, and opening the file again looks for the server once more. Servers are found and started from `~/.local/bin`, `~/.cargo/bin`, Go's bin and `~/.dotnet/tools` even when the PATH lacks them.
- The Agents list shows only agents with a tab here, and their helpers: every row does something when pressed. Agents running in other terminals no longer show there, in counts, on the bell or on the workspace tile; they still hear about your comments.
- Tabs behind share a short row evenly: each keeps the same number of letters, three at the least, and they go to their marks only together. A first tab cut to its mark gets a little more room, and the + stands in the middle between the last tab and ⤢. Where the row is shorter still, the name in front is cut, keeping its "(2)", before ⤢ gives way, and only then do tabs go into the chevron's list.
- A button's words are centred on a capital's height, so every label of a size has one baseline, and a button in a row of words stands on their line. Every floating card keeps 24 px inside its edge on all four sides, and the cards that ask you something put their buttons at the right, the answer last.
- A line's number takes its worst problem's colour, warnings in amber, and the word where the problem starts is underlined in it, from a task's problems as well as a language server's.
- Review with… lists only agents that are installed. An idle agent's name reads as plain text, not greyed out, and a helper's name is lighter than its agent's.
- Check My Review is a quiet button, so only one button in view is filled.
- Settings' language servers stand in one column: every tag ends at one edge, a long name is cut before it, and a pointed-at row stays quiet.
- The workspaces share the status bar's row only where it still holds the status bar's words at their fullest; otherwise they have a row of their own, where New Workspace keeps its words.
- In the light theme the needs-you chip and a transcript's "failed" read at 4.5 to 1.
- A tip keeps 8 px between its words and its edge, over and under.

### Fixed
- A terminal's late answer to a question Cellix had stopped waiting for was typed into the open file as keys (`11;rgb:1010/1111/1414`). It's dropped wherever it arrives, whole or in pieces.
- Installing a language server from Settings failed on Linux: most were Homebrew installs, npm wrote to a folder only root could, and there was no terminal for sudo. A failed install now says why on its row and on the card, and both stay until you've dealt with it.
- "Spaces: 4" no longer drops off the status bar while a language server says it's fetching.
- Sticky scroll keeps a scope's header while one of its lines is the first under the headers, and Go to Line, search results, problems and definitions put their line under the pinned headers instead of behind them.
- A LaTeX drawing that never answers is stopped after a minute and the page says so, instead of "Drawing with LaTeX…" for ever; with no LaTeX installed it says that.
- A selection's buttons stand 12 px from it, beside its start, and never past what follows its paragraph, or under it where a label such as a paper's Abstract stands over it; the same for selected terminal output, ending where it ends.
- An insertion's underline stops at its last letter; a drawing's note, a picture under open source and the scrollbar beside Show Source keep their air; the emoji picker is as tall as what it finds; a pie's slices are their swatches' colours and stand out from the page in both themes; a table cut at the page's edge shows no part of a cell's words; an equation's number stands on its line; a misspelt word in a table's cell keeps its dots off the cell's line; a wide code box's scrollbar stands inside it, clear of its code.
- A reviewer's note's tint is cut flush where it wraps; Abort stands on the line of the words beside it; a submenu stands against its menu without covering its edge.
- The state dot on an agent's tab stays put when the tab comes forward, chips in a tab row are one height, a tip hides the terminal cursor under it, and a dragged tab's bar stands clear of the pane's line.
- A frame drawn after news from an agent could put the workspaces' row over the status bar: the window is fitted when news comes in, not only on a key.
- A state diagram's labelled edge to the state under it runs straight down with its label beside it, where its arrowhead stood on the label.
- A card over a picture or a drawing hides only what it covers, where the rows at its top and foot were cleared whole and cut an equation under it in half.
- A pixel of the terminal's prompt no longer shows at a tip's rounded corner, and the program in the side pane starts 8 px under the line over it.

## [0.11.0] - 2026-11-19

Agents among themselves: they can start, message and wait for each other, and you see at a glance which one is working, which finished and which needs you. Reviewing a document goes further: your comments reach the agent from a page as from code, a card shows what changed since you wrote it, an agent's suggestion is accepted where it stands, and the review comes out as Markdown. Shift+click selects across a whole document, a link can be copied, and Cellix is calmer: idle, it draws and sends nothing. The dark theme is herdr's graphite.

### Added
- `cellix agent run`, `send`, `read`, `wait`, `ls` and `stop`: an agent can start another in the side pane with a task, message it, read what it last said, and wait until it stops working. A message waits while you're halfway through typing in that agent, and is never typed into an agent that's asking you something. Between agents a message arrives marked with who sent it. `cellix agent --skill` prints how agents use them, and the Claude Code, Codex and Gemini plugins carry it as a skill.
- The first time an agent starts another in a folder, Cellix asks you: Allow, Always Allow Here, or Deny. While it asks, that agent's tab and row say it needs you.
- An agent started by another is its helper. The agent that started it hears when it needs you, fails or ends, can wait for all of its helpers, and takes them with it when it ends. A helper has no tab of its own: it stands under its agent in the Agents list with its own mark (a helper asking you something brings its agent up to Needs you), and a click there opens it live over the pane (peek), with Keep as Tab.
- Ctrl+click an agent's name in a terminal's text to peek at it.
- A right click on a link, in a comment or a reply, on a page, in code or in a terminal's output, has Open Link and Copy Link. Copy Link takes the link's real address (a Markdown link's target, not its words) to your clipboard, over SSH too. A link to a file has Open File and Copy Path.
- Shift+click selects from your last click to here, on any page (Markdown, LaTeX, a notebook, a plan, a transcript, a CSV), in code and in a terminal's output, however far you scrolled in between. Another Shift+click moves the end. Cellix asks the terminal for Shift+click, which Ghostty and xterm otherwise keep for their own selection.
- Dragging a selection past the top or bottom of a pane scrolls it, faster the further past you hold, and turning the wheel while dragging scrolls with the selection following.
- A comment waiting for an agent says on its card how it gets there: with your next prompt to Claude Code, Codex or Gemini, or with Ask Agent. "Send N to Claude" in the Comments pane sends everything waiting in one message.
- An agent can say it addressed a comment, with `cellix reply <id> --done "…"`: the card says "Addressed by Claude" with Resolve and Not Done, and Resolve N addressed settles them together. You resolve, not the agent.
- When the words you commented on change, the card keeps what you quoted and shows, a word at a time, what changed since; if they're gone, it says so.
- Comments and replies show when they were made. A press on a kind's pill in the Comments pane shows only that kind; you pick a comment's kind from chips as you write it; and you can reply on an agent's suggestion without keeping it.
- Next Comment, Previous Comment and Check My Review are in the palette, and a press on a line's ◆ in code opens its comment. In a narrow pane cards stay short until one is lit.
- A tracked change on a page (Markdown's CriticMarkup, LaTeX's `changes` package) has Accept and Reject chips beside it when the caret or the pointer is on it. The Comments pane counts the suggestions and has Accept All, Reject All and Next.
- Accept Rewrite takes an agent's rewrite in one step over every line you commented on, as one edit you can undo.
- Comments: Copy Review as Markdown and Save Review as Markdown… (in the palette, and on a right click on the Comments tab) write the whole review out to share: each file's comments by kind, with their quotes, your words and every reply. Saving writes `review.md` into the project and opens it.
- With the Comments pane shut, resting the pointer on commented words on a page shows the comment on a card under them, with its last reply; a press on the card opens it in Comments.
- Review with… (in Review, and the palette's Agent: Review Changes with…) starts an agent on your changes as a reviewer. What it finds shows under the lines it's about, with Keep and Dismiss; a kept one becomes your comment.
- + after the side pane's tabs drops a menu: Terminal, each agent you have (keys 1–9), and roles. A role is a prompt file in `.cellix/roles` or `~/.config/cellix/roles`; Reviewer and Tester come built in.
- New Worktree… (on that menu and in the palette) makes a branch of its own for an agent, beside the project, opens it as a workspace and starts the agent in it. A worktree's row in the Agents list has Remove Worktree…, which never deletes the branch.
- A button at the end of the views hides the sidebar, and the same mark at the start of the tabs brings it back. Ctrl+B still does both.
- A spinner where something is working: on an agent's tab and its row in the Agents list, on a shell's tab while a command runs, and where Cellix itself waits (a language server indexing, a search, a push or pull, an install). Settings › Appearance › Motion stills it, and inside Claude Code's pane, where each turn would cost a new picture, it stands still.
- Any program in the side pane can say how it is with one line, the open OSC 7501 status sequence (`printf '\e]7501;state=blocked:app=my-agent\e\\'`), and shows as an agent does: working, needs you, done.
- OpenCode, GitHub Copilot CLI and Cursor's agent CLI connect as Claude Code, Codex and Gemini do: `cellix setup opencode|copilot|cursor` (and `--remove`). Cursor's agent has no hook for asking you something, so it never shows as needing you.
- `CELLIX_PROF=1` writes a line a second of what Cellix's loop did, and `harness/x perf` measures it against the last release.

### Changed
- The dark theme is herdr's graphite: near-black greys, herdr's softer blue, and its colours for working, needs you and done. The frame still takes your terminal's background, so on a terminal whose background isn't #101114 every surface keeps graphite's steps from that colour instead. The light theme is unchanged.
- An agent's tab has its mark, its own name (from the agent's title, or the one you give it with Rename), its context, and what it's doing: a spinner while it works, a dot when it needs you or finished while you were elsewhere. In a narrow pane a tab keeps its mark and its state.
- A shell's tab is named after the program running in it, with a spinner once it's run a second.
- The Agents list stands by what needs you: Needs you, Done, Working and Idle, each with how long since it changed.
- The marks for agents are Cellix's own: a burst for Claude Code, a hexagon for Codex, a star for Gemini, a prompt for a shell.
- The mouse wheel over a row of tabs that don't all fit moves it sideways.
- Idle, Cellix draws and sends nothing, and wakes only when something is due (twice a second, where it looked twenty times); it used to lay the window out and send a little twice a second, which over SSH woke tmux and your terminal each time. A program printing in a tab you can't see no longer redraws the window. Output on screen is drawn as it comes, at most once a frame, and what you type in the side pane is echoed at once: about a frame per key, where it was two or three.
- In Ghostty on the same machine, pictures go as files Ghostty reads, about a twentieth of the bytes. `CELLIX_TILE_FILES=0` turns it off.
- On a terminal without pictures, the cursor is hidden while a frame is written, so it doesn't run across the screen.
- The narrowest sidebar is 23 columns, to hold every view beside its button.
- In the dark theme, a picked row is tinted with the accent, as in the light one, and plain hovering stays grey; Find's other matches are stronger and the one you're on has a ring of its own.
- Every action that isn't the main one is one quiet button with a hover you can see, and a row of choices (in Settings, in a dialog) is one track.
- Every menu has the same half row over and under its rows, and hangs 8 px under the line it drops from. Every menu is one colour, over a card too; a submenu's first row is level with the row that opened it; Comments' order menu drops from its button; and menus, palettes and tips stand clear of the lines round a file.
- Every tab in the side pane has a mark, the Inbox, Comments, Preview, Problems and Log tabs too, and a program that names itself (`app=deploy`) names its tab. In a narrow pane the tabs behind the one in front are cut to their marks before the + after them goes, and their names come back as room allows. Editor, Task, Settings and side pane tabs share one shape: the same room before the mark, before the × and after it. The workspace tiles, the workspace picker and peek use the tabs' marks, and Cursor's agent has a mark of its own.
- A selection on a page reads as one shape: its lines touch, it runs under inline code and highlights, a list's bullets and numbers and a paper's section numbers are inside it, and a table's cells taken whole are filled from line to line. The buttons for a selection stand over its first line (over its paragraph or table when it starts inside one), clear of the words.
- Dialogs and cards have even room round them and before their buttons, and a box (the new file prompt, the branch chip, peek, Show Source, a button on a row) holds its words in its middle.
- A comment card has the same room on every side and starts at the pane's text edge, as the Agents list does. An agent's rewrite stands in a box of its own over quiet buttons, a reply sits under a hairline, and where Edit and Delete don't fit, ⋯ holds them. An agent's suggestion is a card with a dashed edge; the accent is the lit card's. Buttons on cards are named as in the palette: Ask Agent, Check My Review, Not Done.
- A kind's pill in the Comments pane is an outline, and the one you picked is filled, with × to show every kind again; the head says "Evidence · 1 of 4". An empty list with suggestions in the text says how many and that Next goes to each, and a long list has a scrollbar.
- What an agent took out is drawn in one colour for removed words everywhere: on a card's "Words gone" and in what changed.
- The Task page's divider is one line and its step control stands centred between its arrows.
- Nothing stands within 8 px of a line: the Find bar over a terminal, Show Source, tooltips, a tab's menu, the header chips in the docked pane, the conflict header's buttons.

### Fixed
- Quitting Cellix ended it with a crash: what came in with the quit (the release of the click on Stop and Quit, say) went to the workspace that had just closed. Your work was saved first, and the message went with the screen, so it went unseen, but Cellix ended with code 101. It ends with 0.
- Ctrl+click on a web address in a terminal's output looked for a file of that name. It opens the address.
- A selection in a terminal's output stayed on the same screen rows as the output scrolled. It stays on its words.
- A selected formula on a page wasn't drawn selected, and a paper's selected words were counted by Markdown's rules ("75 of 58 words").
- Letting go of a drag over the status bar left the selection stuck.
- Send Comments to Agent sent only comments on code: on a page it said there were none. It sends a document's comments too, and suggestions you kept.
- Inside Claude Code, the count of comments waiting and `/cellix-send` left out a page's comments and the suggestions you kept: with only those waiting, `/cellix-send` said none were. They count and send them now, through `cellix comments --waiting`, which lists everything no agent has had yet.
- A comment on words across lines held only the first line: Apply replaced that line with the whole rewrite, and only it was tinted. A comment holds the whole selection.
- When an agent reworded commented words, the card showed the new words as if you'd commented on them.
- Check My Review sent your comments to the agent twice; "Waiting for…" could name an agent other than the one asked; and the coverage strip counted suggestions you hadn't kept.
- In a paper, a `\replaced` whose words ran onto another line showed a stray brace and lost its new words on the page.
- With two agents reporting at once, a workspace's tile could say "done" while one of its tabs needed you. The tile, the Agents badge and the status bar count what every tab shows.
- A rule across a page was drawn in two tones; it's one hairline. A reviewer's note beside a line stood against the text in a box of its own; it stands apart, with the comment's mark and tint. A one-line preamble said "1 lines".
- A task's box on a page was a wide rectangle with its words against it. It's square, with room before the words.
- `->` in a code snippet written in the interface's font showed as an arrow. It shows as typed.
- A long path is cut at its start (`~/…/parent/name`), so its name stays; cut rows in Compare with and in search results end in "…" clear of their band.
- An install card could run out of the side pane, and Find over a list left an empty slot in its box and a stray line under the pane.
- A message in the status bar was cut short though the bar had room for it, and the word count said "1 words".
- The Git graph could put the branch you have checked out in its second lane when commits were made in the same second. Its first lane is always the checked-out branch's.
- A terminal's text ran to within a few pixels of its pane's right edge.
- The same file listed twice in Agent Context showed as picked twice.
- A large paste into a program that wasn't reading (a shell running a long command) held up all of Cellix until it read. Writes to programs wait their turn now, and a viewer that stops reading holds up neither the program nor anyone else watching it.
- A program that ended in the middle of a screen update left its pane frozen. The update ends after 150 ms.
- Moving the pointer steadily kept Cellix from noticing a file changed on disk.
- Turning smooth scrolling back on over SSH lost the slower pace scrolling keeps there.
- While an agent needed you, the file's details at the end of the status bar turned the colour that says so.
- Tests started by `harness/x` no longer leave sessions in your cache, or programs running after them.

## [0.10.2] - 2026-11-17

The new look, tightened after a first day in a real window: words in the middle of what holds them, less left over at the foot, and one measure for cards and buttons on Airy rows.

### Changed
- On Airy rows, words stand in the middle of what holds them: a text box, a button, a workspace's chip. They were raised, as they have to be on the terminal's own line to keep a tail off a box's edge, and on a taller row that put them plainly high.
- A workspace's chip, and a pill in the comments pane, is taller on Airy rows, with room under a tail.
- A card (the offer to install a language's support, the notice about logout, a stopped session) is closer round its words on Airy rows: a quarter of a row over its title and under its buttons, and no empty row between its words and its buttons.
- The bell and the power button at the foot are the size of the branch's mark beside them on Airy rows. They were two thirds of it.
- The bar at the foot stands in the middle of the space under the file, and there's less of that space. A row's height is fitted to your window, a pixel or two either side of what Row height asks, so the window's last pixels aren't all left under the bar: up to a whole row of them were.
- Where the workspaces have a row of their own under the status bar (a narrow window, or many workspaces), the two rows stand evenly in the space under the file: as much over the status bar as between the two and under the workspaces. Only the lower row had been moved down, and all of the space lay between them.
- A button at the end of a pointed row stands inside the row's highlight on Airy rows, with the highlight showing over and under it: Ask Agent on a problem, Install on a language server in Settings. It was exactly as tall as the highlight, and the two read as one shape.
- There's air between the views at the top of the sidebar and the heading under them (the folder's name and branch, OUTLINE, SOURCE CONTROL): as much over the heading as under it. It stood straight under the views' line.

### Fixed
- What the Outline says when there's nothing to list ran to the sidebar's edge and was cut there. It wraps, with room at the edge.
- What's under the pointer in the bar at the foot has the same room each side of it. The count of problems had its chip start on the mark's own edge and run well past the number, and was the one thing in the bar set at full size.
- Ask Agent on a row of the Problems tab stood in a box taller than the row's highlight.
- On the terminal's own row height, a sliver of the branch's mark showed over the bar at the foot.
- A tooltip over the bar at the foot had part of its shadow drawn apart from it, lower down. On Airy rows it stands at the top of its row, with all of its shadow under it.
- A problem's message too long for its row was cut at whatever letter came last. It ends in an ellipsis, clear of Ask Agent on a pointed row.

## [0.10.1] - 2026-11-16

### Fixed
- After a dropped SSH connection, `cellix` at home offered one workspace of several, though each of the others carried on as it was once its folder was opened by hand. A workspace was only noted as open while Cellix was leaving, and a Cellix cut off before it finished, or killed, never got that far: the next one found only the workspaces with something still running in them. A workspace is noted as open from the moment it's opened, until its tile is closed. `cellix ls` lists the workspaces a running Cellix has open as well.

## [0.10.0] - 2026-11-16

A new look: more air, sheets on the terminal's own colour, and less chrome. Nothing about how Cellix is used changes but where three things are: the views, the workspaces, and Quit.

### Added
- Row height, under Settings › Appearance: Airy, Comfortable, or the Terminal's. In Ghostty and kitty a row of Cellix is no longer a line of your terminal. Cellix lays out rows of its own, 1.4 times the line unless you choose otherwise, so everything has room round it while words and icons stay the sizes they were. Your terminal's settings aren't touched, and it holds over SSH. Under tmux or Zellij, inside Claude Code's pane and on a terminal without pictures a row stays the terminal's line. `row_height` in settings is `airy`, `comfortable` or `terminal`. On rows of its own the wheel moves a row at a time.
- A file's icon says what kind it is: marks of their own for Rust, Python, Markdown, git's files, JSON, configs and other code, and a page for the rest, each in its kind's colour. Folders are filled. They're in the tree, Quick Open, Source Control and on a comment's place.
- A file's tab has that icon before its name.
- The tree has a line down from each open folder, so what's inside a long one is plainly its own.
- A page of Settings with more on it than the window holds has a thumb at its edge, Appearance and Editor's list of language servers.

### Changed
- The file and the side pane are sheets on the frame, with round corners and a column of the frame between them. The frame is your terminal's own colour: the sidebar, the views and the bar at the foot. There were three surfaces, each ruled off from the next.
- The views (Explorer, Search, Outline, Source Control, Agent Context, and Settings at the end) run across the top of the sidebar, level with the tabs, with a line under the one in front. The rail down the left edge is gone, and the file has its five columns. With the sidebar closed the views go with it, and a button at the start of the tabs brings both back. On a terminal without pictures the rail stays.
- One bar at the foot. The workspaces lead the status bar's own row, the one in front in the accent, then the branch and what was last done, and at the far end the file's details, the machine's name and the bell. A window gets a row back. Where the two don't fit, in a narrow window or with many workspaces, the workspaces keep a row of their own under the status bar, as before.
- Quit is the power button at the far end of the bar at the foot, after the bell. It was an × at the top right, in the side pane's tab row, where it read as closing the pane or the workspace. Ctrl+Q quits as it did, and the first screen has the button in the same place.
- The tab in front, a file's or the side pane's, is marked by a line under it, and a line runs under the views, the file's tabs and the side pane's tabs alike.
- The tree has a column for its chevrons, so an open folder's no longer touches its icon, and names start a column later.
- The icons at the top right end a column short of the window's edge.
- A message in the bar at the foot that's too long for its room takes the room of the file's details, and of the cursor's place if it needs that too, so its end isn't cut off where a shorter bar would have held it. They're back at the next key, when the message goes.

## [0.9.2] - 2026-11-16

### Changed
- Words and icons are larger: the sizes VS Code has. In a terminal set to 14 pt, words are 13 pt where they were 11, beside code at 14. An icon beside a name is 16 pt where it was 13, the icons at the top right are 13 pt where they were 10, and the rail's are 24 pt where they were 15, on a rail one column wider with two rows to an icon. A page's words grew with the rest. Code keeps the terminal's own size. Words a sixth wider mean a long name in the sidebar is cut a few letters sooner.
- What's one row tall grew to hold those words: text boxes, the band behind a picked row in a palette or a menu, the workspace chips, the pills in the comments pane. In a text box the words stand a little higher, so the tail of a "g" keeps off its lower edge.
- A box, a pill or a card with a line round it is drawn on whole pixels, so its line is as sharp on top as at its sides.
- What explains a setting is in small words, as the design has it, which lets the longest of them fit a window of 120 columns.
- The row of emoji offered for a name keeps "Tab" at its end, the key that takes the first of them, and gives up its last name when the pane is narrow. It gave up the key.
- A check in Agent Context has three rows where it had two, which holds "never in AGENTS.md" and "nothing is loaded there" at the larger words.

### Fixed
- The side pane couldn't be given the whole window, or sized by dragging, where Cellix has little room: inside Claude Code, which gives it at most 45% of the window, or in any window under about 110 columns. The ⤢ after the pane's tabs gave way when the row was short, which a pane 40 columns wide always is; it keeps its place now, and the tabs' names are cut a little sooner for it. The line between the file and the pane was held to the widths the pane opens at, which left it a few columns to move in; dragged, it goes on until either side has 24 columns.
- A formula in a line of a page that stands taller than the line, a fraction of sums, lay over the words of the line under it. The line keeps an empty row under it now.
- A name in Agent Context that fitted its row lost the end of its last letter, "docs/STYLE.mc".
- The Timeline's heading was cut with "…" though the whole name fitted.
- The card that offers to install a language's server, "Install Terraform support?", had its title on its top edge and its buttons on its bottom one. It's the same kind of card as the logout notice now: half a row clear over the title and under the buttons, and a row between its words and its buttons. A tool with a long name gets a second line, where its sentence was cut at the card's edge on a terminal without pictures. While it installs the card keeps its size. Its middle button reads Not Now, as the logout notice's does.
- A button that isn't the main one, on one of those cards or in a dialog, changes under the pointer: lighter in the dark theme, deeper in the light one. It took a colour a level or two from the one it rests in, so nothing seemed to happen.
- A card in the window's corner that lay over the side pane had a strip of the file's colour above it and below it. Its round corners show what's under them.

## [0.9.1] - 2026-11-15

### Changed
- The Keyboard page in Settings lists the commands under their categories: each category is a heading, with its commands under it by name alone, and the one you've scrolled into stays at the top of the list. Every row used to carry its category, Agent: Ask Agent, which on a terminal without pictures left 19 of the 138 shortened in a 120-column window; one is now. What the filter finds keeps its whole title.

### Removed
- "Agent: Show Agents" is gone from the command palette and the Keyboard page. It opened or closed the side pane, which "View: Toggle Side Pane" does, and stood beside "Agent: List Agents" with nothing to tell the two apart. Keys set for it in settings still run it.

## [0.9.0] - 2026-11-15

### Changed
- The folder finder (+ New Workspace) says what its keys do while you type: "Tab goes into it · Enter opens it" at the end of the field, with a folder picked in the list. Tab already went into the picked folder to carry on with the ones inside it, but only the hint in the empty field said so, and that goes with the first letter typed.
- Every command has its category before its name, as VS Code's have: `Git: Stash Changes`, `View: Toggle Sidebar`, `Agent: Ask Agent`. The command palette lists them by that, so a category's commands stand together, and the Keyboard page in Settings names them the same way. Type a name as before, or a category to see what it holds: `git` lists Git's commands and `git hist` finds Show Git History. Keys set in `settings.json` under a command's name alone still work.
- Commands that match what you typed equally well stay in the palette's order, so a category's stay together: `op` lists Agent's three Opens, then File's, Preferences' and Workspace's. A name of sixteen letters or more used to drop below shorter ones.
- The Keyboard page in Settings gives a command's name half the page, where it had two fifths, since the name now has its category before it; one that still doesn't fit ends in an ellipsis. It used to be cut where the column ended.
- The command palette lists the commands that have something to act on now, as VS Code's does, where it listed all of them: Abort Merge with nothing being merged, six ways to settle a conflict in a file with none, Run Cell on a Rust file. What a file needs is there with a file in front, and by its kind: Format, Track Changes and Export to PDF on Markdown and papers, Build PDF on a paper, the notebook's commands on a notebook, Fold and Toggle Word Wrap on code, Go to Definition and the like where a language server runs. The merge conflict commands are there in a file that has conflicts, Abort Merge while a merge or rebase is under way, the stash commands that need a stash when there is one, Git's commands in a repository, Next Workspace with more than one open, Next Tab with more than one tab, Go Back with somewhere to go back to, and an agent's plan and proposed change while one waits. A command that isn't listed still runs by its keys, and says what's missing as before.

## [0.8.0] - 2026-11-15

### Added
- Paste a path into Quick Open (Ctrl+P) and Enter goes there. It's read the way it was copied: with a line after it (`src/app.rs:120`, `src/app.rs:120:8`, `app.rs#L120`, `app.rs(120,8)`), from the top of the disk or from `~`, between quotes, backticks or brackets, as a `file://` link, as an agent's `@src/app.rs`, as a diff's `b/src/app.rs`, with the rest of a compiler's or a search's line after it, or in the middle of a sentence. A file the path names is the first row even when the list wouldn't have it: one `.gitignore` leaves out, one outside the folder, or one the walk of a big folder hasn't reached yet. Typing a place works the same, so `app:120` opens the file you'd have picked at line 120, and `:120` alone goes to that line of the file in view.
- Quick Open lists the files you last looked at first, under "Recently opened", with the one before this at the top: Ctrl+P and Enter goes back to it, and again comes back. The folder's other files follow under "Files". It listed the folder in name order, whatever you'd been working on.
- `>` in Quick Open lists the commands, as it does in VS Code, and deleting it lists the files again. The hint in the empty field names what it takes: `:line`, `@`, `#` and `>`.
- Ctrl+V pastes into Quick Open, the command palette, a prompt and the Find bar. It did nothing there.
- What you type in Quick Open or the command palette is edited like any text: Left, Right, Home and End move the caret, Option or Ctrl with them moves by word, Delete and Option+Backspace work, and a click puts the caret at the letter clicked. Only letters and Backspace did anything before, at the end. A query longer than the box shows the part the caret is in.
- Ctrl+P opens Quick Open while the keyboard is in the side pane's agent or terminal, as Ctrl+Shift+P opens the commands from there. It went to the program in the pane. Pick a file and the keyboard goes to it.

### Changed
- The command palette lists the commands you last ran from it first, under "Recently used", the last at the top, so Ctrl+Shift+P and Enter runs it again. Every other command follows by name. They were in the order they'd been added to Cellix, Save first and Quit last. The recent ones are kept for the folder between runs.
- A file in Quick Open is its icon, its name, and then its folder, quieter, as VS Code lists one. It was the whole path as one run of words. The letters you typed are picked out in the row, in a file's name or folder and in a command's name, and they're looked for in the name before the folders. When a line follows the name, the picked row says where it will open, "line 120". Open Recent, the folder finder and the picture lists have icons too.
- Quick Open (Ctrl+P), the command palette (Ctrl+Shift+P) and every list like them have a box around what you type, as the Find bar has. The words stood nearer the panel's top than the line under them. The box is in the middle of its space now: the air above it, between it and the list, and under the last row is the same. What you type starts where the rows' words start: after the search icon in a list of files or symbols, whose rows have icons, and with no icon in the commands and the other plain lists. The picked row's band is the one menus have, a file's folder stays quieter than its name on it, and a list with nothing in it says "No matches" in place of closing up. In the light theme the box is a step darker than the white panel it's in.

### Fixed
- A click on a palette's own field, or on a group's name in its list, closed the palette. Only a click outside it does.
- A list in Quick Open, the command palette or Go to Symbol showed its first twelve rows and never moved: the arrows could pick a row past them that wasn't on screen, and the wheel did nothing. The list follows the picked row, Page Up and Page Down move a screen of it, the wheel scrolls it, and a thumb at its edge shows there's more and where you are in it.
- A paste while Quick Open or a prompt was open went into the commit message or the comment being written under it, when one of those had the keyboard before. The list or box on top takes it.
- A long path in Quick Open was cut at its end, where the file's name is. The name is whole now, and a folder too long for the row loses its middle.
- A command with a long name ran under its keys at the row's end. Its words stop short of them.
- On a terminal without pictures the picked row of Quick Open or the command palette looked like every other row. It has the picked colour behind it there too.

## [0.7.1] - 2026-11-14

### Changed
- The Comments tab's order and its resolved comments each have a button with a chevron, where there were plain words. **Show N resolved** now stays where it is when you click it: it stands after the comments still open and the resolved ones unfold under it, so the same click folds them away again. They used to be mixed in among the open ones, with the button at the very end of the list.
- Click words that have a comment while the side pane is open on another tab, an agent or the Preview say, and the Comments tab comes forward with that comment lit and in view. The tab you were on keeps its place in the row. A pane that's closed stays closed.

### Fixed
- A long list of comments froze the window for a while after the Comments tab was scrolled. Every turn of the wheel laid the whole list out again, as did every click and every frame, and a trackpad goes on sending turns after the list has stopped, so the window answered nothing until they had all been gone through. Past about 20,000 words of comments and answers each layout also measured all the text from scratch: 0.7 s a turn for 300 comments. The list is laid out once, when something in it changes, and a turn now takes under a millisecond.
- With every comment resolved, the "Show resolved" button was drawn on top of the hint under "No open comments.", and with the resolved ones showing, the first of them was. The hint has a row of its own.

## [0.7.0] - 2026-11-14

### Added
- Click text that has a comment and its card is lit in the Comments tab, which scrolls to it. Click a comment's card and its words are selected in the file, with the keyboard there.
- Alt+A asks the agent about what's selected, as the Ask Agent button does. The Comment and Ask Agent buttons by a selection show their keys in brackets, "Comment (Alt+C)" and "Ask Agent (Alt+A)", or whichever keys you've set.
- The Comments tab can list in the document's order, newest first or oldest first. The order is on a row under the kinds; click it to change it.
- A link in a comment or a reply is underlined in the accent colour, and a click opens it: in the side pane's browser where there is one, in your own browser otherwise.
- Emoji in comments. Type a name between colons, as on GitHub, and it becomes its emoji when you type the second colon: `:+1:` is 👍 and `:100:` is 💯. Part of a name, such as `:roc`, lists the emoji that fit under what you're writing: Tab takes the first, a click any of them. The eight you used last stand under a comment as you write it, a click each, and the face after them opens every emoji, searched by name. Emoji keep their colours where Cellix draws the text itself, and one press of Backspace takes a whole one. They're drawn in your machine's own emoji font, and where it has none, as a server over SSH rarely does, in Twemoji, which is now in the binary (about 1.5 MB). `CELLIX_EMOJI=built-in` uses Twemoji everywhere.
- Pictures in comments. While you write a comment or a reply, paste a picture, drop its file on the window, press Ctrl+V with one on the clipboard, or use the picture button under your words to take one from the project or the clipboard. It's kept in the project under `.cellix/pasted`, out of git, and the comment names it by its path, so the agent can open it. On the card the picture stands under your words, and a click opens it in the Preview. A terminal without pictures shows its name as a link that opens it.

### Changed
- A comment being written stands in a box, with the emoji and picture buttons inside it and two buttons under it: one that sends it, named for what that does (Comment, Reply, Save or Ask agent), and Cancel. Enter and Esc still do the same. While you answer or change a comment, those two take the place of its own buttons.

### Fixed
- A comment's card that ran past the bottom of the Comments pane was painted over the status bar under it. The pane's cards stay inside the pane.
- After the window had changed size, a click could land three or four lines above the pointer, low in the window, until another resize happened to put it right. Cellix guessed the height of a row from the window's size, which is off in terminals whose window is taller than its rows. It now asks the terminal for the exact size again after any resize.

## [0.6.8] - 2026-11-13

### Changed
- Over SSH, dragging the side pane's edge moves a line that follows the pointer, and the file and the pane resize once, when you let go. Resizing at every step sent the whole window again each time, so the edge jumped after the pointer. Without SSH the two sides still follow as you drag, and the edge is drawn in the accent colour while you hold it.

## [0.6.7] - 2026-11-13

### Fixed
- A side pane hidden while it filled the window came back at its usual width. It comes back filling the window, as it was.

## [0.6.6] - 2026-11-13

### Added
- Settings can be searched. A box at the top of the page looks through every page at once: the settings and commands that fit are listed together, each with its page's name, and each page in the list at the left shows how many it has. Before, only the Keyboard page could be searched.
- Find works in Review and on the Task page. Ctrl+F there looks through every change Review shows, or the task's timeline and the step beside it, marks what it finds and scrolls to it. In Review it used to open the project's Search, which is still Ctrl+Shift+F.
- Find works in the side pane's lists too. Click in Comments, the Inbox, Problems, Agents or a build's log and press Ctrl+F: it looks through everything the list holds, marks what it finds, and Enter scrolls to the next. A click on a file takes Find back to the file.
- Find works in the side pane. With the keyboard in a terminal's tab, Ctrl+F looks through everything the terminal has printed, its scrollback included: matches are marked, Enter and Shift+Enter step through them, and new output is searched as it arrives. In the tab of an agent that keeps its own screen, such as Claude Code, it opens the agent's transcript and searches that, which is the whole chat.

### Fixed
- On a merge conflict, the count of conflicts and the words on Compare, Both and Current were hard to read on the bar's tint. They read clearly now.
- What a stopped terminal last printed was dimmed too far to read.
- In the light theme a line stands between the sidebar and the file, which on a white terminal were almost one colour.
- A line of an integration's card in Settings was cut mid-word at its button. It ends in an ellipsis.
- A stopped terminal's pane showed three shades behind its card. It's one colour.
- A hidden side pane leaves a button in the corner, where the one that hides it stands, which shows it again as it was. Before, it came back only through the icon of a view.
- The first screen, where Cellix lists the workspaces that are open, had no way out: no button, and no key but the ones that pick. It now has Quit beside Open and the × in its corner, and Ctrl+Q works there. Quitting from it leaves every workspace as it is.

### Changed
- The Task page is a tab among the files', named "Task ·" and the task. It stays in the strip while you look at a file, a click brings it back where you left it, and its × closes it. Before, it took the file's place with no tab, and nothing showed how to get back to it.
- One look for the whole app, from the end-to-end design. Tabs are one shape for files and for the side pane: the strip is the frame's colour, and the tab in front takes the colour of what's under it with the accent's line on top. The side pane is one colour whatever it shows, a terminal included. The dark theme takes Catppuccin Mocha's colours for code and for added, changed and removed, and a slightly bluer text. The light theme keeps Latte's surfaces, with text and code colours deepened so each reads at 4.5 to 1.
- More room, and the same room everywhere. Every button is sized by one rule: its words keep a column and a half either side, and buttons side by side stand two columns apart. Before, a dialog, a comment, Review and the Task page each sized theirs differently. Menus, the command palette and prompts set their text two columns in, as dialogs did. The Find bar and prompts keep clear air around their boxes. Section headings are bold in every panel.
- Buttons are a little taller in their row, so their words have room above and below.
- Commit in Source Control is as wide as its words, not the whole sidebar, with Sync beside it. The buttons on a merge conflict, Abort, and the ones in Settings are sized the same way.
- In Settings a language server that isn't installed says Install in plain words, and shows a button when you point at its row.
- The workspace tiles, the branch beside the sidebar's title, the keys in Settings and the sidebar's Search boxes have more room. The Problems list starts a row under its tab, as the other lists do.
- Comments stand on raised cards that start a column from the pane's edge. Edit and Delete are plain words at the card's far end, apart from Reply, Ask agent and Resolve. The count and the kinds line up with the pane's text edge.
- In the Problems tab, Ask Agent is an ordinary button on the row under the pointer.
- With no file open, the Comments tab puts each file's comments under a heading with the file's name and how many there are. A click on a heading opens the file. Before, the cards didn't say which file they were on.
- The Comment and Ask Agent buttons by a selection in a terminal no longer cover its output. They stand on the row above the selection when that row's text ends before them, on the row below otherwise, and after the end of the selection's last row when neither has room.
- In the Agents panel a worktree's row says Review under the pointer, since that's what a click opens. The list of what can start is headed Start, with the terminal set apart from the agents.

## [0.6.5] - 2026-11-10

### Added
- A page keeps to a reading width. Its text is set to 88 columns at most, about 140 characters a line, and in a window wider than that the page stands in the middle. Tables and code keep to it too. Reading width under Settings › Editor, or `reading_width: false`, gives pages the whole pane back. CSV and TSV sheets always use the whole pane.
- A table with more columns than fit, and a long line in a block of code, scroll sideways on a page: tip the wheel across, or hold Shift and turn it, with the pointer over the block. Each has a thin scrollbar of its own, and the rest of the page stays put.
- The command palette shows the keys each command has now, including ones set under Settings › Keyboard.

### Changed
- Tables in Markdown and LaTeX keep to the page. Columns share its width and a long cell wraps onto rows of its own, instead of the table running on over the side pane. Ordinary words and numbers stay whole; a long link breaks after a slash.
- A narrow side pane keeps every tab in its row: the one in front whole, the others cut short with a "…". Hover one for its name, or click it to bring it forward. Before, only the tab in front showed. A pane too narrow even for that still lists its tabs under a ⌄.
- Every list in the side pane (Agents, Comments, Inbox, Problems, the build log) scrolls the same way, to its end and no further. The Agents list didn't scroll at all.
- The Agents panel lists Start an Agent above the worktrees, so a long list of worktrees can't push it out of view.
- The palette puts commands with a word that starts with what you typed first: "op" finds Open Folder before Pop Stash.
- Cellix does less while nothing is happening: it stops copying unsaved files twice a second to see whether they changed, asks git for committed text only when HEAD or the open files change, and reads a quiet terminal or agent 25 times a second rather than 125.

### Fixed
- Clicking a comment in the Comments pane with no file open now opens its file at the comment.
- A Cellix whose terminal went away without a hang-up kept running at full CPU. It now ends.
- A session host whose socket was gone kept its program running where nothing could reach it. It now ends with its program.
- A turn's checkpoint could still be lost when several agents prompted at the same moment.

## [0.6.4] - 2026-11-10

### Added
- Paste a picture from your own machine into Cellix over SSH, in Ghostty 1.4 or kitty 0.44 and later, outside tmux and Zellij. Cellix asks the terminal for it with Cmd+V, saves it in `.cellix/pasted` and pastes its path; on a Markdown page it goes into `images/`. `CELLIX_PASTE_EVENTS=0` turns it off.

### Changed
- The side pane's width, its height under the file and full screen come back next time.
- A pane that takes the window also takes the keyboard when it shows a session or the Preview.
- An agent's tab closes when its session ends. One that ends within 5 seconds of starting stays, to show why.
- A reopened session starts on the pane tab that was in front, not on Terminal.
- The status bar's bell has air above it, and selected icons have air inside their highlight.

## [0.6.3] - 2026-11-09

### Added
- Edit and Delete on your own comments: Edit changes the text in place, Delete asks once.

### Changed
- Review Changes opens beside Source Control, which stays on the left, with its own list of files, turns and tests. An × after its title, or Esc, closes it. The ± is gone from the top right, where every icon now opens the side pane. Where Review takes Source Control's place in a narrow window, Source Control's icon goes back to it.
- Review's cards have air around their header and buttons, Accept as far in from the right as the title is from the left, and Reject in the secondary button style used elsewhere.
- The workspaces bar has room under it at the window's edge.

### Fixed
- A terminal test that read the workspaces bar before it was drawn.

## [0.6.2] - 2026-11-09

### Changed
- The light theme sets its frame on the terminal's background, as the dark theme does, so a light terminal's window padding no longer shows as a paler strip beside the activity bar. On a Latte terminal the sidebar and editor are a shade paler than Latte. Settings' theme cards show the theme as it sits on your terminal.

### Fixed
- Menu highlights, text boxes, the toolbar's active button and code blocks keep their contrast on the paler light surfaces.
- Two agents taking checkpoints at once on a busy machine could still lose one.

## [0.6.1] - 2026-11-09

A review from the side of someone building on coding agents, of how Cellix talks to them and what
it reads from them, and the polish left from 0.6.0. There's no Windows build of this release:
Windows builds and CI are paused while no one tests there.

### Fixed
- The context meter took a 200k window for every Claude model, so Opus 5.5 at 170k read 85% and "compacts soon". Every current Claude model has a million; only Claude 4.5 and older have 200k.
- Control characters in an agent's output, a transcript or a file reached the terminal, where an escape could set its title or write the clipboard. They show as symbols such as ␛.
- Text Cellix types into an agent, from a file or a terminal, could end the paste early and arrive as keys, which in Claude Code can run a shell command. Control characters are dropped from it.
- Quoted code or output in a comment could close its quotes and read as your instruction to the agent. It's quoted so it can't.
- An agent could reply to a comment as "You".
- On a shared machine, another user could make Cellix's sockets folder first and answer your agents' hooks. A folder that isn't yours and private is refused.
- A plan path from Gemini CLI was read and written without a check, so any file could be named; an edited Claude Code plan now also reaches its own plan file.
- A failed test run in Codex or Gemini CLI could show as passed.
- After an interrupt or an API error an agent stayed "working", and an answered question still counted as needing you. The Claude Code plugin now hooks `StopFailure`.
- A second agent's plan replaced the first one waiting; it now waits its turn. Gemini CLI's news reaches its tab.
- Two agents prompting at once in one checkout could overwrite each other's turn checkpoint.
- An agent run by another, such as `claude -p` from its shell, took over the tab's session to resume.
- Agent Context follows Claude Code's current rules: AGENTS.md when there's no CLAUDE.md, rules in subfolders and for some paths, memory found per repository and cut at 25 KB, imports four hops deep. It no longer hangs on a long AGENTS.md for Codex, and every part of its bar shows at a million tokens.
- A compaction summary showed as your prompt, and the meter stayed red with the context from before it.
- On the Task page every repeated prompt such as "continue" showed the first one's context.
- Undo Turn says when it also takes another agent's later turns.
- One torn line of the tasks log hid every task.
- An older `cellix` on the PATH rolled the Claude Code plugin back every session.
- Code blocks close only on a fence as long as the one that opened them, so output holding its own fence stays inside it on a transcript page.
- A paste on Windows that arrived in two reads could take a word suggestion.

### Changed
- When a narrow side pane's tabs don't fit, the tab in front shows whole, with a ⌄ that lists every tab and starts a new agent or terminal. The icons at the top right sit closer, on their row's own background.
- Section headings look one way in Source Control, the Timeline, Agent Context and the Task page.
- Show Source, Compare, Clear Finished, Start an Agent and Install are buttons. Merging is a label, with Abort beside it.
- Source Control's commit box stays in place while its lists scroll.
- A pane under the file hides with a bottom-panel icon.
- Palettes, signature help and other floating panels end on whole rows; the Task page's prompt box fills its width.
- Wording: "1 line", and a comparison no longer ends by asking for a commit.

## [0.6.0] - 2026-11-07

Cellix's goal now reaches past reviewing agents' work: it is the editor you keep open all day in the
terminal, with VS Code's everyday features built in, no extensions, and the work with agents at its
centre.

### Added
- Ask Agent on terminal output: select output in a side-pane terminal and the agent gets all of it, the command that printed it and every file of the project it names. Inside Claude Code it goes into Claude's prompt.
- Ask Agent on a Problems row, with what the checker said and the lines around it.
- An Inbox for what needs you, behind a bell in the status bar: an agent asking, a plan to review, a finished turn, a reply to a comment, a failed test run, across every workspace. While Cellix is behind another window, each one is also a terminal notification (`notify: false` turns that off).
- An agent's transcript as a page you can read and comment on, from Open Transcript on its tab. The tab also shows how full its context is, orange from 80% and red from 95%.
- An Agent Context panel on the rail: how the agent's context fills up, its instruction files in load order with their imports, its skills, subagents, hooks and MCP servers, the files it read, and checks for instructions that contradict each other, broken imports and cut-off memory. For Claude Code, Codex and Gemini CLI.
- Show Agent Task: one piece of agent work as a timeline of plan versions and turns, each with its prompt, changes, tests and comments, with Review Turn, Undo Turn, and Approve, Send Back and Compare for a waiting plan.
- Code folding (Ctrl+Shift+[ and ], Fold All, Unfold All), sticky scroll, word wrap (Alt+Z) and bracket pair colours.
- Go to Symbol in the file (Ctrl+Shift+O) and in the project (Ctrl+T), signature help and inlay hints.
- Run Task for package.json scripts, Cargo, make, just, go, pytest and `.vscode/tasks.json`, with the errors it prints in Problems. Ctrl+Shift+B runs the build task.
- Format on save, auto save after a delay or on leaving a file, and `.editorconfig`.
- A Keyboard page in Settings to see and change every command's keys.
- Open Recent, in the palette and on the welcome page.
- Merge conflicts settled in the file, with Current, Incoming, Both and Compare, then Mark Resolved and the merge committed or the rebase continued.
- Stash, Apply, Pop and Drop in Source Control; a commit graph at its end; the open file's commits in the Explorer's Timeline; Compare With the clipboard, a branch or a commit.

### Changed
- Docked beside Claude Code's chat, under 80 columns, the pane has its own layout: the panel icons lead its header, tabs that don't fit fold into "N more" chips, and the page menu folds into Format and Insert.
- The pane's close button is now a hide-pane icon, so the only × in the top right corner quits.
- The light theme is Catppuccin Latte.
- Menus and tooltips sit on whole rows, every sidebar has the same title row, buttons are one chip inside their row, and a pane's tabs are chips.
- "Needs you" means an agent is really waiting: Claude Code's idle reminder no longer counts, answering a prompt clears it, and an agent that was killed stops counting.

### Fixed
- Cancel in "Stop what's running?" missed clicks near its edges. Every button now takes a click anywhere it's painted.

## [0.5.5] - 2026-11-06

### Fixed
- Copying from an agent in the side pane did nothing. Claude Code takes the mouse and copies its own selection through the terminal's clipboard, which the pane dropped; it now reaches the real clipboard, and Ctrl+V in Cellix.
- A workspace with nothing running in it, only its files, didn't come back when Cellix was opened again, and `cellix ls` didn't list it. Every workspace open when Cellix quits now comes back, listed by `cellix ls` as "open, nothing running", until its tile is closed.

## [0.5.4] - 2026-11-06

### Added
- Resume All on the card of a session that stopped, when more than one did, so they all come back with one press rather than tab by tab.
- The Comments pane can show resolved comments, marked as resolved, and Reopen brings one back.

### Changed
- The close button at the top right is drawn as the icons beside it are, grey with the same hover chip, instead of a red circle. A thin line still sets it apart from the side pane's own ×.
- A numbered list on a page shows its numbers as Markdown counts them, and taking an item out or putting one in renumbers the rest in the file, undone in one step with the edit.

### Fixed
- Typing a comment works as in any text box: a space moves the caret, the arrows and Option+arrows move it, and Option+Backspace, Ctrl+W and Cmd+Backspace delete a word or the line.
- A resolved comment kept its words highlighted on the page until the file was next edited.
- Ask Agent inside Claude Code put only the first line of the selection in the prompt, cut at 200 letters. It now puts all of it. A comment sent to an agent also says all of what was selected.

## [0.5.3] - 2026-11-05

### Added
- A red close button in the top right corner quits Cellix, as Ctrl+Q does, asking first about unsaved files and what's running. It's a window's red circle, so it isn't mistaken for the side pane's own ×.
- Gitignored files and folders are dimmed in the explorer, as in VS Code. They're still listed, since agents often work in them, and what's dimmed is exactly what Quick Open and project search leave out.

### Fixed
- In Ghostty, only the top half of a workspace tile in the bottom bar took a click. Ghostty draws the last row down into its bottom padding, and a click there counted as below the screen; it now lands on the bar.
- A double click on a folder in the explorer opened and then closed it again. The second press of a double click now leaves it open, as in VS Code.

## [0.5.2] - 2026-11-05

### Added
- New Workspace finds the folder for you. It opens with suggestions, other projects running on the machine, folders beside this one and folders in your home, and typing narrows them. Type a path (`~/src/`, `../`, `/srv/`) to list the folders inside it, Tab to go into the picked one, and Enter to open it.

## [0.5.1] - 2026-11-05

### Changed
- The workspace bar is always there, even with one folder open, and its button says what it does: **+ New Workspace**, with "Open another folder beside this one" on hover. The small + it replaces was easy to miss, and with one folder there was no bar to find it in.

## [0.5.0] - 2026-11-05

### Added
- Cellix keeps your work over SSH without tmux. Agents and shells in the side pane already outlived a dropped connection; now the next `cellix` in a folder also has your open tabs and unsaved edits as you left them, and a bar along the bottom holds every folder with work running on the machine, each tile saying whether its agent is working, needs you, or is done. Click a tile to switch, + to open another folder, Ctrl+Alt+PageUp and PageDown to move between them. `cellix` in your home folder lists what's running to choose from, and `cellix ls` prints it.
- After the machine restarts, what was running comes back as it was left, with Resume for Claude Code and Codex, which picks up the agent's own conversation, and Start Again for terminals. Resume in the bar does every workspace at once.
- Two computers can show the same agent at once. Whichever typed into it last sets its size, as in tmux.
- On a Linux server that ends your programs when you log out, Cellix says so the first time something runs there and offers to turn on lingering, which keeps them.

### Fixed
- When the terminal turned dark (or light) while Cellix was running, as a Mac does at sunset, Cellix kept its old colours, and inside tmux even a new Cellix could start light: tmux answered from what it knew when you attached. Cellix now asks the terminal again whenever its window comes back into focus, and inside tmux lets the terminal tell tmux first.

## [0.4.3] - 2026-11-05

### Changed
- Inside Claude Code over SSH and in tmux, the pane is drawn as on your own machine, in pictures, instead of text. It goes a row at a time, and only rows the terminal hasn't shown cross: a click or a letter costs a few kilobytes, a scroll the lines that came into view. `cellix setup claude` adds `allow-passthrough` and `focus-events` to your tmux config, which Claude Code needs to show pictures inside tmux; in a tmux already running without them, Cellix turns them on and asks you to restart Claude Code once. Where pictures can't show, the pane is text, and says why.

## [0.4.2] - 2026-11-05

### Fixed
- In a big folder, Quick Open and the "Open a File" button held everything until the whole tree had been walked. Quick Open now opens at once and fills in as files are found, saying how many so far; typing stays quick over hundreds of thousands of files, and closing it stops the walk.
- In a repository with many untracked files, Cellix waited for `git status` before drawing anything, so the pane inside Claude Code sat on "Starting Cellix…". Git is now asked in the background.
- After an upgrade, the Claude Code plugin written by the older Cellix stayed in place, and over SSH it waited on "Starting Cellix…" for lines it couldn't read. Each session's start now brings the plugin up to date, and a pane started by an older plugin says to restart Claude Code.
- When Claude Code's PATH didn't include `cellix`, as when it's started from an IDE, a service or by its full path, the pane waited on "Starting Cellix…" for good and the hooks did nothing. Setup now records where Cellix is (`CELLIX_BIN`) for the plugin to use, and a pane that can't start says why.
- Inside Claude Code in tmux, Zellij, iTerm2 or any terminal without Kitty pictures, the pane was blank. It's now drawn as text cells there, and as a picture only in kitty and Ghostty.
- In a container or sandbox where Claude Code is process 1, the pane quit as soon as it started.
- Ctrl+W and a middle click close the Settings tab, as they do any other. Ctrl+W used to close the file hidden behind Settings instead, and a middle click did nothing.

## [0.4.1] - 2026-11-05

### Changed
- Inside Claude Code, Ask Agent puts the file, line and selected words into Claude Code's own prompt, not Cellix's comment bar, since the agent is already there. Press Esc to go back to the prompt and finish the question.

### Fixed
- Install buttons in Settings no longer hang when an installer asks a question on the terminal. terminal-browser's installer asked whether to add its agent skill and waited forever, so Settings said an install was still running after it had finished. Installs now run with no terminal and take the installer's default answer.
- Over SSH, the pane inside Claude Code no longer blinks on every mouse move, and clicks land at once. It is now sent as text cells, so only what changed crosses the connection; input goes in batches, a run of mouse moves keeps only the last, and Cellix draws once per burst of input. Pictures and PDFs show in their text form over SSH.

## [0.4.0] - 2026-11-04

### Added
- Tabs drag. A file's tab moves along the tab bar, splits a pane when dropped on its left or right half, and shows in another pane when dropped in its middle; the side pane's tabs move along its own row, and dragging one over the bottom half of the file docks the whole pane under it, until it's dragged to the right edge. A ghost of the tab follows the pointer, the place it would land is washed in the accent, the status bar says what dropping will do, and Esc cancels.
- Maximize. The button after the side pane's tabs, or a double-click on one of its tabs, lets the pane fill everything right of the activity bar; a double-click on a file's tab does the same for that file, hiding the sidebar, the other panes and the side pane. Both are in the palette as Toggle Maximized Side Pane and Toggle Maximized Editor. Opening something that a maximized part hides restores first.
- A page zoomed wider than the Preview can be dragged in any direction, and Shift+scroll or a sideways scroll moves it across. Thin scrollbars show where you are and can be dragged, and a hint says how the first time a page is too wide. A click without a drag still goes to the source, now on release. With the Preview clicked, Space types nothing, so Space+drag pans as in other viewers, and the arrow keys move the page.
- Windows, as a preview. Cellix builds for x86_64-pc-windows-msvc and runs through ConPTY on the cell tier, with PowerShell in the side pane. Its tests pass on a Windows CI runner, but it has not been run in a real Windows Terminal yet. On CI a click reaches Cellix through the ConPTY Windows Terminal ships, though not through Windows' older built-in console, so the mouse should work in Windows Terminal and may not elsewhere. `cellix comments`, `open` and the other commands reach it over a port on 127.0.0.1, where each end proves itself with a token kept in the user's local app data. Closing the window keeps unsent comments for next time, as quitting does, and a paste, which Windows delivers as keys, lands as pasted. The Codex and Gemini CLI hooks are written for PowerShell there, but they and the Claude Code mod haven't been tried on Windows. Releases carry `cellix-x86_64-pc-windows-msvc.zip`, which `cargo binstall` takes too. Not on Windows yet: the pane inside Claude Code, Kitty graphics and pictures from programs in the side pane, programs there that keep running after Cellix quits, and stopping a running notebook cell.
- A plan's comment threads keep their replies and resolved state in its next version. One whose words the new version dropped stays open with a "Removed in version N" pill, and clicking it shows what changed.
- A paper split over `\input` and `\include` files counts its words as one, puts Track Changes' package in the root's preamble, and rebuilds when an agent edits any of its open files.

### Changed
- The side pane's tab for PDFs and images is called Preview. With an image it says "image" where it said "PDF", its bar names the file, and a click on it no longer asks for SyncTeX.

### Fixed
- In a project with large untracked files, such as data, Claude Code's prompt hook could take longer than the 30 seconds Claude Code gives it ("UserPromptSubmit hook timed out"), and the comments it carries never reached the agent. Each prompt's checkpoint read every file again and copied untracked ones into `.git`. It now keeps its own index, so only changed files are read; untracked files over 10 MB stay out of checkpoints; and the hook waits at most 3 seconds, leaving a slow checkpoint to finish on its own.
- Inside Claude Code, the wheel scrolls the Comments pane when the pointer is over it. It used to scroll the file whatever was under the pointer.
- A comment on a plan no longer moves onto words that say the opposite in the next version: only the same words, rewrapped, count as found, and reworded ones keep their quote with a "Changed in version N" pill. An approved plan's threads are settled with it, and the next plan starts at version one instead of inheriting them.
- A section of a split paper belongs to the document that really takes it in, found through `% !TeX root` in any case and up to three folders above, so Track Changes no longer writes into a file that only mentions the section's name. Building saves the paper's other open files first, and Cite reads the bibliographies the paper names, `\addbibresource[...]` included.
- Warnings in a section file point at that file and count once, a failed export keeps the last good PDF, pictures in a section file are found from the paper's root and its `\graphicspath`, forward search tells apart chapters with the same file name, and the pdflatex fallback runs Biber for biblatex, reruns while the log asks, and says when BibTeX fails.
- The Linux install line works with GNU tar, which most Linux machines have: it extracts `./cellix`, makes `~/.local/bin` if needed, and stops on a failed download.
- Export to PDF works with TeX Live's pdflatex and latexmk, not only tectonic: the export no longer builds from a hidden file TeX Live refuses to write beside, and it loads TikZ, tikz-cd and ulem only when the document uses them. Build PDF and Export are now tested against TeX Live on CI.

## [0.3.1] - 2026-11-04

### Added
- natbib citations read as they print: `\citet` gives `Knuth (1984)`, notes give `[see Knuth 1984, p. 3]`, and `\citeauthor` and `\citeyear` give their part. Up to two options are read for any cite command.
- Callouts with a title of their own, such as `> [!tip]- Keep it short`, and Obsidian's callout kinds show their title on the page and keep it in HTML and PDF exports.
- One line of a change can be undone in Review: right-click a changed line for Remove This Added Line or Put This Line Back, beside Comment.

### Changed
- Track Changes is remembered for each document, in the project's cache folder.
- Saving a document with suggestions still open says they stay in the file as marks.
- Approving a Codex plan with changes or notes starts one more turn that hands them to Codex.
- Quick Fix's first item is selected, so Enter applies it, as in VS Code.
- In the Comments pane, suggestions have dashed edges, buttons are as wide as their words with the same room either side, and Check my review carries the agent's icon.

### Fixed
- Under tmux with `allow-passthrough on`, Cellix asks the terminal outside tmux for its real cell size, and keeps that size on a resize. A console that passes tmux no pixel size can still show a thin line under every row; see Over SSH in the README.
- Clicking the PDF lands on the line clicked, where it landed most of a line above the pointer.
- Author names cite whole: `{World Health Organization}`, `van der Berg, Jan` and `Jan {van der Berg}`.
- A comment on a sentence that appears twice stays on its own copy, and when its quote is reworded the card shows the new words.

## [0.3.0] - 2026-11-03

### Added
- Check my review, at the top of the Comments pane, asks the agent to give each of your comments a verdict and to add the comments a careful reviewer would. Verdicts show as "Agrees" or "Pushes back" under your comment, suggestions arrive as "Suggested by Claude" cards with Keep and Dismiss, and a strip counts comments by kind (Clarity, Correctness, Evidence, Structure, Reproducibility). Agents answer with `cellix reply` and the new `cellix suggest <file> <line> <kind> "<words>" "<comment>"`.
- `cellix reply <id> --suggest "<new words>"` answers a comment with a rewrite. The card offers Apply, which puts it in place of the quoted words as a suggestion, and Not this.
- Next Change and Previous Change (Alt+F5, Shift+Alt+F5, and the palette) walk a document's suggestions and say which of how many you're on.
- Quick Fix… (Ctrl+., the palette, or the code's right-click menu) lists the language server's code actions at the caret and applies the one you pick, across files if needed.
- A LaTeX build's warnings appear in Problems, including undefined references and citations at their line, so F8 walks them.
- Code comments no agent has taken yet survive a restart. The next Cellix in that folder takes them back and says how many are waiting.

### Changed
- Under Track Changes, every agent edit arrives as suggestions, even after you've accepted or rejected some, and Replace and Replace All write suggestions too. Only your own typing falls back to "changed on disk".
- Approve on a plan sends your comments with it, as a "Reviewer notes" section, so a caveat reaches the agent before it starts the work.
- A paper's references list numbers as the PDF does: sorted by author for the plain styles, in citing order for unsrt, with "[?]" for a key the bibliography lacks. Two authors cite as "Erdős and Rényi 1959", and three or more as "et al.".
- The Comments pane follows its design: each card has a header such as "You · Correctness", agent answers sit in an inset block with their verdict on a chip, Check my review is the pane's one filled button, and the coverage strip is pills. The rail's icons are larger and spaced a row and a half apart, two rows on the cell tier.

### Fixed
- Under tmux with `extended-keys on`, Ctrl keys such as Ctrl+Q and Ctrl+S reach Cellix again, and Ctrl+Shift chords no longer arrive unshifted. Cellix asks tmux for extended keys only when `extended-keys-format` is `csi-u`, which the README's tmux setup now sets. The graphics probe no longer shows up as tmux's window title, and Cellix reads tmux's `client_termtype`, so a stand-in TERM such as `vt220` over a console no longer drops it to text cells.
- Closing the terminal, or a SIGHUP or SIGTERM, ends Cellix the way Quit does: the workspace socket, IDE lock and held plan folders are cleaned up, and `--wait` comments are written. A stop that lands as the terminal closes no longer leaves Cellix running at full CPU.
- Comments on a plan held through an agent hook now go with Send back, where the bar said "No comments".
- Neovim mode: `:q!`, `:wq!`, `:x!`, `:qa!`, `ZZ`, `ZQ`, `:bd` and `:bw` no longer end Neovim or lock the buffer, and `:w!`, `:up` and `:wa` save. Each goes through Cellix to save, close the tab or quit.
- LaTeX: `\input`, `\include`, `\bibliography`, `\maketitle` and the like on the line after text start their own block, where they showed as raw source and broke numbering. Strike adds `\usepackage[normalem]{ulem}` so the paper builds, and turning on Track Changes in a saved paper saves the `\usepackage{changes}` it adds.
- Ctrl+R with Find open shows the replace row. Accept All and export leave marks inside inline code as code, and a reviewer's `{>>note<<}` stays out of HTML and PDF exports.

## [0.2.2] - 2026-11-03

### Added
- Go Back (Ctrl+-) and Go Forward (Ctrl+Shift+-), also in the palette, return to where Go to Definition, Go to Line or a search result jumped from.
- Hover: rest the pointer on code and its language server's type, signature and docs show under it. Show Hover in the palette asks about the symbol at the caret.
- VS Code's everyday keys: Ctrl+Shift+K deletes the line, Ctrl+Enter and Ctrl+Shift+Enter open a line below or above, Ctrl+Shift+L selects every occurrence, Ctrl+Alt+Up and Down add a cursor, F8 and Shift+F8 walk a file's problems, Ctrl+N opens a new document, Ctrl+, opens Settings, Ctrl+] and Ctrl+[ indent and outdent, and Ctrl+Tab switches tabs. Several need the Kitty keyboard protocol; elsewhere they're in the palette. Settings' Ghostty card now frees Cmd+A as well as Cmd+D.
- `\bibliography` shows a References list on the page with every cited entry, and a key the bibliography lacks says so in red.
- The Outline lists code's symbols from its language server, nested under their parent.
- Sections in `\input` files count toward the paper's numbering, and the Outline lists their headings in place; a click opens that file.

### Changed
- Reject on a hunk in Review, or on a proposed change, asks "Why reject it?". Enter rejects and Esc keeps it, and a reason goes to the agent as a comment on the changed line, so it doesn't try the same again.
- Every comment carries its quote, the selected words or the line, in code, documents and plans alike. A comment on a removed line says so. Comments reach the agent in file and line order as `file line N, on "quote": text`, and `cellix comments` gives `quote` and `removed`.
- Compare Plan Versions diffs by line: removed lines are struck, new lines marked, and a line changed in place shows its words. A plan's comments carry into its next version as threads that follow their quote.
- A paper an agent rewrites rebuilds its open PDF, as saving does.

### Fixed
- Neovim mode: `:e`, `:b`, `:split` or `:tabnew` could point Neovim at another file while Cellix showed this one, so `:w` wrote the wrong lines. Such commands are now undone, and the status says to open files with Ctrl+P and split with Ctrl+\.
- With Track Changes on, a second agent edit in the same turn no longer meets "changed on disk": while its suggestions stand untouched, a turn's edits pile up into one review.
- A paper finds the `.bib` files it names with `\bibliography` or `\addbibresource` wherever they are, so a bibliography in another folder no longer leaves every citation red and completion empty. TeX accents in a `.bib` read as letters.
- Closing `\Cref{…}` at the end of a line no longer moves the caret to the line's start.
- A suggestion that runs across paragraphs shows as one, with its markers hidden. `\bibliographystyle` is hidden instead of running into the next line as source.

## [0.2.1] - 2026-11-03

### Fixed
- Scrolling on the cell tier, as under tmux over SSH, no longer rewrites every row of the editor on each wheel step. Cellix has the terminal shift the rows with a scroll region and sends only the lines coming into view, less than half the data of a redraw.

## [0.2.0] - 2026-11-03

### Added
- With Track Changes on, a file an agent rewrites arrives as suggestions, word by word, in CriticMarkup or the `changes` package, to accept or reject before saving.
- Plan versions: each plan an agent sends again keeps the one before it as `Plan v1.md` and on, comments follow their text into the new version, and Compare Plan Versions shows what changed while the plan waits.
- Find and Search have Match Case, Match Whole Word and Use Regular Expression, as buttons in the field and as Alt+C, Alt+W and Alt+R. Find gains a replace row on Ctrl+R: Enter replaces and moves on, Alt+Enter or All replaces every match as one edit, and `$1` takes a regular expression's group. Project search lists every match on a line.
- Typing inside `\cite{` or `\ref{` (and `\citep`, `\eqref`, `\cref` and the rest) offers the bibliography's keys or the paper's labels, and Enter or Tab puts the whole key in. A reference to no label or a citation the bibliography lacks shows in the error colour.
- A paper has its own right-click menu, with Typewriter, Paragraph, Section, Verbatim, Insert Citation, Build PDF and Show in PDF, and the file tree hides the files a build writes beside it (`.aux`, `.log`, `.synctex.gz`, `.fls` and the rest). latexmk and pdflatex builds write SyncTeX, and pdflatex runs BibTeX and builds again until references settle.
- When `terminal-browser` isn't installed, the corner card offers to install it, as does a Browser card under Settings › Integrations.

### Changed
- The `vim` keymap runs the real Neovim when it's installed.
- The status bar's word count counts prose only: no Markdown markup, code, link targets, LaTeX commands, keys or math. A selection shows as "12 of 340 words".
- In Claude Code, `/cellix-send` and the pane's Send to Agent start a turn with your comments straight away, where they waited for your next prompt. `/cellix <file>` opens the file, where the argument was ignored, and a second session in a folder that already has a Cellix says so instead of waiting on "Starting Cellix…".
- A comment follows its quote when the text is rewrapped or a word or two changes, and the Comment and Ask Agent bar sits above the first selected line.
- Export sets front matter as the title, author and date in HTML and PDF, and a document with pending suggestions asks whether the PDF shows them accepted or as they stand. `==` inside inline code stays code, and an existing `name.tex` no longer stops a Markdown file's PDF export.
- One icon set across the app, a narrower rail with line icons, a Find bar on a raised panel with its switches inside the field, an accent on the tab in front, and one colour for matches in the file and the Search panel.

### Fixed
- The built-in Vim mode no longer corrupts files. It knows `iw` and `aw`, `w` and `e`, `f`/`t`/`F`/`T`, `V`, `D`, `C`, `J`, `r`, `/` and the `:` commands that save, close and go to a line, and swallows anything else instead of typing it.
- The plan banner names the agent whose plan is waiting, where it always said Claude Code.
- A brace still being typed in LaTeX shows on the page, Ctrl+\ splits the editor in terminals that send it as Ctrl+4, and a table's caption in a paper stays at the left with its table.

## [0.1.0] - 2026-11-03

The first public release. Cellix is a terminal editor that lives inside your AI coding agent, for reading and correcting what it writes: plans, diffs, code, Markdown and LaTeX. Binaries are on the releases page for macOS and Linux on both architectures, with a Homebrew formula in `quill-27f/tap`.

### Added
- A Claude Code mod, a Codex plugin and a Gemini CLI extension, each set up with `cellix setup claude`, `cellix setup codex` or `cellix setup gemini`. Inside Claude Code, Cellix opens as a pane beside the conversation with `/cellix`, and by itself when Claude proposes an edit or a plan.
- Plans open as a page with Approve and Send back, and your edits and comments go with the answer.
- Review (Ctrl+G) stacks changes hunk by hunk against HEAD or any agent turn, with the tests the agent ran. Accept stages a hunk, and `Undo Agent Turn` puts the tree back.
- Comment or Ask Agent on any selection, picture, diagram, formula or PDF. Comments are threads in the side pane, reach the agent with their file, line and quote, and the agent answers with `cellix reply`. `cellix plan`, `cellix comments --take` and `cellix reply` work for any agent.
- Markdown and LaTeX open as one editable page over a plain-text file: math typeset in pure Rust, Mermaid, Graphviz and SVG diagrams, TikZ built in the background, tables, images, footnotes, callouts, Track Changes, and offline spelling and grammar.
- LaTeX papers with sections, citations and figures across `\input` files, Build PDF (Ctrl+Alt+B) with `tectonic`, `latexmk` or `pdflatex`, the PDF in the side pane, and SyncTeX both ways. Markdown exports to PDF or a web page.
- A side pane that runs a real agent, a terminal or a browser beside your file, from the icons at the top right. Ctrl+J brings up a terminal, and what runs there can outlive Cellix.
- Source Control in the sidebar stages, commits, pushes and pulls, as in VS Code.
- A full editor on its own: highlighting in every file type, suggestions with no setup, language servers with one-click installs in Settings, Go to Definition, rename, references and formatting, project search and replace, a minimap, and Vim and Neovim keymaps.
- CSV and TSV as editable tables with Excel's keys, and Jupyter notebooks run on a real kernel.
- Real pixels in terminals with Kitty graphics, such as Ghostty, Kitty and WezTerm, with fonts built in, and text cells anywhere else. It runs under tmux, Zellij and over SSH, with light and dark themes that can follow the terminal.

[0.5.5]: https://github.com/quill-27f/cellix/compare/v0.5.4...v0.5.5
[0.5.4]: https://github.com/quill-27f/cellix/compare/v0.5.3...v0.5.4
[0.5.3]: https://github.com/quill-27f/cellix/compare/v0.5.2...v0.5.3
[0.5.2]: https://github.com/quill-27f/cellix/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/quill-27f/cellix/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/quill-27f/cellix/compare/v0.4.3...v0.5.0
[0.4.3]: https://github.com/quill-27f/cellix/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/quill-27f/cellix/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/quill-27f/cellix/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/quill-27f/cellix/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/quill-27f/cellix/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/quill-27f/cellix/compare/v0.2.2...v0.3.0
[0.2.2]: https://github.com/quill-27f/cellix/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/quill-27f/cellix/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/quill-27f/cellix/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/quill-27f/cellix/releases/tag/v0.1.0
