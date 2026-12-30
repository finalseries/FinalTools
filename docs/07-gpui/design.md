# 07-gpui: the windows drawn by GPUI (2026-12-18)

The owner's ruling of 2026-12-18 (#51): the whole interface is drawn by GPUI; the logic crates and the system
services stay as they were. Three pull requests did it (#54 the input window, #53 the management centre and the
default search list of #48, #52 the clipboard history window), and a fourth removed what only the old Win32 screens
needed. This document says how the program is put together now and what the earlier documents under `docs/` still
describe; where they describe the old screens, the old settings window or the old desktop test suite, this one
supersedes them. How the windows look since 2026-12-23 is `docs/09-glass`.

## 1. Shape

| Layer | Crates | Changed by the GPUI work |
| --- | --- | --- |
| Pure logic | `ft-launcher-core`, `ft-clip-core`, `ft-actions-core`, `ft-prefs-core`, `ft-common`, `ft-update-core` | No: the sessions decide, the windows only draw |
| System services | `ft-launcher-win` (hotkeys, tray, single instance, the indexer and its watches, the message window, launching, storage, the settings links), `ft-clip-win` (the clipboard thread, the engine, the store), `ft-actions-win`, `ft-update-win`, `ft-win-common` | Only where a service was tied to a screen |
| Screens | `ft-ui` | New: everything the person sees of the three windows |

`ft-ui` depends on `gpui 0.3.0` and `gpui_platform_windows 0.3.0` (feature `d3d11`), both Apache-2.0 from
crates.io, and on `unicode-segmentation` (already in GPUI's tree, for the history row's cut at grapheme
clusters). The `gpui_platform` selector and `gpui-component` are not used: they bring crates whose licences
`deny.toml` does not allow, so the components are the crate's own.

| Module of `ft-ui` | What |
| --- | --- |
| `theme` | 04's palette (light, dark, high contrast, the accent) as GPUI colours, installed into the app context and set again when the palette changes |
| `text_field` | A single-line text field: caret, selection, the ordinary editing keys, cut, copy, paste, undo and redo (Ctrl+Z; Ctrl+Y and Ctrl+Shift+Z), an optional length in UTF-16 units, and input-method composition through GPUI's `InputHandler` (section 7) |
| `picture` | A picture from BGRA pixels (icons, thumbnails, the logo) |
| `input_window` | The input window: the input row with the logo and the attached-content chip, the result rows, the confirm steps |
| `history_window` | The clipboard history window: the search row with the filter chips, the list, the preview pane, the status line |
| `listing` | What the lists share: the bar that says where a list is, the wheel's rows, the light under a pointer that was moved |
| `bar` | The row at the top of the input window and of the management centre: the logo, the chip, the box |
| `centre` | The management centre: `bar`'s row with the box searching the settings, the column of pages in groups with the person and the gear at its foot, the page's settings on cards (`docs/04-preferences`, sections 14 and 16). A sortable list (`Item::List` with `sortable`) lets a row be dragged to another place through GPUI's drag and drop: a line between the rows shows the slot, the drop is `Event::Dragged` with the row's new index and the rows as they stood when the drag began, and a press and release without a move stays a selection. The drag goes on record the moment GPUI makes it (in the constructor of the picture that follows the pointer, since GPUI makes the drag in the bubble phase of the move past its threshold, after the capture-phase listeners); the slot is read from the pointer and the list's layout and scroll offset whenever it is drawn or dropped, so a list scrolled under a still pointer moves it; the marker is the text's colour between two hairlines of the page's, in sight on the selected row too. Nothing drops on Esc, on a release outside the list, when the rows change under the drag (the host refreshed the list; the window ends the drag at its next draw and checks again at the drop), when the window goes inactive, when the pointer is seen moving with its button up (a release the window never got), and, from the host's side, on `WM_KILLFOCUS`, `WM_CAPTURECHANGED` and deactivation, each carried out after the message in hand |
| `pace` | How often a window is drawn while something on it moves: what every window is opened with, so that one without the focus is not held to 30 pictures a second, and the next picture of what moves slower than the screen. `examples/frame_pace.rs` of `ft-launcher-win` measures it |
| `native` | A window's native handle (`raw-window-handle`), for showing, hiding and moving through Win32 |

A window makes no decision. Each frame it asks its host for a `Scene` (plain items: texts, rows, marks, what is
selected) and hands what the person did back as an event. The hosts are in `ft-launcher-win`: `app/gui.rs` for the
input window, `app/hgui.rs` for the history window, `centre/` for the management centre (one file per page,
`centre/page.rs` the page list in the owner's order).

## 2. How the message loop is shared

GPUI owns the main thread's message loop on Windows. The experiments of the first pull request settled the
arrangement; the later two kept it.

- **One thread, two loops.** The hidden message window of `ft-launcher-win::app` stays on GPUI's main thread, and
  GPUI's loop dispatches its messages: the hotkeys (`WM_HOTKEY`), the tray, the single-instance hand-over, the
  WinEvent hook for full-screen detection, the indexer's and the threads' mailboxes, the settings watches, the
  update's timer. No platform thread, and no keyboard hook on this thread (04's section 7.3 has one on its own). GPUI handles key presses only inside its own loop, before
  dispatch, so the two loops take turns: while a GPUI window has the keyboard focus GPUI's loop runs; otherwise GPUI
  is asked for one message (`WM_OWN_LOOP`, `gui::ask_own_loop`, posted from a GPUI window's `WM_KILLFOCUS`) inside
  which the program's own loop runs, with the pre-translation the remaining Win32 windows need (the tools, the
  notice, the dialogs, hotkey recording on the 快捷键 page). A GPUI window that takes the focus ends the own loop.
- **Nothing is touched from inside a GPUI callback.** What a window tells (a key, a click, a scroll, a focus change)
  is queued and announced with a posted message to the message window (`WM_UI` for the input window, `WM_HISTORY_UI`
  for the history window, the centre's own), and handled there, where the app state may be borrowed and the sessions
  driven. The message numbers are `WM_APP + 27` and `+28` (input), `+29` on (the centre), `+33` on (the history).
- **Show, hide, move, foreground through the native handle.** Each window is made once at start, hidden, and kept;
  a summon is `ShowWindow` plus `SetForegroundWindow` on the handle `ft_ui::native` gives, placed where 01's and 02's
  placement rules say. The input window and the history window are borderless, rounded by DWM, topmost, tool windows
  (no taskbar button, no Alt+Tab entry), and hide on deactivation; `WM_NCCALCSIZE` is answered so GPUI leaves no
  invisible frame. The management centre is an ordinary window whose title bar GPUI leaves to
  it: the unseen frame the system keeps at its sides and bottom is what it is sized by, and the host places the picture
  inside that frame. Closing it hides it; a second 设置 brings the same window forward.
- **Pointer events name rows, not coordinates.** A row records its frame when the scene is laid out; a press and a
  release report which row they fell on, and a click is a press and a release on the same row.

## 3. What stays Win32

Not screens of ours in the sense of the ruling, so unchanged: the system dialogs (`dialogs.rs`: the alias prompt,
the clear dialog, `TaskDialog`, the colour and file dialogs, the owner-drawn popup menus), the hotkey notice window,
the tray icon and its menu, and the two small tools of 03: the colour picker's overlay (`picker.rs`) and window info
(`info.rs`), with what they share in `tool.rs` (the font every remaining Win32 window draws with is there too). The
manifest asks for Common Controls v6 (`TaskDialogIndirect`, which GPUI imports) and the segment heap.

## 4. Removed in the clean-up (the fourth pull request)

- The last of the Direct2D drawing (`render.rs`) and the memory probe of the old measurements (`memprobe.rs`, the
  counting allocator, `WM_MEMPROBE`, `WM_RENDERER_RELEASE` and `RELEASE_NO_RENDERER`, which 04's K-431 used). The
  old settings window (`settings/`) and the old windows' painting, child controls and hit-testing in `app.rs` went
  with the three earlier pull requests.
- The desktop tests that drove the old windows and the harness around them: in `tests/desktop.rs` the small tools
  module and every test of the preferences and backup modules that summoned the old input window (what those two
  modules check through files and a test command alone stays: the hand edit of `preferences.json` while running,
  and K-427 through `WM_TEST_BACKUP`), `tests/perf.rs` (the phase 4 and 02 measurements), the probe's swatch, raw,
  rich-edit, full-screen and rival modes, and about 1,600 lines of helpers in `tests/desktop/kit.rs`. The test-only
  messages whose only callers were those tests (`WM_TEST_TRAY`, `_HOLD`, `_FRONT`, `_LOOK`, `_RECORD`, `_QUIET`,
  `_PICK`) and the hooks behind them; `WM_TEST_BACKUP` and its hook stay for K-427.
- `windows` features no longer named by any code: `Win32_Security`, `Win32_System_Com_StructuredStorage`,
  `Win32_System_IO`, `Win32_System_ProcessStatus` and `Win32_System_Variant` of `ft-launcher-win`, the three the
  probe needed under `desktop-tests` (`Win32_System_Ole`, `Win32_System_Memory`,
  `Win32_System_Diagnostics_ToolHelp`), `Win32_Security` of `ft-clip-win`, `Win32_Foundation` of `ft-update-win`.
  `ft-actions-win` keeps `Win32_Security`: its `CreateProcessW` needs it when the crate is built on its own, and
  the workspace build had hidden that behind the root crate's features. The Direct2D, DirectWrite and the four
  drawing features went with the earlier pull requests.

## 5. Tests now

- Every `*-core` crate's tests, unchanged.
- `ft-ui`: headless tests on GPUI's `TestAppContext`: typing gives results, the arrow keys move, Enter asks the host
  to open the selected entry, Esc clears and then hides (the host is 01's real session); a press lands on the row
  drawn under it; the centre switches pages; a row of a sortable list dragged to another place is told to the host
  with its new index and the rows the drag began on, the slot shows while the pointer is over the list and follows
  a scroll under it, the drag is on from the move that made it, and Esc, a release outside the list, rows that
  changed under the drag, a move with the button up or the window going inactive each drop nothing; the slot's
  marker contrasts with the page and the selected row in both themes; the history window's keys and a DPI change; the text field's undo steps and its length (a refused paste,
  a refused composition); a history row moved to a far match (REQ-270), measured by the test platform's text system.
- `ft-launcher-win`: `tests/headless.rs`, `tests/failures.rs`, `tests/store.rs` and the unit tests (the centre's
  hooks, the hosts' row arithmetic, the 动作 page's drag of an engine row through the hub, with a drag that began
  on a list the page has since refreshed moving nothing), none of which shows a window.
- `tests/desktop.rs` (feature `desktop-tests`, one at a time, under the desktop lock): a second start that cannot
  hand over, the hotkey registered before the window can be found, a taken hotkey, the segment heap, K-409 (a
  command hotkey with the input window hidden), K-412 and K-416 (`quiet`, below), the hand edit of
  `preferences.json` while running, K-427 (a cut backup and one with a bad engine refused through `WM_TEST_BACKUP`,
  nothing changed), two checks of the notice capture with no window, the brand icon (`desktop/brand.rs`) and the
  update (`desktop/update.rs`, u01 to u06). None of these works a window of ours by hand except the update tests:
  their `open_page` summons the GPUI input window by its hotkey, types the pinyin of 设置, presses Enter, and then
  drives the management centre's controls through `WM_TEST_FORM` and reads its state lines; the kit finds the input
  window as the shown `Zed::Window` with an empty title. The kit still drives the desk through the editor probe
  (`ft-probe editor`), checks the foreground before every injected key and keeps the timeline of a person's input.
- K-412 and K-416 (04's 2.5), written again for the GPUI windows: the program in front is a copy of the probe under
  its own file name in its `fullscreen` mode (`FtFull`, a popup over the primary monitor that logs its keys, its
  activation and its focus to a file; shape 0 is a framed window, the program on the do-not-summon list), never a
  real program. K-412 presses the summon, the history and 锁屏's command hotkey over the full-screen program and
  reads from its log that each key reached it and its focus never left, from the state file that nothing showed and
  nothing was locked, and from the real window that the input window stayed hidden. K-416 presses user item X's
  command hotkey over the listed program (X, another probe copy, writes its record), brings the listed program to
  the front again once X is closed and sees both rows yielded to it, then clicks the tray icon through the seam
  `WM_TEST_TRAY` (a press, then the select; test builds only) and sees the GPUI input window shown and in front,
  and hidden again by a second click. Both end with `quit_clean`: the launcher must exit 0 after `WM_CLOSE`.
- The gate before a pull request: `cargo clippy --workspace --all-targets --all-features -- -D warnings` on stable
  and on 1.100.0, the tests above, `cargo deny check`, `cargo build --release`, and a walk through the release
  build by hand: summon, search, open an application, the clipboard history (summon, search, Esc), the tray menu,
  every page of the management centre.

## 6. Set aside (plan section 6, and what each pull request listed)

Costly and not needed for daily use; none is a known breakage of the program.

- Keyboard-and-mouse desktop automation of the new windows beyond what the update tests do (a summon, a typed
  search, Enter), and with it the old desktop tests that are not rebuilt: the small tools, the tray through the icon
  (K-416 clicks it through the seam), the backup flows through the dialogs, the preferences' notices.
- The measurements: the memory baseline, PERF-01 to PERF-08, PERF-201 to PERF-208, and their harness.
- Multiple monitors and a DPI change between monitors: the code is written and covered by a headless test, not
  walked on two real monitors (this machine has one).
- The Japanese input method: this machine offers zh-CN pinyin and en-US; the walks used pinyin.
- Animation and transitions (since then the centre grows out of the input window, `docs/04-preferences`, section 14.1),
  the plug-in store (a placeholder page), macOS. (The search engine list of 动作 is sorted by dragging a row as well as by 上移 and 下移; the other lists are
  not sortable.)

## 7. Added after the clean-up (2026-12-18)

Three items of section 6 as it first stood, done in one pull request:

- **Undo and redo in `text_field`.** Ctrl+Z undoes, Ctrl+Y and Ctrl+Shift+Z redo, as in an ordinary one-line edit:
  a run of typing is one step, so is a run of Backspace or of Delete while each goes on where the last ended; a
  paste, a cut and the deletion of a selection are a step each; a run ends when the caret moved or a selection is
  replaced; the input method's composition is no step while it lasts (its keys are the input method's) and one
  step once committed, from the text before the composition began; a composition cancelled either way (an empty
  marked text, or the Windows platform's empty commit) and any other edit that changes nothing is no step and
  leaves the redo as it was. Each step keeps the field before and after it, so redo puts the caret where the step
  left it. The steps go when the host puts a text in the field (`set_text`): a summon, Esc clearing the box, a
  committed value shown again. At most 200 steps are kept. Every field of the three windows has it.
- **REQ-270 at the row's width.** The core's `text_row` already moves the summary to a fragment when the first mark
  lies outside the 96-unit summary; the row is narrower than that, so a match inside the summary could still fall
  behind the row's closing ellipsis. `history_window::fitted_for` measures the one-line text as the row draws it
  (bold marks included) with the window's text system, by grapheme cluster, and cuts it itself: when the first
  matched run would be cut, the row starts at an ellipsis a third of the row's width before the match
  (`fragment_start`), and it ends where the closing ellipsis still fits (`fragment_end`), never inside a cluster
  (`cut`; all three pure, with their own tests). A row with a match is drawn whole, without GPUI's truncation,
  which trims punctuation before its ellipsis and could take a matched `!` with it; a row with no match keeps
  GPUI's truncation. A text that fits, or a match at the very start, keep the row's start. The host's `Marked`
  is unchanged; the fitting is the window's.
- **外观's custom colour field has a length.** `Item::Field` carries `limit`, the field's length in UTF-16 units;
  the colour field's is 7 (`#RRGGBB`, the form REQ-413 names). An insertion that would take the text past it (a
  typed character, a paste, a committed composition, a composition the input method leaves as it stands) is
  refused whole, not cut to fit (the field goes back to before a composition), and told as `Event::Cut`, which
  marks the typed edit as the old control's `EN_MAXTEXT` did: the commit then refuses it (S6). Deletions and
  replacements that do not grow the text always go through.

## 8. Finding one's way in the lists (2026-12-23)

- **The wheel moves the results and the history.** The window tells whole rows (`Scrolled`); the sessions move the list.
  What the wheel says in parts of a row, as a touch pad does, adds up; a wheel set to whole screens moves one screen.
- **The highlighted row stays in sight.** REQ-67 and REQ-273 ask for exactly one highlighted row at any time, and Enter
  acts on it. A highlight that would scroll out of the list goes along on the nearest row still shown, so Enter never
  opens or pastes something off the screen. A plug-in row, which does not scroll, keeps the highlight until the list's
  own has to move.
- **A press does not outlive a scroll.** In the input window a button held while the wheel turns clicks nothing when it
  is let go: another row is under the pointer by then. The history names the pressed row by its item.
- **A bar says there is more.** Lists, the history's preview, a plug-in's panel and the centre's pages draw a thin bar
  when they hold more than they show. It is a sign, not a control: it takes no press.
- **The empty boxes say what they search**, except an open plug-in's, which is the plug-in's own.
- **The history's status line names the keys that act now** (REQ-277's keys, Enter by the preferences' default take) and
  how many items a query or a type left. Keys that do not fit are left out from the last on.
